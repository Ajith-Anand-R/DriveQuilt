//! Supervised loopback HTTP RC daemon & typed RPC client for `rclone`.
//!
//! Security properties:
//! - Binds strictly to `127.0.0.1:<ephemeral_port>` (never wildcard or LAN).
//! - Always enables HTTP Basic Auth with per-session CSPRNG credentials.
//! - Passes `--config NUL` (Windows) / `--config /dev/null` (Unix) so `rclone`
//!   never reads or writes plaintext token config files on disk.
//! - Loopback `reqwest::Client` disables system HTTP proxies (`.no_proxy()`).
//! - Scrubs secret values and credentials from all returned error messages.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use drivequilt_core::{DriveQuiltError, DriveQuiltResult};
use futures::StreamExt;
use rand::RngExt as _;
use reqwest::header::{AUTHORIZATION, HeaderValue, RANGE};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

use crate::provider::BoxByteStream;
use crate::rclone::discovery::{find_rclone_binary, hide_console_window};

/// Returns the OS null device path recognized by `rclone` as in-memory-only config.
#[must_use]
pub const fn null_config_path() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

/// Sanitizes a `DriveQuilt` provider slug into a valid `rclone` in-memory remote name.
#[must_use]
pub fn sanitize_remote_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 3);
    out.push_str("dq_");
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

/// Metadata entry returned by `operations/list` and `operations/stat`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RcloneListItem {
    /// Path relative to the listed root.
    #[serde(default)]
    pub path: String,
    /// Entry filename.
    #[serde(default)]
    pub name: String,
    /// Byte size (`-1` or `0` for directories).
    #[serde(default)]
    pub size: i64,
    /// MIME content type hint if known.
    #[serde(default)]
    pub mime_type: String,
    /// RFC 3339 modification timestamp (empty string if unknown).
    #[serde(default)]
    pub mod_time: String,
    /// `true` when the entry is a directory.
    #[serde(default)]
    pub is_dir: bool,
    /// Available checksum digests keyed by lowercase algorithm name.
    #[serde(default)]
    pub hashes: BTreeMap<String, String>,
    /// Optional immutable provider-native object ID.
    #[serde(rename = "ID", default)]
    pub id: String,
    /// Optional original ID.
    #[serde(rename = "OrigID", default)]
    pub orig_id: String,
    /// Optional storage tier.
    #[serde(default)]
    pub tier: String,
}

/// Quota information returned by `operations/about`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RcloneAbout {
    /// Total capacity in bytes.
    pub total: Option<i64>,
    /// Used bytes.
    pub used: Option<i64>,
    /// Trashed bytes.
    pub trashed: Option<i64>,
    /// Other/non-file used bytes.
    pub other: Option<i64>,
    /// Available free bytes.
    pub free: Option<i64>,
}

/// Backend feature flags and metadata returned by `operations/fsinfo`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RcloneFsInfo {
    /// Backend name.
    #[serde(default)]
    pub name: String,
    /// Root path string.
    #[serde(default)]
    pub root: String,
    /// Human-readable description.
    #[serde(rename = "String", default)]
    pub display: String,
    /// Supported hash algorithm names.
    #[serde(default)]
    pub hashes: Vec<String>,
    /// Timestamp precision in nanoseconds.
    #[serde(default)]
    pub precision: i64,
    /// Optional feature booleans reported by the backend.
    #[serde(default)]
    pub features: BTreeMap<String, Value>,
}

impl RcloneFsInfo {
    /// Reads a boolean backend feature flag safely.
    #[must_use]
    pub fn feature(&self, name: &str) -> bool {
        self.features
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

/// Single option descriptor from `config/providers`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RcloneBackendOption {
    /// Parameter key name.
    #[serde(default)]
    pub name: String,
    /// Help text.
    #[serde(default)]
    pub help: String,
    /// Default value serialized as JSON.
    #[serde(default)]
    pub default_str: String,
    /// `true` if the field contains a password/secret.
    #[serde(default)]
    pub is_password: bool,
    /// `true` if required for initial configuration.
    #[serde(default)]
    pub required: bool,
    /// `true` if the option is considered advanced.
    #[serde(default)]
    pub advanced: bool,
}

/// Backend descriptor returned by `config/providers`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RcloneBackendProvider {
    /// Backend type name (e.g., `s3`, `drive`, `mega`, `pcloud`, `protondrive`).
    #[serde(default)]
    pub name: String,
    /// Short description.
    #[serde(default)]
    pub description: String,
    /// Prefix used in remote specs.
    #[serde(default)]
    pub prefix: String,
    /// Configuration options accepted by this backend.
    #[serde(default)]
    pub options: Vec<RcloneBackendOption>,
}

/// Status returned by `job/status`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RcloneJobStatus {
    /// Numeric job identifier.
    #[serde(default)]
    pub id: i64,
    /// Whether the job has finished.
    #[serde(default)]
    pub finished: bool,
    /// Whether the job succeeded.
    #[serde(default)]
    pub success: bool,
    /// Non-empty error message on failure.
    #[serde(default)]
    pub error: String,
    /// Elapsed runtime in seconds.
    #[serde(default)]
    pub duration: f64,
    /// Stats group name (e.g. `job/1`).
    #[serde(default)]
    pub group: String,
    /// Output JSON payload once finished.
    #[serde(default)]
    pub output: Value,
}

/// Live transfer stats returned by `core/stats`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RcloneTransferStats {
    /// Bytes transferred so far.
    #[serde(default)]
    pub bytes: u64,
    /// Total bytes queued for transfer.
    #[serde(default)]
    pub total_bytes: u64,
    /// Current transfer rate in bytes/sec.
    #[serde(default)]
    pub speed: f64,
    /// Number of files transferred.
    #[serde(default)]
    pub transfers: u64,
    /// Total files queued.
    #[serde(default)]
    pub total_transfers: u64,
    /// Number of errors encountered.
    #[serde(default)]
    pub errors: u64,
    /// Number of checks performed.
    #[serde(default)]
    pub checks: u64,
    /// Number of deletes performed.
    #[serde(default)]
    pub deletes: u64,
    /// Estimated seconds remaining.
    pub eta: Option<f64>,
}

/// Options for invoking `sync/copy`, `sync/sync`, or `sync/move` through RC.
#[derive(Debug, Clone, Default)]
pub struct RcloneSyncOptions {
    /// Source remote spec (e.g., `C:\docs` or `dq_src:folder`).
    pub src_fs: String,
    /// Destination remote spec (e.g., `dq_dst:backup`).
    pub dst_fs: String,
    /// Create empty source directories on destination.
    pub create_empty_src_dirs: bool,
    /// When `true`, performs dry-run preview without modifying destination.
    pub dry_run: bool,
    /// Optional backup directory spec for overwritten/deleted files (`--backup-dir`).
    pub backup_dir: Option<String>,
    /// Compare checksums rather than modtime/size.
    pub checksum: bool,
    /// Optional max-delete safety cap (`--max-delete`).
    pub max_delete: Option<i64>,
    /// Optional filter rules (e.g., `["- *.tmp", "- .git/**"]`).
    pub filter_rules: Vec<String>,
    /// Optional parallel transfer count.
    pub transfers: Option<u32>,
    /// Optional parallel checker count.
    pub checkers: Option<u32>,
}

/// Options for invoking `operations/check`.
#[derive(Debug, Clone)]
pub struct RcloneCheckOptions {
    /// Source remote spec.
    pub src_fs: String,
    /// Destination remote spec.
    pub dst_fs: String,
    /// Verify one-way only (every file on `src_fs` must match on `dst_fs`).
    pub one_way: bool,
    /// Download both sides and verify byte-for-byte when hashes are unavailable.
    pub download: bool,
}

/// Result returned by `operations/check`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RcloneCheckReport {
    /// `true` if zero differences/missing/error entries were found.
    #[serde(default)]
    pub success: bool,
    /// Textual summary (`"OK"` or error description).
    #[serde(default)]
    pub status: String,
    /// Hash algorithm used, if any.
    #[serde(default)]
    pub hash_type: String,
    /// Files missing on source.
    #[serde(default)]
    pub missing_on_src: Vec<String>,
    /// Files missing on destination.
    #[serde(default)]
    pub missing_on_dst: Vec<String>,
    /// Files that differed.
    #[serde(default)]
    pub differ: Vec<String>,
    /// Files that errored while checking.
    #[serde(default)]
    pub error: Vec<String>,
}

struct DaemonInner {
    base_url: String,
    auth_header: HeaderValue,
    child: AsyncMutex<Option<tokio::process::Child>>,
    pid_guard: Arc<Mutex<Option<tokio::process::Child>>>,
    client: reqwest::Client,
    binary_path: PathBuf,
    secrets_to_redact: Mutex<Vec<String>>,
    configured_remotes: AsyncMutex<BTreeMap<String, String>>,
}

/// Supervised loopback-only `rclone rcd` daemon with ephemeral CSPRNG authentication
/// and zero plaintext config persistence on disk.
#[derive(Clone)]
pub struct RcloneDaemon {
    inner: Arc<DaemonInner>,
}

impl RcloneDaemon {
    /// Spawns a new loopback-only `rclone rcd` subprocess with ephemeral credentials.
    pub async fn start(explicit_binary: Option<&Path>) -> DriveQuiltResult<Self> {
        let binary_path =
            find_rclone_binary(explicit_binary).ok_or_else(|| DriveQuiltError::InvalidConfig {
                reason: "rclone binary not found; install rclone, set DRIVEQUILT_RCLONE_BIN, or run scripts/build_rclone.*"
                    .to_owned(),
            })?;
        if !binary_path.is_file() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("rclone binary '{}' does not exist", binary_path.display()),
            });
        }

        let port = pick_loopback_port()?;
        let rc_user = format!("dq-{}", random_hex(8));
        let rc_pass = SecretString::from(random_hex(24));
        let auth_raw = format!("{rc_user}:{}", rc_pass.expose_secret());
        let encoded = base64::engine::general_purpose::STANDARD.encode(auth_raw.as_bytes());
        let auth_header = HeaderValue::from_str(&format!("Basic {encoded}")).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to construct loopback auth header: {err}"))
        })?;

        let addr = format!("127.0.0.1:{port}");
        let base_url = format!("http://{addr}");

        let mut cmd = tokio::process::Command::new(&binary_path);
        cmd.arg("rcd")
            .arg("--rc-addr")
            .arg(&addr)
            .arg("--rc-user")
            .arg(&rc_user)
            .arg("--rc-pass")
            .arg(rc_pass.expose_secret())
            .arg("--rc-serve")
            .arg("--rc-enable-metrics=false")
            .arg("--config")
            .arg(null_config_path())
            .arg("--ask-password=false")
            .arg("--log-level=ERROR")
            .arg("--rc-job-expire-duration=10m")
            .arg("--rc-job-expire-interval=1m")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        hide_console_window(&mut cmd);

        let child = cmd.spawn().map_err(|err| DriveQuiltError::Io {
            context: format!("spawn rclone rcd ({})", binary_path.display()),
            message: err.to_string(),
        })?;

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|err| {
                DriveQuiltError::Internal(format!("failed to build loopback HTTP client: {err}"))
            })?;

        let secrets_to_redact = vec![rc_pass.expose_secret().to_owned(), encoded];
        let daemon = Self {
            inner: Arc::new(DaemonInner {
                base_url,
                auth_header,
                child: AsyncMutex::new(Some(child)),
                pid_guard: Arc::new(Mutex::new(None)),
                client,
                binary_path,
                secrets_to_redact: Mutex::new(secrets_to_redact),
                configured_remotes: AsyncMutex::new(BTreeMap::new()),
            }),
        };

        daemon.wait_until_ready().await?;
        Ok(daemon)
    }

    /// Returns the path to the running `rclone` binary.
    #[must_use]
    pub fn binary_path(&self) -> &Path {
        &self.inner.binary_path
    }

    /// Returns the loopback base URL (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    async fn wait_until_ready(&self) -> DriveQuiltResult<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut last_err = String::new();
        while tokio::time::Instant::now() < deadline {
            match self.call_raw("core/version", json!({}), None).await {
                Ok(_) => return Ok(()),
                Err(err) => {
                    last_err = err.to_string();
                }
            }
            if let Some(child) = self.inner.child.lock().await.as_mut()
                && let Ok(Some(status)) = child.try_wait()
            {
                return Err(DriveQuiltError::ProviderUnavailable {
                    provider: "rclone".to_owned(),
                    reason: format!("rclone rcd exited early with status {status}: {last_err}"),
                });
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(DriveQuiltError::ProviderUnavailable {
            provider: "rclone".to_owned(),
            reason: format!("rclone rcd did not become ready within 10s: {last_err}"),
        })
    }

    /// Sends an authenticated JSON POST request to an `rclone` RC endpoint.
    pub async fn call(&self, endpoint: &str, body: Value) -> DriveQuiltResult<Value> {
        self.call_raw(endpoint, body, None).await
    }

    /// Sends an authenticated RC request with optional `Prefer: respond-async`, returning
    /// `(job_id, json_payload)`.
    pub async fn call_async(
        &self,
        endpoint: &str,
        body: Value,
    ) -> DriveQuiltResult<(Option<i64>, Value)> {
        let mut req_body = body;
        if let Some(obj) = req_body.as_object_mut() {
            obj.insert("_async".to_owned(), Value::Bool(true));
        }
        self.call_raw_with_job(endpoint, req_body).await
    }

    async fn call_raw(
        &self,
        endpoint: &str,
        body: Value,
        extra_timeout: Option<Duration>,
    ) -> DriveQuiltResult<Value> {
        let url = format!(
            "{}/{}",
            self.inner.base_url,
            endpoint.trim_start_matches('/')
        );
        let mut req = self
            .inner
            .client
            .post(&url)
            .header(AUTHORIZATION, self.inner.auth_header.clone())
            .json(&body);
        if let Some(t) = extra_timeout {
            req = req.timeout(t);
        }
        let resp = req
            .send()
            .await
            .map_err(|err| DriveQuiltError::ProviderUnavailable {
                provider: "rclone".to_owned(),
                reason: self.redact(&format!("RC call '{endpoint}' transport failed: {err}")),
            })?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(self.map_rc_error(endpoint, status.as_u16(), &text));
        }
        if text.trim().is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_str(&text).map_err(|err| {
            DriveQuiltError::Internal(format!("invalid JSON from rclone RC '{endpoint}': {err}"))
        })
    }

    async fn call_raw_with_job(
        &self,
        endpoint: &str,
        body: Value,
    ) -> DriveQuiltResult<(Option<i64>, Value)> {
        let url = format!(
            "{}/{}",
            self.inner.base_url,
            endpoint.trim_start_matches('/')
        );
        let resp = self
            .inner
            .client
            .post(&url)
            .header(AUTHORIZATION, self.inner.auth_header.clone())
            .json(&body)
            .send()
            .await
            .map_err(|err| DriveQuiltError::ProviderUnavailable {
                provider: "rclone".to_owned(),
                reason: self.redact(&format!("RC async call '{endpoint}' failed: {err}")),
            })?;
        let job_id = resp
            .headers()
            .get("x-rclone-jobid")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok());
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(self.map_rc_error(endpoint, status.as_u16(), &text));
        }
        let val = if text.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&text).map_err(|err| {
                DriveQuiltError::Internal(format!(
                    "invalid JSON from rclone RC '{endpoint}': {err}"
                ))
            })?
        };
        let returned_job_id = job_id.or_else(|| val.get("jobid").and_then(Value::as_i64));
        Ok((returned_job_id, val))
    }

    fn map_rc_error(&self, endpoint: &str, status: u16, body: &str) -> DriveQuiltError {
        let msg = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| body.trim().to_owned());
        let clean = self.redact(&msg);
        let lower = clean.to_ascii_lowercase();
        if lower.contains("object not found")
            || lower.contains("directory not found")
            || lower.contains("not found")
        {
            return DriveQuiltError::NotFound { path: clean };
        }
        if lower.contains("directory not empty") {
            return DriveQuiltError::DirectoryNotEmpty { path: clean };
        }
        if lower.contains("is a directory") {
            return DriveQuiltError::IsADirectory { path: clean };
        }
        if lower.contains("permission denied") || lower.contains("access denied") {
            return DriveQuiltError::PermissionDenied { path: clean };
        }
        if lower.contains("doesn't support") || lower.contains("not supported") {
            return DriveQuiltError::UnsupportedOperation {
                provider: "rclone".to_owned(),
                operation: format!("{endpoint}: {clean}"),
            };
        }
        if status == 401 || status == 403 {
            return DriveQuiltError::PermissionDenied { path: clean };
        }
        DriveQuiltError::Io {
            context: format!("rclone:{endpoint}"),
            message: format!("HTTP {status}: {clean}"),
        }
    }

    fn redact(&self, input: &str) -> String {
        let mut out = input.to_owned();
        if let Ok(secrets) = self.inner.secrets_to_redact.lock() {
            for s in secrets.iter() {
                if s.len() >= 4 {
                    out = out.replace(s, "[REDACTED]");
                }
            }
        }
        out
    }

    fn remember_secret(&self, secret: &str) {
        if secret.len() >= 4
            && let Ok(mut secrets) = self.inner.secrets_to_redact.lock()
            && !secrets.iter().any(|existing| existing == secret)
        {
            secrets.push(secret.to_owned());
        }
    }

    /// Registers or updates an in-memory remote configuration inside `rclone rcd`.
    /// Because the daemon runs with `--config NUL|/dev/null`, zero secrets touch disk.
    pub async fn configure_remote(
        &self,
        remote_name: &str,
        backend_type: &str,
        public_options: &BTreeMap<String, String>,
        secret_options: &BTreeMap<String, SecretString>,
        obscure_passwords: bool,
    ) -> DriveQuiltResult<()> {
        let mut params = serde_json::Map::new();
        for (k, v) in public_options {
            params.insert(k.clone(), Value::String(v.clone()));
        }
        for (k, v) in secret_options {
            self.remember_secret(v.expose_secret());
            params.insert(k.clone(), Value::String(v.expose_secret().to_owned()));
        }

        let body = json!({
            "name": remote_name,
            "type": backend_type,
            "parameters": params,
            "opt": {
                "obscure": obscure_passwords,
                "noOutput": true,
                "nonInteractive": true,
            }
        });
        let _ = self.call("config/create", body).await?;
        let mut map = self.inner.configured_remotes.lock().await;
        map.insert(remote_name.to_owned(), backend_type.to_owned());
        Ok(())
    }

    /// Removes an in-memory remote definition from the daemon.
    pub async fn delete_remote(&self, remote_name: &str) -> DriveQuiltResult<()> {
        let _ = self
            .call("config/delete", json!({ "name": remote_name }))
            .await?;
        let mut map = self.inner.configured_remotes.lock().await;
        map.remove(remote_name);
        Ok(())
    }

    /// Returns the running `rclone` daemon's version string.
    pub async fn version(&self) -> DriveQuiltResult<String> {
        let val = self.call("core/version", json!({})).await?;
        Ok(val
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned())
    }

    /// Discovers every backend provider compiled into the running `rclone` binary.
    pub async fn list_backends(&self) -> DriveQuiltResult<Vec<RcloneBackendProvider>> {
        let val = self.call("config/providers", json!({})).await?;
        let arr = val.get("providers").cloned().unwrap_or_else(|| json!([]));
        serde_json::from_value(arr).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to parse config/providers: {err}"))
        })
    }

    /// Queries backend capabilities and hash types for `fs_spec` (`remote:path`).
    pub async fn fs_info(&self, fs_spec: &str) -> DriveQuiltResult<RcloneFsInfo> {
        let val = self
            .call("operations/fsinfo", json!({ "fs": fs_spec }))
            .await?;
        serde_json::from_value(val).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to parse operations/fsinfo: {err}"))
        })
    }

    /// Lists entries under `fs_spec` + `remote_path`.
    pub async fn list(
        &self,
        fs_spec: &str,
        remote_path: &str,
        recurse: bool,
        show_hash: bool,
    ) -> DriveQuiltResult<Vec<RcloneListItem>> {
        let val = self
            .call(
                "operations/list",
                json!({
                    "fs": fs_spec,
                    "remote": remote_path,
                    "opt": {
                        "recurse": recurse,
                        "showHash": show_hash,
                        "showOrigIDs": true,
                    }
                }),
            )
            .await?;
        let list_val = val.get("list").cloned().unwrap_or_else(|| json!([]));
        serde_json::from_value(list_val).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to parse operations/list: {err}"))
        })
    }

    /// Retrieves metadata for a single file or directory; returns `None` when not found.
    pub async fn stat(
        &self,
        fs_spec: &str,
        remote_path: &str,
        show_hash: bool,
    ) -> DriveQuiltResult<Option<RcloneListItem>> {
        let val = self
            .call(
                "operations/stat",
                json!({
                    "fs": fs_spec,
                    "remote": remote_path,
                    "opt": {
                        "showHash": show_hash,
                        "showOrigIDs": true,
                    }
                }),
            )
            .await?;
        let Some(item) = val.get("item") else {
            return Ok(None);
        };
        if item.is_null() {
            return Ok(None);
        }
        serde_json::from_value(item.clone())
            .map(Some)
            .map_err(|err| {
                DriveQuiltError::Internal(format!("failed to parse operations/stat: {err}"))
            })
    }

    /// Queries storage quota via `operations/about`.
    pub async fn about(&self, fs_spec: &str) -> DriveQuiltResult<RcloneAbout> {
        let val = self
            .call("operations/about", json!({ "fs": fs_spec }))
            .await?;
        serde_json::from_value(val).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to parse operations/about: {err}"))
        })
    }

    /// Creates a directory (and missing parents where supported).
    pub async fn mkdir(&self, fs_spec: &str, remote_path: &str) -> DriveQuiltResult<()> {
        let _ = self
            .call(
                "operations/mkdir",
                json!({ "fs": fs_spec, "remote": remote_path }),
            )
            .await?;
        Ok(())
    }

    /// Removes an empty directory.
    pub async fn rmdir(&self, fs_spec: &str, remote_path: &str) -> DriveQuiltResult<()> {
        let _ = self
            .call(
                "operations/rmdir",
                json!({ "fs": fs_spec, "remote": remote_path }),
            )
            .await?;
        Ok(())
    }

    /// Deletes a single file.
    pub async fn delete_file(&self, fs_spec: &str, remote_path: &str) -> DriveQuiltResult<()> {
        let _ = self
            .call(
                "operations/deletefile",
                json!({ "fs": fs_spec, "remote": remote_path }),
            )
            .await?;
        Ok(())
    }

    /// Copies a single file (server-side when both sides are on the same remote).
    pub async fn copy_file(
        &self,
        src_fs: &str,
        src_remote: &str,
        dst_fs: &str,
        dst_remote: &str,
    ) -> DriveQuiltResult<()> {
        let _ = self
            .call(
                "operations/copyfile",
                json!({
                    "srcFs": src_fs,
                    "srcRemote": src_remote,
                    "dstFs": dst_fs,
                    "dstRemote": dst_remote,
                }),
            )
            .await?;
        Ok(())
    }

    /// Moves/renames a single file (server-side when supported).
    pub async fn move_file(
        &self,
        src_fs: &str,
        src_remote: &str,
        dst_fs: &str,
        dst_remote: &str,
    ) -> DriveQuiltResult<()> {
        let _ = self
            .call(
                "operations/movefile",
                json!({
                    "srcFs": src_fs,
                    "srcRemote": src_remote,
                    "dstFs": dst_fs,
                    "dstRemote": dst_remote,
                }),
            )
            .await?;
        Ok(())
    }

    /// Opens a streaming download via loopback `--rc-serve` (`GET /[fs]/path`).
    pub async fn read_stream(
        &self,
        fs_spec: &str,
        remote_path: &str,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        let trimmed = remote_path.trim_start_matches('/');
        let encoded_path = trimmed
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
            .collect::<Vec<_>>()
            .join("/");
        let encoded_fs = fs_spec
            .replace('%', "%25")
            .replace('#', "%23")
            .replace('?', "%3F");
        let url = format!("{}/[{encoded_fs}]/{encoded_path}", self.inner.base_url);

        let mut req = self
            .inner
            .client
            .get(&url)
            .header(AUTHORIZATION, self.inner.auth_header.clone());
        if let Some(r) = range {
            if r.end <= r.start {
                return Err(DriveQuiltError::InvalidRange {
                    path: remote_path.to_owned(),
                    reason: format!("empty or inverted byte range {}..{}", r.start, r.end),
                });
            }
            let inclusive_end = r.end - 1;
            req = req.header(RANGE, format!("bytes={}-{inclusive_end}", r.start));
        }

        let resp = req.send().await.map_err(|err| DriveQuiltError::Io {
            context: format!("rclone stream '{remote_path}'"),
            message: self.redact(&err.to_string()),
        })?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(DriveQuiltError::NotFound {
                path: remote_path.to_owned(),
            });
        }
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(DriveQuiltError::InvalidRange {
                path: remote_path.to_owned(),
                reason: "HTTP 416 Range Not Satisfiable".to_owned(),
            });
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(self.map_rc_error("serve", status.as_u16(), &body));
        }

        let stream = resp.bytes_stream().map(|res| {
            res.map_err(|err| DriveQuiltError::Io {
                context: "rclone download stream".to_owned(),
                message: err.to_string(),
            })
        });
        Ok(Box::pin(stream))
    }

    /// Reads an exact `[start..end)` byte range into memory.
    pub async fn read_range(
        &self,
        fs_spec: &str,
        remote_path: &str,
        range: Range<u64>,
    ) -> DriveQuiltResult<Bytes> {
        let mut stream = self.read_stream(fs_spec, remote_path, Some(range)).await?;
        let mut buf = Vec::new();
        while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk?);
        }
        Ok(Bytes::from(buf))
    }

    /// Executes `sync/copy`, `sync/sync`, or `sync/move` as a supervised async job
    /// with per-request `_config` / `_filter` and cooperative cancellation.
    pub async fn run_sync_operation(
        &self,
        op: &str,
        opts: &RcloneSyncOptions,
        cancel: &CancellationToken,
    ) -> DriveQuiltResult<RcloneTransferStats> {
        let endpoint = match op {
            "copy" => "sync/copy",
            "sync" => "sync/sync",
            "move" => "sync/move",
            other => {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("unsupported rclone sync op '{other}'"),
                });
            }
        };

        let mut config_map = serde_json::Map::new();
        if opts.dry_run {
            config_map.insert("DryRun".to_owned(), Value::Bool(true));
        }
        if opts.checksum {
            config_map.insert("CheckSum".to_owned(), Value::Bool(true));
        }
        if let Some(ref bdir) = opts.backup_dir {
            config_map.insert("BackupDir".to_owned(), Value::String(bdir.clone()));
        }
        if let Some(max_del) = opts.max_delete {
            config_map.insert("MaxDelete".to_owned(), json!(max_del));
        }
        if let Some(t) = opts.transfers {
            config_map.insert("Transfers".to_owned(), json!(t));
        }
        if let Some(c) = opts.checkers {
            config_map.insert("Checkers".to_owned(), json!(c));
        }

        let mut body = json!({
            "srcFs": opts.src_fs,
            "dstFs": opts.dst_fs,
            "createEmptySrcDirs": opts.create_empty_src_dirs,
        });
        if !config_map.is_empty()
            && let Some(obj) = body.as_object_mut()
        {
            obj.insert("_config".to_owned(), Value::Object(config_map));
        }
        if !opts.filter_rules.is_empty()
            && let Some(obj) = body.as_object_mut()
        {
            obj.insert(
                "_filter".to_owned(),
                json!({ "FilterRule": opts.filter_rules }),
            );
        }

        let (job_id, _) = self.call_async(endpoint, body).await?;
        let Some(job_id) = job_id else {
            return Ok(RcloneTransferStats::default());
        };
        let status = self.wait_for_job(job_id, cancel).await?;
        let transfer_stats = self.job_stats(&status.group).await.unwrap_or_default();
        if !status.success {
            return Err(DriveQuiltError::Io {
                context: format!("rclone:{endpoint}"),
                message: self.redact(&status.error),
            });
        }
        Ok(transfer_stats)
    }

    /// Executes `operations/check` as a supervised async job with cancellation support.
    pub async fn run_check(
        &self,
        opts: &RcloneCheckOptions,
        cancel: &CancellationToken,
    ) -> DriveQuiltResult<RcloneCheckReport> {
        let body = json!({
            "srcFs": opts.src_fs,
            "dstFs": opts.dst_fs,
            "oneWay": opts.one_way,
            "download": opts.download,
            "missingOnSrc": true,
            "missingOnDst": true,
            "differ": true,
            "error": true,
        });
        let (job_id, immediate) = self.call_async("operations/check", body).await?;
        let output = if let Some(jid) = job_id {
            let status = self.wait_for_job(jid, cancel).await?;
            status.output
        } else {
            immediate
        };
        serde_json::from_value(output).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to parse operations/check report: {err}"))
        })
    }

    /// Polls `job/status` until completion, stopping the remote job if `cancel` fires.
    pub async fn wait_for_job(
        &self,
        job_id: i64,
        cancel: &CancellationToken,
    ) -> DriveQuiltResult<RcloneJobStatus> {
        loop {
            if cancel.is_cancelled() {
                let _ = self.stop_job(job_id).await;
                return Err(DriveQuiltError::TransferCancelled {
                    bytes_transferred: 0,
                });
            }
            let val = self.call("job/status", json!({ "jobid": job_id })).await?;
            let status: RcloneJobStatus = serde_json::from_value(val).map_err(|err| {
                DriveQuiltError::Internal(format!("failed to parse job/status: {err}"))
            })?;
            if status.finished {
                return Ok(status);
            }
            tokio::select! {
                () = cancel.cancelled() => {
                    let _ = self.stop_job(job_id).await;
                    return Err(DriveQuiltError::TransferCancelled {
                        bytes_transferred: 0,
                    });
                }
                () = tokio::time::sleep(Duration::from_millis(120)) => {}
            }
        }
    }

    /// Stops a running async `rclone` RC job cleanly.
    pub async fn stop_job(&self, job_id: i64) -> DriveQuiltResult<()> {
        let _ = self.call("job/stop", json!({ "jobid": job_id })).await?;
        Ok(())
    }

    /// Fetches transfer statistics for a job group (e.g. `job/1`).
    pub async fn job_stats(&self, group: &str) -> DriveQuiltResult<RcloneTransferStats> {
        let val = self.call("core/stats", json!({ "group": group })).await?;
        serde_json::from_value(val)
            .map_err(|err| DriveQuiltError::Internal(format!("failed to parse core/stats: {err}")))
    }

    /// Gracefully stops the supervised `rclone rcd` subprocess via `core/quit`.
    pub async fn shutdown(&self) {
        let _ =
            tokio::time::timeout(Duration::from_secs(2), self.call("core/quit", json!({}))).await;
        if let Some(mut child) = self.inner.child.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        let _ = &self.inner.pid_guard;
    }
}

fn pick_loopback_port() -> DriveQuiltResult<u16> {
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").map_err(|err| DriveQuiltError::Io {
            context: "bind loopback port for rclone rcd".to_owned(),
            message: err.to_string(),
        })?;
    let port = listener
        .local_addr()
        .map_err(|err| DriveQuiltError::Io {
            context: "inspect loopback port for rclone rcd".to_owned(),
            message: err.to_string(),
        })?
        .port();
    drop(listener);
    Ok(port)
}

fn random_hex(num_bytes: usize) -> String {
    let mut rng = rand::rng();
    let mut buf = vec![0u8; num_bytes];
    rng.fill(&mut buf[..]);
    let mut out = String::with_capacity(num_bytes * 2);
    for b in buf {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{b:02x}"));
    }
    out
}
