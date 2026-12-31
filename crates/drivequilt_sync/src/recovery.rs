//! Immutable point-in-time snapshot cataloging, integrity verification, safe
//! retention pruning, and verified full/selective recovery engine.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use drivequilt_core::{
    DEFAULT_BUFFER_SIZE, DriveQuiltError, EntryKind, OverwritePolicy, ProviderPath,
    TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    StorageProvider, TransferEndpoint, copy_between_providers, hash_provider_file,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::backup::{
    BackupRecoveryStore, BackupSnapshotEntry, BackupSnapshotRecord, RestoreConflictMode,
    RestoreRunRecord,
};
use crate::error::{SyncError, SyncResult};
use crate::ignore::{IgnoreMatcher, normalize_rel_path};
use crate::models::{SyncPairConfig, unix_epoch_ms};

/// Version archive subdirectory placed inside a pair's `archive_prefix`.
pub const SNAPSHOT_VERSIONS_SUBDIR: &str = "versions";

/// Detailed integrity check result produced by [`verify_snapshot`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotVerifyReport {
    /// Verified snapshot identifier.
    pub snapshot_id: String,
    /// Number of files checked successfully.
    pub verified_files: u64,
    /// Whether `deep_hash` (`BLAKE3` streaming read) was performed.
    pub deep_hash: bool,
    /// Files missing on remote storage.
    pub missing: Vec<String>,
    /// Files whose remote size no longer matches the manifest.
    pub size_mismatch: Vec<String>,
    /// Files whose recomputed `BLAKE3` digest no longer matches the manifest.
    pub checksum_mismatch: Vec<String>,
    /// Per-file read/stat errors.
    pub errors: Vec<String>,
}

impl SnapshotVerifyReport {
    /// Returns `true` when zero missing, mismatch, or error issues occurred.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.missing.is_empty()
            && self.size_mismatch.is_empty()
            && self.checksum_mismatch.is_empty()
            && self.errors.is_empty()
    }
}

/// Summary returned by [`prune_snapshots`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotPruneReport {
    /// Number of snapshots kept.
    pub kept_snapshots: usize,
    /// IDs of pruned snapshots.
    pub pruned_snapshot_ids: Vec<String>,
    /// Number of unreferenced archived version files removed.
    pub removed_archive_files: u64,
    /// Non-fatal warnings encountered during archive cleanup.
    pub warnings: Vec<String>,
}

/// Options controlling [`restore_snapshot`].
#[derive(Debug, Clone)]
pub struct RestoreOptions {
    /// Optional relative path prefix or exact file to restore (None = entire snapshot).
    pub path_filter: Option<String>,
    /// Conflict handling policy for existing destination files.
    pub conflict_mode: RestoreConflictMode,
    /// When `true`, returns planned actions without touching the destination filesystem.
    pub dry_run: bool,
    /// Recompute and compare `BLAKE3` digests when present in the snapshot manifest.
    pub verify_blake3: bool,
    /// Optional deterministic timestamp suffix used for `RestoreConflictMode::Rename`.
    pub timestamp_label: Option<String>,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        Self {
            path_filter: None,
            conflict_mode: RestoreConflictMode::Rename,
            dry_run: false,
            verify_blake3: true,
            timestamp_label: None,
        }
    }
}

/// Result returned by [`restore_snapshot`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreReport {
    /// Durable restore run record.
    pub run: RestoreRunRecord,
    /// Destination paths that were (or in dry-run, would be) written.
    pub planned_or_restored: Vec<String>,
    /// Relative paths skipped because of conflict policy.
    pub skipped: Vec<String>,
    /// Non-fatal per-file errors.
    pub errors: Vec<String>,
}

/// Computes the immutable content-addressed version object path inside
/// `<archive_prefix>/versions/<2-char-prefix>/<blake3_hex>`.
#[must_use]
pub fn version_blob_rel_path(archive_prefix: &str, blake3_hex: &str) -> String {
    let arch = normalize_rel_path(archive_prefix);
    let clean_hex = blake3_hex.trim().to_ascii_lowercase();
    let shard = if clean_hex.len() >= 2 {
        &clean_hex[..2]
    } else {
        "00"
    };
    if arch.is_empty() {
        format!("{SNAPSHOT_VERSIONS_SUBDIR}/{shard}/{clean_hex}")
    } else {
        format!("{arch}/{SNAPSHOT_VERSIONS_SUBDIR}/{shard}/{clean_hex}")
    }
}

/// Ensures an immutable `BLAKE3`-verified copy of `remote_root/src_rel` exists in
/// `<archive_prefix>/versions/<shard>/<blake3_hex>`, returning `(blake3_hex, blob_rel_path)`.
///
/// If the exact content-addressed object already exists (and matches size), zero extra
/// bytes are written (automatic cross-snapshot deduplication).
pub async fn archive_version_blob(
    remote: &dyn StorageProvider,
    remote_root: &str,
    src_rel: &str,
    archive_prefix: &str,
    known_blake3: Option<&str>,
    known_size: Option<u64>,
    cancel: &CancellationToken,
) -> SyncResult<(String, String)> {
    let src_path = join_provider_path(remote_root, src_rel)?;
    let digest = match known_blake3 {
        Some(h) if !h.trim().is_empty() => h.trim().to_ascii_lowercase(),
        _ => hash_provider_file(remote, &src_path, DEFAULT_BUFFER_SIZE, cancel).await?,
    };
    let blob_rel = version_blob_rel_path(archive_prefix, &digest);
    let blob_path = join_provider_path(remote_root, &blob_rel)?;

    if let Ok(existing_meta) = remote.stat(&blob_path).await {
        let size_matches = match (known_size, existing_meta.size_bytes) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        if size_matches {
            return Ok((digest, blob_rel));
        }
        return Err(SyncError::Storage(DriveQuiltError::IntegrityMismatch {
            path: blob_rel,
            expected: format!("{digest} (size {known_size:?})"),
            actual: format!(
                "existing blob size mismatch ({:?})",
                existing_meta.size_bytes
            ),
        }));
    }

    if let Some(parent) = blob_path.parent()
        && !parent.is_root()
    {
        remote.create_dir(&parent).await?;
    }

    let pid = remote.descriptor().id;
    let src_vp = VirtualPath::from_parts(&pid, &src_path);
    let dst_vp = VirtualPath::from_parts(&pid, &blob_path);
    let xfer_opts = TransferOptions {
        buffer_size: DEFAULT_BUFFER_SIZE,
        overwrite: OverwritePolicy::Fail,
        verify_blake3: true,
    };

    match copy_between_providers(
        TransferEndpoint {
            provider: remote,
            path: &src_path,
            label: &src_vp,
        },
        TransferEndpoint {
            provider: remote,
            path: &blob_path,
            label: &dst_vp,
        },
        &xfer_opts,
        cancel,
        None,
    )
    .await
    {
        Ok(summary) => {
            if let Some(cs) = summary.checksum
                && !cs.value.eq_ignore_ascii_case(&digest)
            {
                let _ = remote.delete_file(&blob_path).await;
                return Err(SyncError::Storage(DriveQuiltError::IntegrityMismatch {
                    path: blob_rel,
                    expected: digest,
                    actual: cs.value,
                }));
            }
            Ok((digest, blob_rel))
        }
        // Benign race: another worker already wrote the immutable object with identical hash.
        Err(DriveQuiltError::AlreadyExists { .. }) => Ok((digest, blob_rel)),
        Err(err) => Err(SyncError::Storage(err)),
    }
}

/// Scans `remote` under `pair.remote_root`, stores an immutable content-addressed
/// version blob for every file under `<archive_prefix>/versions/<shard>/<blake3>`,
/// and persists the point-in-time [`BackupSnapshotRecord`] + manifest entries.
///
/// Guarantees:
/// - Previous file versions remain **independently recoverable** after subsequent
///   modifications and backups.
/// - Unchanged files across snapshots deduplicate to a single immutable blob.
pub async fn create_snapshot(
    store: &BackupRecoveryStore,
    pair: &SyncPairConfig,
    remote: &dyn StorageProvider,
    run_id: Option<String>,
    label: Option<String>,
    _compute_blake3: bool,
    cancel: &CancellationToken,
) -> SyncResult<BackupSnapshotRecord> {
    let snapshot_id = Uuid::now_v7().to_string();
    let created_at = unix_epoch_ms();
    let matcher = IgnoreMatcher::with_defaults(&pair.ignore_patterns)?;
    let archive_norm = normalize_rel_path(&pair.archive_prefix);

    let mut entries = Vec::new();
    let mut stack = vec![String::new()];

    while let Some(rel_dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(SyncError::Cancelled);
        }
        let dir_path = join_provider_path(&pair.remote_root, &rel_dir)?;
        let children = remote.list(&dir_path).await?;
        for child in children {
            if cancel.is_cancelled() {
                return Err(SyncError::Cancelled);
            }
            let raw_rel = if rel_dir.is_empty() {
                child.name.clone()
            } else {
                format!("{rel_dir}/{}", child.name)
            };
            let rel = normalize_rel_path(&raw_rel);
            if rel.is_empty()
                || (!archive_norm.is_empty()
                    && (rel == archive_norm || rel.starts_with(&format!("{archive_norm}/"))))
                || matcher.is_ignored(&rel, child.kind == EntryKind::Directory)
            {
                continue;
            }
            match child.kind {
                EntryKind::Directory => {
                    stack.push(rel.clone());
                    entries.push(BackupSnapshotEntry {
                        snapshot_id: snapshot_id.clone(),
                        rel_path: rel.clone(),
                        entry_kind: EntryKind::Directory,
                        size_bytes: None,
                        modified_at: child.modified_at.map(offset_to_epoch_ms),
                        checksum_kind: None,
                        checksum_value: None,
                        storage_rel_path: rel,
                    });
                }
                EntryKind::File => {
                    let known_blake3 = child
                        .checksum
                        .as_ref()
                        .filter(|cs| cs.algorithm == drivequilt_core::ChecksumAlgorithm::Blake3)
                        .map(|cs| cs.value.as_str());
                    let (digest, blob_rel) = archive_version_blob(
                        remote,
                        &pair.remote_root,
                        &rel,
                        &pair.archive_prefix,
                        known_blake3,
                        child.size_bytes,
                        cancel,
                    )
                    .await?;
                    entries.push(BackupSnapshotEntry {
                        snapshot_id: snapshot_id.clone(),
                        rel_path: rel,
                        entry_kind: EntryKind::File,
                        size_bytes: child.size_bytes,
                        modified_at: child.modified_at.map(offset_to_epoch_ms),
                        checksum_kind: Some("blake3".to_owned()),
                        checksum_value: Some(digest),
                        storage_rel_path: blob_rel,
                    });
                }
                EntryKind::VirtualDocument | EntryKind::Symlink => {}
            }
        }
    }

    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let file_count = entries
        .iter()
        .filter(|e| e.entry_kind == EntryKind::File)
        .count() as u64;
    let total_bytes = entries
        .iter()
        .filter(|e| e.entry_kind == EntryKind::File)
        .filter_map(|e| e.size_bytes)
        .sum();
    let manifest_blake3 = compute_manifest_blake3(&entries);

    let snapshot = BackupSnapshotRecord {
        id: snapshot_id,
        pair_id: pair.id.clone(),
        run_id,
        label,
        file_count,
        total_bytes,
        manifest_blake3,
        verified_at: Some(created_at),
        created_at,
    };

    store.insert_snapshot(&snapshot, &entries).await?;
    Ok(snapshot)
}

/// Computes a deterministic lowercase hex `BLAKE3` digest over sorted manifest entries.
#[must_use]
pub fn compute_manifest_blake3(entries: &[BackupSnapshotEntry]) -> String {
    let mut hasher = blake3::Hasher::new();
    for e in entries {
        hasher.update(e.rel_path.as_bytes());
        hasher.update(b"\0");
        let kind = if e.entry_kind == EntryKind::Directory {
            "d"
        } else {
            "f"
        };
        hasher.update(kind.as_bytes());
        hasher.update(b"\0");
        if let Some(sz) = e.size_bytes {
            hasher.update(sz.to_string().as_bytes());
        }
        hasher.update(b"\0");
        if let Some(ref k) = e.checksum_kind {
            hasher.update(k.as_bytes());
        }
        hasher.update(b":");
        if let Some(ref v) = e.checksum_value {
            hasher.update(v.as_bytes());
        }
        hasher.update(b"\0");
        hasher.update(e.storage_rel_path.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

/// Verifies every file inside `snapshot_id` against `remote` storage.
/// When `deep_hash` is `true`, streams every file and recomputes `BLAKE3`.
pub async fn verify_snapshot(
    store: &BackupRecoveryStore,
    pair: &SyncPairConfig,
    remote: &dyn StorageProvider,
    snapshot_id: &str,
    deep_hash: bool,
    cancel: &CancellationToken,
) -> SyncResult<SnapshotVerifyReport> {
    let _ = store
        .get_snapshot(snapshot_id)
        .await?
        .ok_or_else(|| SyncError::NotFound(format!("snapshot '{snapshot_id}'")))?;
    let entries = store.load_snapshot_entries(snapshot_id).await?;

    let mut report = SnapshotVerifyReport {
        snapshot_id: snapshot_id.to_owned(),
        deep_hash,
        ..SnapshotVerifyReport::default()
    };

    for entry in entries {
        if cancel.is_cancelled() {
            return Err(SyncError::Cancelled);
        }
        if entry.entry_kind != EntryKind::File {
            continue;
        }
        let remote_path = match join_provider_path(&pair.remote_root, &entry.storage_rel_path) {
            Ok(p) => p,
            Err(err) => {
                report.errors.push(format!("{}: {err}", entry.rel_path));
                continue;
            }
        };
        let meta = match remote.stat(&remote_path).await {
            Ok(m) => m,
            Err(DriveQuiltError::NotFound { .. }) => {
                report.missing.push(entry.rel_path);
                continue;
            }
            Err(err) => {
                report.errors.push(format!("{}: {err}", entry.rel_path));
                continue;
            }
        };
        if let (Some(expected_sz), Some(actual_sz)) = (entry.size_bytes, meta.size_bytes)
            && expected_sz != actual_sz
        {
            report.size_mismatch.push(entry.rel_path);
            continue;
        }
        if deep_hash
            && entry
                .checksum_kind
                .as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("blake3"))
            && let Some(ref expected_hash) = entry.checksum_value
        {
            match hash_provider_file(remote, &remote_path, DEFAULT_BUFFER_SIZE, cancel).await {
                Ok(actual_hash) => {
                    if !actual_hash.eq_ignore_ascii_case(expected_hash) {
                        report.checksum_mismatch.push(entry.rel_path);
                        continue;
                    }
                }
                Err(DriveQuiltError::TransferCancelled { .. }) => {
                    return Err(SyncError::Cancelled);
                }
                Err(err) => {
                    report.errors.push(format!("{}: {err}", entry.rel_path));
                    continue;
                }
            }
        }
        report.verified_files = report.verified_files.saturating_add(1);
    }

    if report.is_healthy() {
        store
            .mark_snapshot_verified(snapshot_id, unix_epoch_ms())
            .await?;
    }
    Ok(report)
}

/// Applies retention limits to `pair.id`'s snapshots while ALWAYS preserving at
/// least one newest snapshot and deleting only unreferenced archive version files.
pub async fn prune_snapshots(
    store: &BackupRecoveryStore,
    pair: &SyncPairConfig,
    remote: &dyn StorageProvider,
    keep_versions: u32,
    max_age_days: u32,
) -> SyncResult<SnapshotPruneReport> {
    let keep = (keep_versions.max(1)) as usize;
    let snapshots = store.list_snapshots(&pair.id, 1000).await?;
    let now = unix_epoch_ms();
    let max_age_ms = (max_age_days > 0).then(|| i64::from(max_age_days).saturating_mul(86_400_000));

    let mut to_keep = Vec::new();
    let mut to_prune = Vec::new();
    for (idx, snap) in snapshots.into_iter().enumerate() {
        let too_old = max_age_ms.is_some_and(|limit| now.saturating_sub(snap.created_at) > limit);
        if idx < keep && (idx == 0 || !too_old) {
            to_keep.push(snap);
        } else if idx == 0 {
            // Never delete the single newest snapshot.
            to_keep.push(snap);
        } else if idx >= keep || too_old {
            to_prune.push(snap);
        } else {
            to_keep.push(snap);
        }
    }

    let mut referenced_storage_paths = BTreeSet::new();
    for snap in &to_keep {
        for e in store.load_snapshot_entries(&snap.id).await? {
            if e.entry_kind == EntryKind::File {
                referenced_storage_paths.insert(e.storage_rel_path);
            }
        }
    }

    let archive_versions_prefix = format!(
        "{}/{SNAPSHOT_VERSIONS_SUBDIR}/",
        normalize_rel_path(&pair.archive_prefix)
    );
    let mut report = SnapshotPruneReport {
        kept_snapshots: to_keep.len(),
        ..SnapshotPruneReport::default()
    };

    for snap in to_prune {
        let entries = store.load_snapshot_entries(&snap.id).await?;
        for e in entries {
            if e.entry_kind == EntryKind::File
                && e.storage_rel_path.starts_with(&archive_versions_prefix)
                && !referenced_storage_paths.contains(&e.storage_rel_path)
            {
                let p = join_provider_path(&pair.remote_root, &e.storage_rel_path)?;
                match remote.delete_file(&p).await {
                    Ok(()) | Err(DriveQuiltError::NotFound { .. }) => {
                        report.removed_archive_files =
                            report.removed_archive_files.saturating_add(1);
                    }
                    Err(err) => {
                        report.warnings.push(format!(
                            "could not delete unreferenced archive file '{}': {err}",
                            e.storage_rel_path
                        ));
                    }
                }
            }
        }
        let _ = store.delete_snapshot(&snap.id).await?;
        report.pruned_snapshot_ids.push(snap.id);
    }

    Ok(report)
}

/// Restores all or selected files from `snapshot_id` to `target_local_root`,
/// verifying `BLAKE3` digests and persisting a durable `backup_restore_runs` audit log.
pub async fn restore_snapshot(
    store: &BackupRecoveryStore,
    pair: &SyncPairConfig,
    remote: &dyn StorageProvider,
    snapshot_id: &str,
    target_local_root: &Path,
    options: &RestoreOptions,
    cancel: &CancellationToken,
) -> SyncResult<RestoreReport> {
    let snapshot = store
        .get_snapshot(snapshot_id)
        .await?
        .ok_or_else(|| SyncError::NotFound(format!("snapshot '{snapshot_id}'")))?;
    let all_entries = store.load_snapshot_entries(snapshot_id).await?;

    let filter_norm = options
        .path_filter
        .as_deref()
        .map(normalize_rel_path)
        .filter(|s| !s.is_empty());

    let selected: Vec<BackupSnapshotEntry> = all_entries
        .into_iter()
        .filter(|e| match filter_norm.as_deref() {
            None => true,
            Some(prefix) => e.rel_path == prefix || e.rel_path.starts_with(&format!("{prefix}/")),
        })
        .collect();

    let ts_label = options
        .timestamp_label
        .clone()
        .unwrap_or_else(current_compact_timestamp);

    let mut run = RestoreRunRecord {
        id: Uuid::now_v7().to_string(),
        snapshot_id: snapshot.id.clone(),
        pair_id: snapshot.pair_id.clone(),
        target_root: target_local_root.display().to_string(),
        path_filter: filter_norm.clone(),
        conflict_mode: options.conflict_mode,
        state: "running".to_owned(),
        restored_count: 0,
        skipped_count: 0,
        failed_count: 0,
        bytes_restored: 0,
        error_message: None,
        started_at: unix_epoch_ms(),
        finished_at: None,
    };

    if !options.dry_run {
        tokio::fs::create_dir_all(target_local_root)
            .await
            .map_err(|err| {
                SyncError::Storage(DriveQuiltError::io("create restore target", &err))
            })?;
        store.insert_restore_run(&run).await?;
    }

    let mut ctx = RestoreExecCtx {
        remote,
        remote_root: &pair.remote_root,
        target_root: target_local_root,
        options,
        ts_label: &ts_label,
        cancel,
        run: &mut run,
        planned_or_restored: Vec::new(),
        skipped: Vec::new(),
        errors: Vec::new(),
        cancelled: false,
    };
    ctx.process_entries(&selected).await?;
    let RestoreExecCtx {
        planned_or_restored,
        skipped,
        errors,
        cancelled,
        ..
    } = ctx;

    run.state = if cancelled {
        "cancelled".to_owned()
    } else if !errors.is_empty() {
        "failed".to_owned()
    } else {
        "completed".to_owned()
    };
    run.error_message = (!errors.is_empty()).then(|| errors.join("; "));
    run.finished_at = Some(unix_epoch_ms());

    if !options.dry_run {
        store.finish_restore_run(&run).await?;
    }

    let _ = OverwritePolicy::Overwrite;
    Ok(RestoreReport {
        run,
        planned_or_restored,
        skipped,
        errors,
    })
}

struct RestoreExecCtx<'a> {
    remote: &'a dyn StorageProvider,
    remote_root: &'a str,
    target_root: &'a Path,
    options: &'a RestoreOptions,
    ts_label: &'a str,
    cancel: &'a CancellationToken,
    run: &'a mut RestoreRunRecord,
    planned_or_restored: Vec<String>,
    skipped: Vec<String>,
    errors: Vec<String>,
    cancelled: bool,
}

impl RestoreExecCtx<'_> {
    async fn process_entries(&mut self, selected: &[BackupSnapshotEntry]) -> SyncResult<()> {
        for entry in selected {
            if self.cancel.is_cancelled() {
                self.cancelled = true;
                break;
            }
            let dest_rel = validate_safe_rel_path(&entry.rel_path)?;
            let initial_dst = self.target_root.join(&dest_rel);

            if entry.entry_kind == EntryKind::Directory {
                if !self.options.dry_run {
                    tokio::fs::create_dir_all(&initial_dst)
                        .await
                        .map_err(|err| {
                            SyncError::Storage(DriveQuiltError::io("create restore subdir", &err))
                        })?;
                }
                continue;
            }

            let final_dst = if initial_dst.exists() {
                match self.options.conflict_mode {
                    RestoreConflictMode::Skip => {
                        self.skipped.push(entry.rel_path.clone());
                        self.run.skipped_count = self.run.skipped_count.saturating_add(1);
                        continue;
                    }
                    RestoreConflictMode::Overwrite => initial_dst,
                    RestoreConflictMode::Rename => {
                        unique_restored_path(&initial_dst, self.ts_label)
                    }
                }
            } else {
                initial_dst
            };

            if self.options.dry_run {
                self.planned_or_restored
                    .push(final_dst.display().to_string());
                self.run.restored_count = self.run.restored_count.saturating_add(1);
                continue;
            }

            match restore_single_file(
                self.remote,
                self.remote_root,
                entry,
                &final_dst,
                self.options.verify_blake3,
                self.cancel,
            )
            .await
            {
                Ok(bytes) => {
                    self.planned_or_restored
                        .push(final_dst.display().to_string());
                    self.run.restored_count = self.run.restored_count.saturating_add(1);
                    self.run.bytes_restored = self.run.bytes_restored.saturating_add(bytes);
                }
                Err(SyncError::Cancelled) => {
                    self.cancelled = true;
                    break;
                }
                Err(err) => {
                    self.run.failed_count = self.run.failed_count.saturating_add(1);
                    self.errors.push(format!("{}: {err}", entry.rel_path));
                }
            }
        }
        Ok(())
    }
}

async fn restore_single_file(
    remote: &dyn StorageProvider,
    remote_root: &str,
    entry: &BackupSnapshotEntry,
    dst_path: &Path,
    verify_blake3: bool,
    cancel: &CancellationToken,
) -> SyncResult<u64> {
    if let Some(parent) = dst_path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            SyncError::Storage(DriveQuiltError::io("create restore parent dir", &err))
        })?;
    }

    let src_path = join_provider_path(remote_root, &entry.storage_rel_path)?;
    let mut stream = remote.read_stream(&src_path, None).await?;

    let tmp_name = format!(
        ".{}.dq-restore-{}",
        dst_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file"),
        Uuid::now_v7()
    );
    let tmp_path = dst_path.with_file_name(tmp_name);
    let mut out = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|err| SyncError::Storage(DriveQuiltError::io("create restore temp file", &err)))?;

    let mut hasher = blake3::Hasher::new();
    let mut total = 0_u64;

    while let Some(chunk_res) = stream.next().await {
        if cancel.is_cancelled() {
            drop(out);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(SyncError::Cancelled);
        }
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(err) => {
                drop(out);
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(SyncError::Storage(err));
            }
        };
        hasher.update(&chunk);
        total = total.saturating_add(chunk.len() as u64);
        if let Err(err) = out.write_all(&chunk).await {
            drop(out);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(SyncError::Storage(DriveQuiltError::io(
                "write restore chunk",
                &err,
            )));
        }
    }

    if let Err(err) = out.flush().await {
        drop(out);
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(SyncError::Storage(DriveQuiltError::io(
            "flush restore file",
            &err,
        )));
    }
    drop(out);

    if verify_blake3
        && entry
            .checksum_kind
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("blake3"))
        && let Some(ref expected) = entry.checksum_value
    {
        let actual = hasher.finalize().to_hex().to_string();
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(SyncError::Storage(DriveQuiltError::IntegrityMismatch {
                path: entry.rel_path.clone(),
                expected: expected.clone(),
                actual,
            }));
        }
    }

    if dst_path.exists() {
        let _ = tokio::fs::remove_file(dst_path).await;
    }
    tokio::fs::rename(&tmp_path, dst_path)
        .await
        .map_err(|err| SyncError::Storage(DriveQuiltError::io("commit restored file", &err)))?;

    Ok(total)
}

/// Validates a snapshot manifest relative path to strictly prevent path traversal.
pub fn validate_safe_rel_path(rel_path: &str) -> SyncResult<PathBuf> {
    let normalized = normalize_rel_path(rel_path);
    if normalized.is_empty() || normalized.contains('\0') {
        return Err(SyncError::InvalidConfig {
            reason: format!("invalid empty or NUL snapshot path '{rel_path}'"),
        });
    }
    let mut out = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') || seg.contains(':') {
            return Err(SyncError::InvalidConfig {
                reason: format!("unsafe path traversal segment in snapshot path '{rel_path}'"),
            });
        }
        let p = Path::new(seg);
        let mut comps = p.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => out.push(seg),
            _ => {
                return Err(SyncError::InvalidConfig {
                    reason: format!("unsafe component in snapshot path '{rel_path}'"),
                });
            }
        }
    }
    Ok(out)
}

fn unique_restored_path(original: &Path, ts_label: &str) -> PathBuf {
    let stem = original
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = original
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let candidate = original.with_file_name(format!("{stem}.restored-{ts_label}{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for n in 1..=999_u32 {
        let next = original.with_file_name(format!("{stem}.restored-{ts_label}-{n}{ext}"));
        if !next.exists() {
            return next;
        }
    }
    candidate
}

fn join_provider_path(root: &str, rel: &str) -> SyncResult<ProviderPath> {
    let r = root.trim().trim_matches('/');
    let p = rel.trim().trim_matches('/');
    let combined = match (r.is_empty(), p.is_empty()) {
        (true, true) => "",
        (true, false) => p,
        (false, true) => r,
        (false, false) => return Ok(ProviderPath::parse(format!("{r}/{p}"))?),
    };
    Ok(ProviderPath::parse(combined)?)
}

fn offset_to_epoch_ms(dt: time::OffsetDateTime) -> i64 {
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

fn current_compact_timestamp() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}
