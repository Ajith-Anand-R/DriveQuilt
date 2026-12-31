//! Spacedrive-inspired tiered incremental indexer walking any [`StorageProvider`].
//!
//! Patterns reused conceptually from Apache-2.0 Spacedrive (post-2026-03-24):
//! - Tiered scanning (`Shallow` metadata-only, `Content` fast partial/full `blake3` identity,
//!   `Deep` reserved for Phase 8 thumbnails/EXIF).
//! - Fast partial content-identity fingerprint: hashes `size_le_u64 || first_64KiB || last_64KiB`
//!   via `blake3` when `size > 128 KiB` (avoiding full multi-GB reads across cloud links).
//! - Durable `index_runs` checkpointing of progress and pending directory queue.

use std::collections::VecDeque;
use std::time::Instant;

use drivequilt_core::{EntryKind, EntryMetadata, ProviderPath};
use drivequilt_storage::StorageProvider;
use futures::StreamExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::db::MetadataDb;
use crate::error::{MetadataError, MetadataResult};
use crate::migrations::unix_epoch_ms;
use crate::models::{AccountRecord, DEFAULT_BATCH_SIZE, EntryRecord, IndexMode, IndexRunSummary};

/// Size of head/tail slice used for fast partial content-identity fingerprinting (`64 KiB`).
const PARTIAL_WINDOW_BYTES: u64 = 64 * 1024;
/// Files up to `2 * PARTIAL_WINDOW_BYTES` (`128 KiB`) are hashed completely with `blake3`.
const FULL_HASH_THRESHOLD_BYTES: u64 = PARTIAL_WINDOW_BYTES * 2;

/// Options controlling an indexing run.
#[derive(Debug, Clone)]
pub struct IndexOptions {
    /// Tiered indexing depth (`Shallow` default).
    pub mode: IndexMode,
    /// Number of entries buffered per `SQLite` transaction.
    pub batch_size: usize,
    /// Whether to prune stale rows after a **complete, error-free, uncancelled** root scan.
    pub prune_stale: bool,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            mode: IndexMode::Shallow,
            batch_size: DEFAULT_BATCH_SIZE,
            prune_stale: true,
        }
    }
}

/// Computes a fast `blake3` content identity for a file on `provider`.
///
/// - For files `<= 128 KiB`: streams the full file and returns `("blake3", hex)`.
/// - For larger files when `range_read` is supported: hashes `size_le_u64 || head(64KiB) || tail(64KiB)`
///   and returns `("blake3-partial", hex)`.
/// - Returns `Ok(None)` for zero-byte/unknown-size or non-readable entries.
pub async fn compute_content_identity(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    size_bytes: Option<u64>,
    cancel: &CancellationToken,
) -> MetadataResult<Option<(String, String)>> {
    let Some(size) = size_bytes else {
        return Ok(None);
    };
    if size == 0 {
        return Ok(Some((
            "blake3".to_owned(),
            blake3::hash(&[]).to_hex().to_string(),
        )));
    }
    let caps = provider.descriptor().capabilities;
    if size > FULL_HASH_THRESHOLD_BYTES && caps.range_read {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&size.to_le_bytes());

        let head = provider.read_range(path, 0..PARTIAL_WINDOW_BYTES).await?;
        hasher.update(&head);

        let tail_start = size.saturating_sub(PARTIAL_WINDOW_BYTES);
        let tail = provider.read_range(path, tail_start..size).await?;
        hasher.update(&tail);

        return Ok(Some((
            "blake3-partial".to_owned(),
            hasher.finalize().to_hex().to_string(),
        )));
    }

    if size <= FULL_HASH_THRESHOLD_BYTES {
        let mut stream = provider.read_stream(path, None).await?;
        let mut hasher = blake3::Hasher::new();
        while let Some(chunk) = stream.next().await {
            if cancel.is_cancelled() {
                return Err(MetadataError::Cancelled);
            }
            let bytes = chunk?;
            hasher.update(&bytes);
        }
        return Ok(Some((
            "blake3".to_owned(),
            hasher.finalize().to_hex().to_string(),
        )));
    }

    Ok(None)
}

/// Walks `start_path` on `provider` and upserts discovered metadata into `db`.
pub async fn index_provider(
    db: &MetadataDb,
    provider: &dyn StorageProvider,
    start_path: &ProviderPath,
    options: &IndexOptions,
    cancel: &CancellationToken,
) -> MetadataResult<IndexRunSummary> {
    if options.mode == IndexMode::Deep {
        return Err(MetadataError::Unsupported(
            "IndexMode::Deep (thumbnails/EXIF) is reserved for Phase 8".to_owned(),
        ));
    }

    let started_instant = Instant::now();
    let scan_started_ms = unix_epoch_ms();
    let desc = provider.descriptor();
    let health = provider.health().await;
    let quota = provider.quota().await.ok();

    let account_id = resolve_or_create_account_id(db, desc.id.as_str()).await?;
    let account_record = AccountRecord {
        id: account_id.clone(),
        provider_kind: desc.kind.to_string(),
        label: desc.id.to_string(),
        display_name: desc.display_name.clone(),
        root_locator: desc.location.clone(),
        volume_uuid: None,
        capabilities: desc.capabilities,
        quota_total: quota.as_ref().and_then(|q| q.total_bytes),
        quota_used: quota.as_ref().and_then(|q| q.used_bytes),
        quota_shared: quota.as_ref().is_some_and(|q| q.is_shared),
        health_state: AccountRecord::health_label(&health).to_owned(),
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: scan_started_ms,
    };
    db.upsert_account(account_record).await?;

    let run_id = Uuid::now_v7().to_string();
    db.begin_index_run(
        run_id.clone(),
        account_id.clone(),
        options.mode.as_str().to_owned(),
        scan_started_ms,
    )
    .await?;

    let mut queue: VecDeque<String> = VecDeque::new();
    queue.push_back(start_path.as_str().to_owned());
    let mut progress = ScanCounters::default();

    let run_result = walk_and_upsert(
        db,
        provider,
        &account_id,
        &run_id,
        options,
        scan_started_ms,
        &mut queue,
        &mut progress,
        cancel,
    )
    .await;

    finalize_run(
        db,
        desc.id.as_str(),
        account_id,
        run_id,
        start_path.as_str().is_empty(),
        options,
        scan_started_ms,
        started_instant,
        &queue,
        progress,
        run_result,
    )
    .await
}

#[derive(Default)]
struct ScanCounters {
    entries_seen: u64,
    entries_written: u64,
    bytes_scanned: u64,
}

#[allow(clippy::too_many_arguments)]
async fn walk_and_upsert(
    db: &MetadataDb,
    provider: &dyn StorageProvider,
    account_id: &str,
    run_id: &str,
    options: &IndexOptions,
    scan_started_ms: i64,
    queue: &mut VecDeque<String>,
    counters: &mut ScanCounters,
    cancel: &CancellationToken,
) -> MetadataResult<()> {
    let batch_cap = options.batch_size.clamp(64, 5_000);
    let mut batch: Vec<EntryRecord> = Vec::with_capacity(batch_cap);

    while let Some(current_rel) = queue.pop_front() {
        if cancel.is_cancelled() {
            return Err(MetadataError::Cancelled);
        }
        let dir_path = if current_rel.is_empty() {
            ProviderPath::root()
        } else {
            ProviderPath::parse(&current_rel)?
        };
        let listed = provider.list(&dir_path).await?;
        let parent_key = normalize_parent_key(dir_path.as_str());

        for meta in listed {
            if cancel.is_cancelled() {
                return Err(MetadataError::Cancelled);
            }
            counters.entries_seen = counters.entries_seen.saturating_add(1);
            if meta.kind == EntryKind::File {
                counters.bytes_scanned = counters
                    .bytes_scanned
                    .saturating_add(meta.size_bytes.unwrap_or(0));
            }
            if meta.kind == EntryKind::Directory {
                queue.push_back(meta.path.as_str().to_owned());
            }

            let (checksum_kind, checksum_value) =
                resolve_entry_checksum(provider, &meta, options.mode, cancel).await?;
            batch.push(metadata_to_record(
                account_id,
                &parent_key,
                &meta,
                checksum_kind,
                checksum_value,
                scan_started_ms,
            ));

            if batch.len() >= batch_cap {
                let flushed = db.upsert_entries_batch(std::mem::take(&mut batch)).await?;
                counters.entries_written = counters.entries_written.saturating_add(flushed);
                let cursor_json = serde_json::to_string(&queue).ok();
                db.update_index_run(
                    run_id.to_owned(),
                    "running".to_owned(),
                    counters.entries_seen,
                    counters.entries_written,
                    counters.bytes_scanned,
                    cursor_json,
                    None,
                    None,
                )
                .await?;
            }
        }
    }

    if !batch.is_empty() {
        let flushed = db.upsert_entries_batch(std::mem::take(&mut batch)).await?;
        counters.entries_written = counters.entries_written.saturating_add(flushed);
    }
    Ok(())
}

async fn resolve_entry_checksum(
    provider: &dyn StorageProvider,
    meta: &EntryMetadata,
    mode: IndexMode,
    cancel: &CancellationToken,
) -> MetadataResult<(Option<String>, Option<String>)> {
    let checksum_kind = meta.checksum.as_ref().map(|c| {
        match c.algorithm {
            drivequilt_core::ChecksumAlgorithm::Blake3 => "blake3",
            drivequilt_core::ChecksumAlgorithm::Sha256 => "sha256",
            drivequilt_core::ChecksumAlgorithm::Sha1 => "sha1",
            drivequilt_core::ChecksumAlgorithm::Md5 => "md5",
        }
        .to_owned()
    });
    let checksum_value = meta.checksum.as_ref().map(|c| c.value.clone());
    if mode == IndexMode::Content && meta.kind == EntryKind::File && checksum_value.is_none() {
        match compute_content_identity(provider, &meta.path, meta.size_bytes, cancel).await {
            Ok(Some((kind, hex))) => return Ok((Some(kind), Some(hex))),
            Ok(None) => {}
            Err(MetadataError::Storage(
                drivequilt_core::DriveQuiltError::UnsupportedOperation { .. },
            )) => {
                tracing::debug!(
                    path = %meta.path.as_str(),
                    "skipping content identity for entry whose provider does not support reading it"
                );
            }
            Err(err) => return Err(err),
        }
    }
    Ok((checksum_kind, checksum_value))
}

#[allow(clippy::too_many_arguments)]
async fn finalize_run(
    db: &MetadataDb,
    account_label: &str,
    account_id: String,
    run_id: String,
    is_full_root_scan: bool,
    options: &IndexOptions,
    scan_started_ms: i64,
    started_instant: Instant,
    queue: &VecDeque<String>,
    counters: ScanCounters,
    run_result: MetadataResult<()>,
) -> MetadataResult<IndexRunSummary> {
    let finished_ms = unix_epoch_ms();
    match run_result {
        Ok(()) => {
            let entries_pruned = if options.prune_stale && is_full_root_scan {
                db.prune_stale_entries(account_id.clone(), scan_started_ms)
                    .await?
            } else {
                0
            };
            db.update_account_health(account_id, "online".to_owned(), Some(finished_ms))
                .await?;
            db.update_index_run(
                run_id.clone(),
                "completed".to_owned(),
                counters.entries_seen,
                counters.entries_written,
                counters.bytes_scanned,
                None,
                None,
                Some(finished_ms),
            )
            .await?;

            Ok(IndexRunSummary {
                run_id,
                account_label: account_label.to_owned(),
                mode: options.mode,
                state: "completed".to_owned(),
                entries_seen: counters.entries_seen,
                entries_written: counters.entries_written,
                bytes_scanned: counters.bytes_scanned,
                entries_pruned,
                elapsed_ms: u64::try_from(started_instant.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                error_message: None,
            })
        }
        Err(MetadataError::Cancelled) => {
            let cursor_json = serde_json::to_string(queue).ok();
            if let Err(db_err) = db
                .update_index_run(
                    run_id,
                    "cancelled".to_owned(),
                    counters.entries_seen,
                    counters.entries_written,
                    counters.bytes_scanned,
                    cursor_json,
                    Some("cancelled by caller".to_owned()),
                    Some(finished_ms),
                )
                .await
            {
                tracing::error!(
                    error = %db_err,
                    "failed to persist cancelled state for index run"
                );
                return Err(db_err);
            }
            Err(MetadataError::Cancelled)
        }
        Err(err) => {
            let msg = err.to_string();
            let cursor_json = serde_json::to_string(queue).ok();
            if let Err(db_err) = db
                .update_index_run(
                    run_id,
                    "failed".to_owned(),
                    counters.entries_seen,
                    counters.entries_written,
                    counters.bytes_scanned,
                    cursor_json,
                    Some(msg.clone()),
                    Some(finished_ms),
                )
                .await
            {
                tracing::error!(
                    primary_error = %msg,
                    error = %db_err,
                    "failed to persist failed state for index run"
                );
                return Err(MetadataError::Storage(
                    drivequilt_core::DriveQuiltError::Internal(format!(
                        "index run failed ({msg}) and recording failure status also failed: {db_err}"
                    )),
                ));
            }
            Err(err)
        }
    }
}

async fn resolve_or_create_account_id(db: &MetadataDb, label: &str) -> MetadataResult<String> {
    let existing = db.list_accounts().await?;
    if let Some(found) = existing.into_iter().find(|a| a.label == label) {
        return Ok(found.id);
    }
    Ok(Uuid::now_v7().to_string())
}

pub(crate) fn normalize_parent_key(rel: &str) -> String {
    let trimmed = rel.trim_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        format!("/{trimmed}")
    }
}

pub(crate) fn metadata_to_record(
    account_id: &str,
    parent_key: &str,
    meta: &EntryMetadata,
    checksum_kind: Option<String>,
    checksum_value: Option<String>,
    indexed_at: i64,
) -> EntryRecord {
    let rel = meta.path.as_str().trim_matches('/');
    let logical_path = format!("/{rel}");
    let extension = if meta.kind == EntryKind::File {
        EntryRecord::extract_extension(&meta.name)
    } else {
        None
    };
    let modified_at = meta
        .modified_at
        .map(|ts| i64::try_from(ts.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX));
    EntryRecord {
        id: 0,
        account_id: account_id.to_owned(),
        native_id: meta.file_id.as_ref().map(ToString::to_string),
        parent_key: parent_key.to_owned(),
        name: meta.name.clone(),
        name_folded: meta.name.to_lowercase(),
        logical_path,
        entry_kind: EntryRecord::kind_label(meta.kind).to_owned(),
        size_bytes: meta.size_bytes,
        mime_type: None,
        extension,
        modified_at,
        checksum_kind,
        checksum_value,
        is_trashed: false,
        is_shared: false,
        indexed_at,
    }
}
