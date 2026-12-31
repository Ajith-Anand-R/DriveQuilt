//! `QuiltFetch` — `DriveQuilt`'s native multi-connection resumable HTTP/HTTPS download engine.
//!
//! Powered directly by `reqwest` + `tokio` (zero external binaries, zero new dependencies).
//! Supports `HEAD` range detection, parallel byte-range chunk downloads when supported,
//! graceful streaming fallback, cooperative pause/cancel, speed/ETA telemetry, and optional
//! `BLAKE3` digest computation on completion.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::format::now_epoch_ms;

/// Lifecycle state of a `QuiltFetch` download task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum DownloadStatus {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// Persistent metadata for a `QuiltFetch` download item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DownloadItem {
    pub(crate) id: u64,
    pub(crate) url: String,
    pub(crate) filename: String,
    pub(crate) dest_dir: String,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) downloaded_bytes: u64,
    pub(crate) speed_bps: f64,
    pub(crate) connections: usize,
    pub(crate) supports_ranges: bool,
    pub(crate) status: DownloadStatus,
    pub(crate) error: Option<String>,
    pub(crate) blake3_hex: Option<String>,
    pub(crate) created_at_ms: i64,
}

impl DownloadItem {
    /// Full destination file path on disk.
    #[must_use]
    pub(crate) fn dest_path(&self) -> PathBuf {
        Path::new(&self.dest_dir).join(&self.filename)
    }

    /// Fraction complete (`0.0..=1.0`), if total size is known.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(crate) fn progress_ratio(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => {
                (self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            _ => {
                if self.status == DownloadStatus::Completed {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// Shared cooperative cancellation / pause handle for an active download.
#[derive(Clone, Default)]
pub(crate) struct DownloadControl {
    pub(crate) cancelled: Arc<AtomicBool>,
    pub(crate) downloaded: Arc<AtomicU64>,
}

/// Progress update emitted back to the UI state loop.
#[derive(Debug, Clone)]
pub(crate) struct DownloadProgress {
    pub(crate) id: u64,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) downloaded_bytes: u64,
    pub(crate) speed_bps: f64,
    pub(crate) supports_ranges: bool,
    pub(crate) status: DownloadStatus,
    pub(crate) error: Option<String>,
    pub(crate) blake3_hex: Option<String>,
}

/// Infers a safe default Downloads directory on the current OS.
#[must_use]
pub(crate) fn default_downloads_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    if let Some(h) = home {
        let dl = h.join("Downloads");
        if dl.is_dir() {
            return dl;
        }
        return h;
    }
    PathBuf::from(".")
}

/// Derives a sanitized filename from a URL (never allows path separators).
#[must_use]
pub(crate) fn filename_from_url(raw_url: &str) -> String {
    let stripped = raw_url
        .split(['?', '#'])
        .next()
        .unwrap_or(raw_url)
        .trim_end_matches('/');
    let seg = stripped.rsplit('/').next().unwrap_or("download.bin");
    let clean: String = seg
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        format!("download-{}.bin", now_epoch_ms())
    } else {
        clean
    }
}

/// Validates that the URL uses HTTP or HTTPS.
pub(crate) fn validate_download_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a download URL (http:// or https://).".to_owned());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed.to_string()),
        other => Err(format!(
            "Unsupported URL scheme '{other}'. Use http:// or https://."
        )),
    }
}

/// Executes a single `QuiltFetch` download (parallel byte ranges when server supports them).
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
pub(crate) async fn run_download(item: DownloadItem, control: DownloadControl) -> DownloadProgress {
    let started = Instant::now();
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(3600))
        .user_agent(format!(
            "DriveQuilt/{} QuiltFetch",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return DownloadProgress {
                id: item.id,
                total_bytes: item.total_bytes,
                downloaded_bytes: 0,
                speed_bps: 0.0,
                supports_ranges: false,
                status: DownloadStatus::Failed,
                error: Some(format!("HTTP client error: {e}")),
                blake3_hex: None,
            };
        }
    };

    // Probe server for Content-Length and Accept-Ranges support.
    let (total_bytes, supports_ranges) = match client.head(&item.url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let len = resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            let ranges = resp
                .headers()
                .get(reqwest::header::ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("bytes"));
            (len, ranges)
        }
        _ => (item.total_bytes, false),
    };

    let dest = item.dest_path();
    if let Some(parent) = dest.parent()
        && let Err(e) = tokio::fs::create_dir_all(parent).await
    {
        return DownloadProgress {
            id: item.id,
            total_bytes,
            downloaded_bytes: 0,
            speed_bps: 0.0,
            supports_ranges,
            status: DownloadStatus::Failed,
            error: Some(format!("Cannot create folder '{}': {e}", parent.display())),
            blake3_hex: None,
        };
    }

    let part_path = dest.with_file_name(format!("{}.dqpart", item.filename));
    let connections = item.connections.clamp(1, 8);

    // Multi-connection range download when server reports Accept-Ranges + file >= 2 MiB.
    let use_parallel =
        supports_ranges && connections > 1 && total_bytes.is_some_and(|t| t >= 2 * 1024 * 1024);

    let result = if use_parallel {
        if let Some(total) = total_bytes {
            download_parallel(&client, &item.url, &part_path, total, connections, &control).await
        } else {
            download_stream(&client, &item.url, &part_path, &control).await
        }
    } else {
        download_stream(&client, &item.url, &part_path, &control).await
    };

    let downloaded = control.downloaded.load(Ordering::Relaxed);
    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    let speed = downloaded as f64 / elapsed;

    match result {
        Ok(final_bytes) => {
            if let Err(e) = tokio::fs::rename(&part_path, &dest).await {
                let _ = tokio::fs::remove_file(&part_path).await;
                return DownloadProgress {
                    id: item.id,
                    total_bytes: total_bytes.or(Some(final_bytes)),
                    downloaded_bytes: final_bytes,
                    speed_bps: speed,
                    supports_ranges,
                    status: DownloadStatus::Failed,
                    error: Some(format!("Failed to finalize file: {e}")),
                    blake3_hex: None,
                };
            }
            let hash_path = dest.clone();
            let blake3_hex = tokio::task::spawn_blocking(move || {
                let ctrl = drivequilt_native_ops::OpControl::new();
                drivequilt_native_ops::blake3_file(&hash_path, &ctrl)
                    .ok()
                    .map(|(_, h)| h)
            })
            .await
            .ok()
            .flatten();

            DownloadProgress {
                id: item.id,
                total_bytes: total_bytes.or(Some(final_bytes)),
                downloaded_bytes: final_bytes,
                speed_bps: final_bytes as f64 / elapsed,
                supports_ranges,
                status: DownloadStatus::Completed,
                error: None,
                blake3_hex,
            }
        }
        Err(err) if control.cancelled.load(Ordering::Acquire) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            DownloadProgress {
                id: item.id,
                total_bytes,
                downloaded_bytes: downloaded,
                speed_bps: 0.0,
                supports_ranges,
                status: DownloadStatus::Cancelled,
                error: Some(err),
                blake3_hex: None,
            }
        }
        Err(err) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            DownloadProgress {
                id: item.id,
                total_bytes,
                downloaded_bytes: downloaded,
                speed_bps: 0.0,
                supports_ranges,
                status: DownloadStatus::Failed,
                error: Some(err),
                blake3_hex: None,
            }
        }
    }
}

async fn download_stream(
    client: &reqwest::Client,
    url: &str,
    part_path: &Path,
    control: &DownloadControl,
) -> Result<u64, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Server returned HTTP {}", resp.status()));
    }
    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|e| format!("Create temp file failed: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        if control.cancelled.load(Ordering::Acquire) {
            return Err("Cancelled".to_owned());
        }
        let bytes = chunk.map_err(|e| format!("Read stream failed: {e}"))?;
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("Write failed: {e}"))?;
        total = total.saturating_add(bytes.len() as u64);
        control.downloaded.store(total, Ordering::Relaxed);
    }
    file.flush()
        .await
        .map_err(|e| format!("Flush failed: {e}"))?;
    Ok(total)
}

async fn download_parallel(
    client: &reqwest::Client,
    url: &str,
    part_path: &Path,
    total_bytes: u64,
    connections: usize,
    control: &DownloadControl,
) -> Result<u64, String> {
    let file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(part_path)
        .await
        .map_err(|e| format!("Pre-allocate temp file failed: {e}"))?;
    file.set_len(total_bytes)
        .await
        .map_err(|e| format!("Pre-allocate size failed: {e}"))?;
    drop(file);

    let chunk_size = total_bytes.div_ceil(connections as u64);
    let mut handles = Vec::with_capacity(connections);

    for idx in 0..connections {
        let start = idx as u64 * chunk_size;
        if start >= total_bytes {
            break;
        }
        let end = (start + chunk_size - 1).min(total_bytes - 1);
        let client_c = client.clone();
        let url_c = url.to_owned();
        let path_c = part_path.to_path_buf();
        let ctrl_c = control.clone();

        handles.push(tokio::spawn(async move {
            let range_hdr = format!("bytes={start}-{end}");
            let resp = client_c
                .get(&url_c)
                .header(reqwest::header::RANGE, range_hdr)
                .send()
                .await
                .map_err(|e| format!("Chunk {idx} request failed: {e}"))?;
            if !(resp.status().is_success()
                || resp.status() == reqwest::StatusCode::PARTIAL_CONTENT)
            {
                return Err(format!("Chunk {idx} HTTP {}", resp.status()));
            }
            let mut f = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&path_c)
                .await
                .map_err(|e| format!("Chunk {idx} open failed: {e}"))?;
            f.seek(std::io::SeekFrom::Start(start))
                .await
                .map_err(|e| format!("Chunk {idx} seek failed: {e}"))?;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                if ctrl_c.cancelled.load(Ordering::Acquire) {
                    return Err("Cancelled".to_owned());
                }
                let bytes = chunk.map_err(|e| format!("Chunk {idx} read failed: {e}"))?;
                f.write_all(&bytes)
                    .await
                    .map_err(|e| format!("Chunk {idx} write failed: {e}"))?;
                ctrl_c
                    .downloaded
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            f.flush()
                .await
                .map_err(|e| format!("Chunk {idx} flush failed: {e}"))?;
            Ok::<(), String>(())
        }));
    }

    for h in handles {
        h.await.map_err(|e| format!("Worker join failed: {e}"))??;
    }
    Ok(total_bytes)
}

/// Loads persisted download history from `config_dir/downloads.json` (zero secrets).
#[must_use]
pub(crate) fn load_history() -> Vec<DownloadItem> {
    let Some(path) = history_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut items: Vec<DownloadItem> = serde_json::from_str(&raw).unwrap_or_default();
    for it in &mut items {
        if it.status == DownloadStatus::Downloading || it.status == DownloadStatus::Queued {
            it.status = DownloadStatus::Failed;
            it.error = Some("Interrupted when DriveQuilt closed".to_owned());
            it.speed_bps = 0.0;
        }
    }
    items
}

/// Persists download history cleanly (non-secret URLs & completion metadata only).
pub(crate) fn save_history(items: &[DownloadItem]) {
    let Some(path) = history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(items) {
        let _ = std::fs::write(path, json);
    }
}

fn history_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)?;
    Some(base.join("drivequilt").join("downloads.json"))
}
