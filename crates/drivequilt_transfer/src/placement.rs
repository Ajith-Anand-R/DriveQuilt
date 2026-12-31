//! Non-destructive copy placement preview and atomic, content-bound queueing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use drivequilt_core::{
    DEFAULT_BUFFER_SIZE, DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, VirtualPath,
};
use drivequilt_metadata::{
    ContentCopy, IndexedFile, MetadataDb, TransferJobRecord, TransferJobState, TransferOpKind,
};
use drivequilt_storage::{StorageRegistry, hash_local_file, hash_provider_file};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Preflight state of a requested destination. None of these mutate storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyDestinationState {
    /// Writable absent path with an existing parent folder.
    Ready,
    /// Destination is the selected source path.
    SameLocation,
    /// An existing destination is preserved; choose another name or location.
    Conflict,
    /// Required capabilities are absent.
    Unsupported,
    /// Destination/provider/parent could not be safely inspected.
    Unavailable,
    /// Known capacity cannot cover all requested copies plus known queued bytes.
    InsufficientSpace,
}

/// Explainable capacity/conflict preflight for one requested copy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyDestinationPreview {
    /// Exact requested output path, never silently renamed.
    pub destination: VirtualPath,
    /// Action eligibility at preview time.
    pub state: CopyDestinationState,
    /// Provider-reported free bytes, if known.
    pub available_bytes: Option<u64>,
    /// Known remaining queued bytes targeting this account.
    pub pending_bytes: u64,
    /// Pending jobs with unknown sizes, if any.
    pub unknown_pending_jobs: u64,
    /// Whether provider quota is shared with other services.
    pub quota_shared: bool,
    /// Human-readable diagnostics and uncertainty, not silently assumed capacity.
    pub notes: Vec<String>,
}

/// Reviewable plan for creating additional copies only; never deletes or moves.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyPlacementPreview {
    /// Indexed source row selected by the user.
    pub source_entry_id: i64,
    /// Physical source path.
    pub source: VirtualPath,
    /// Previously verified logical identity, used to detect stale previews.
    pub content_id: i64,
    /// Full source digest required before each destination writer commits.
    pub expected_blake3: String,
    /// Exact bytes in the verified content.
    pub size_bytes: u64,
    /// Whether a live source stat agrees with the indexed verification evidence.
    pub source_current: bool,
    /// Source preflight failures or uncertainty.
    pub source_notes: Vec<String>,
    /// All requested destinations, including blocked ones.
    pub destinations: Vec<CopyDestinationPreview>,
    /// Logical bytes to copy if every requested operation succeeds.
    pub transfer_bytes: u64,
    /// Bytes reclaimed by this non-destructive plan (always zero).
    pub reclaimable_bytes: u64,
}

impl CopyPlacementPreview {
    /// True only when the complete requested plan passed preflight.
    #[must_use]
    pub fn can_queue(&self) -> bool {
        self.source_current
            && !self.destinations.is_empty()
            && self
                .destinations
                .iter()
                .all(|target| target.state == CopyDestinationState::Ready)
    }
}

/// Builds a bounded, metadata-only preflight. Reads no file content and queues nothing.
/// Unknown quota is disclosed; all provider and database failures are surfaced.
pub async fn preview_copy_placement(
    db: &MetadataDb,
    registry: &StorageRegistry,
    source_entry_id: i64,
    destinations: Vec<VirtualPath>,
) -> DriveQuiltResult<CopyPlacementPreview> {
    if destinations.is_empty()
        || destinations.len() > 32
        || destinations.iter().collect::<BTreeSet<_>>().len() != destinations.len()
    {
        return Err(invalid("Choose 1 to 32 distinct destination file paths."));
    }
    let file = db.lookup_file_copies(source_entry_id, 1).await?.selected;
    let content_id = file
        .content_id
        .ok_or_else(|| invalid("Verify the selected file before planning additional copies."))?;
    let digest = file
        .blake3_hex
        .clone()
        .ok_or_else(|| invalid("The selected file has no verified full content digest."))?;
    let size_bytes = file
        .entry
        .size_bytes
        .ok_or_else(|| invalid("The selected file size is unknown; refresh its index."))?;
    let source = VirtualPath::parse(format!(
        "/{}{}",
        file.account_label, file.entry.logical_path
    ))?;
    let (source_current, source_notes) = inspect_source(registry, &source, &file).await;
    let mut targets = Vec::with_capacity(destinations.len());
    let mut requested_by_account = BTreeMap::<String, u64>::new();
    for destination in destinations {
        let (account, path) = destination
            .resolve()?
            .ok_or_else(|| invalid("A destination must include a storage account and filename."))?;
        if path.is_root() {
            return Err(invalid("A destination must include a filename."));
        }
        let requested = requested_by_account.entry(account.to_string()).or_default();
        *requested = requested
            .checked_add(size_bytes)
            .ok_or_else(|| invalid("The requested copy sizes exceed the supported range."))?;
        let target = inspect_destination(db, registry, &source, destination).await?;
        targets.push(target);
    }
    for target in &mut targets {
        let (account, _) = target
            .destination
            .resolve()?
            .ok_or_else(|| invalid("Destination account is missing."))?;
        let requested = requested_by_account
            .get(account.as_str())
            .copied()
            .unwrap_or(0);
        if target.state == CopyDestinationState::Ready
            && target
                .available_bytes
                .is_some_and(|available| available.saturating_sub(target.pending_bytes) < requested)
        {
            target.state = CopyDestinationState::InsufficientSpace;
            target.notes.push(
                "Reported free space cannot cover this plan and known pending transfers."
                    .to_owned(),
            );
        }
    }
    let transfer_bytes = size_bytes
        .checked_mul(u64::try_from(targets.len()).map_err(|_| invalid("Too many destinations."))?)
        .ok_or_else(|| invalid("The total transfer size exceeds the supported range."))?;
    Ok(CopyPlacementPreview {
        source_entry_id,
        source,
        content_id,
        expected_blake3: digest,
        size_bytes,
        source_current,
        source_notes,
        destinations: targets,
        transfer_bytes,
        reclaimable_bytes: 0,
    })
}

async fn inspect_source(
    registry: &StorageRegistry,
    source: &VirtualPath,
    file: &IndexedFile,
) -> (bool, Vec<String>) {
    let result = async {
        let (provider, relative) = registry.resolve(source)?;
        let meta = provider.stat(&relative).await?;
        if !source_matches(file, &meta) { return Err(invalid("Source metadata changed since verification; refresh the index and verify it again.")); }
        Ok(())
    }.await;
    match result {
        Ok(()) => (true, Vec::new()),
        Err(error) => (false, vec![error.to_string()]),
    }
}

fn source_matches(file: &IndexedFile, meta: &EntryMetadata) -> bool {
    let modified_ms = meta
        .modified_at
        .and_then(|time| i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok());
    meta.kind == EntryKind::File
        && meta.size_bytes == file.entry.size_bytes
        && modified_ms == file.entry.modified_at
        && meta.file_id.as_ref().map(drivequilt_core::FileId::as_str)
            == file.entry.native_id.as_deref()
        && file
            .provider_version
            .as_ref()
            .is_none_or(|version| meta.etag.as_ref() == Some(version))
}

async fn inspect_destination(
    db: &MetadataDb,
    registry: &StorageRegistry,
    source: &VirtualPath,
    destination: VirtualPath,
) -> DriveQuiltResult<CopyDestinationPreview> {
    let mut target = CopyDestinationPreview {
        destination,
        state: CopyDestinationState::Ready,
        available_bytes: None,
        pending_bytes: 0,
        unknown_pending_jobs: 0,
        quota_shared: false,
        notes: Vec::new(),
    };
    if &target.destination == source {
        target.state = CopyDestinationState::SameLocation;
        target
            .notes
            .push("The selected source location is already retained.".to_owned());
        return Ok(target);
    }
    let (account, _) = target
        .destination
        .resolve()?
        .ok_or_else(|| invalid("A destination account is required."))?;
    let allocation = db.pending_transfer_allocation(account.to_string()).await?;
    target.pending_bytes = allocation.known_bytes;
    target.unknown_pending_jobs = allocation.unknown_size_jobs;
    if allocation.unknown_size_jobs > 0 {
        target.notes.push(
            "Some pending transfers have unknown sizes; capacity is not guaranteed.".to_owned(),
        );
    }
    let (provider, path) = match registry.resolve(&target.destination) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            target.state = CopyDestinationState::Unavailable;
            target.notes.push(error.to_string());
            return Ok(target);
        }
    };
    let capabilities = provider.capabilities();
    if !capabilities.write || !capabilities.stat || !capabilities.create_no_replace {
        target.state = CopyDestinationState::Unsupported;
        target.notes.push(
            "This storage cannot yet guarantee a new copy without replacing an existing file. Choose another storage location."
                .to_owned(),
        );
        return Ok(target);
    }
    let inspect = async {
        if provider.exists(&path).await? {
            return Ok(CopyDestinationState::Conflict);
        }
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Destination has no parent folder."))?;
        if provider.stat(&parent).await?.kind != EntryKind::Directory {
            return Err(invalid("Destination parent must be an existing folder."));
        }
        Ok(CopyDestinationState::Ready)
    }
    .await;
    match inspect {
        Ok(state) => target.state = state,
        Err(error) => {
            target.state = CopyDestinationState::Unavailable;
            target.notes.push(error.to_string());
        }
    }
    if target.state == CopyDestinationState::Conflict {
        target.notes.push(
            "Existing destination is preserved. Choose another path; this plan never overwrites."
                .to_owned(),
        );
    }
    if capabilities.quota_reporting {
        match provider.quota().await {
            Ok(quota) => {
                target.available_bytes = quota.available_bytes;
                target.quota_shared = quota.is_shared;
            }
            Err(error) => target
                .notes
                .push(format!("Could not refresh destination capacity: {error}")),
        }
    }
    if target.available_bytes.is_none() {
        target
            .notes
            .push("Available capacity is unknown; no capacity guarantee is made.".to_owned());
    }
    Ok(target)
}

/// Revalidates a reviewed preview and atomically queues its complete copy batch.
/// Does not run the queue, mutate source files, silently skip, or overwrite targets.
pub async fn enqueue_copy_placement(
    db: &MetadataDb,
    registry: &StorageRegistry,
    preview: &CopyPlacementPreview,
) -> DriveQuiltResult<Vec<TransferJobRecord>> {
    if !preview.can_queue() {
        return Err(invalid(
            "The complete copy plan must pass preflight before it can be queued.",
        ));
    }
    let fresh = preview_copy_placement(
        db,
        registry,
        preview.source_entry_id,
        preview
            .destinations
            .iter()
            .map(|target| target.destination.clone())
            .collect(),
    )
    .await?;
    if !fresh.can_queue()
        || fresh.source != preview.source
        || fresh.content_id != preview.content_id
        || fresh.expected_blake3 != preview.expected_blake3
        || fresh.size_bytes != preview.size_bytes
    {
        return Err(invalid(
            "Copy preflight changed. Review a new preview before queueing.",
        ));
    }
    let now = super::scheduler::now_epoch_ms();
    let source_account = fresh
        .source
        .resolve()?
        .ok_or_else(|| invalid("Source account is missing."))?
        .0;
    let mut jobs = Vec::with_capacity(fresh.destinations.len());
    for target in fresh.destinations {
        let account = target
            .destination
            .resolve()?
            .ok_or_else(|| invalid("Destination account is missing."))?
            .0;
        jobs.push(TransferJobRecord {
            id: Uuid::now_v7().to_string(),
            op_kind: TransferOpKind::Copy,
            state: TransferJobState::Queued,
            src_account_id: Some(source_account.to_string()),
            src_locator: fresh.source.to_string(),
            dst_account_id: Some(account.to_string()),
            dst_locator: target.destination.to_string(),
            total_bytes: Some(fresh.size_bytes),
            transferred_bytes: 0,
            resume_token: None,
            expected_hash: None,
            error_message: None,
            retry_count: 0,
            next_retry_at: None,
            routing_reason: Some(format!(
                "overwrite=fail;source-blake3={}",
                fresh.expected_blake3
            )),
            created_at: now,
            updated_at: now,
        });
    }
    db.enqueue_transfer_batch(jobs.clone()).await?;
    Ok(jobs)
}

fn invalid(reason: &str) -> DriveQuiltError {
    DriveQuiltError::InvalidConfig {
        reason: reason.to_owned(),
    }
}

/// Outcome of a safely verified redundant copy removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemovedCopyReport {
    /// Physical location removed.
    pub removed: VirtualPath,
    /// Distinct online location live-verified to retain identical bytes.
    pub retained_verified: VirtualPath,
    /// Logical byte size reclaimed (excluding provider trash/shared accounting).
    pub bytes_reclaimed: u64,
    /// Non-fatal index cleanup warning, if the file was deleted but index cleanup failed.
    pub index_warning: Option<String>,
}

/// Safely removes one redundant verified copy after live-confirming both the
/// target copy and at least one distinct retained verified copy.
///
/// Refuses to remove protected backups, unverified entries, the final verified
/// copy, or any copy when no other verified location can be live-verified right now.
pub async fn remove_redundant_copy(
    db: &MetadataDb,
    registry: &StorageRegistry,
    entry_id: i64,
    cancel: &CancellationToken,
) -> DriveQuiltResult<RemovedCopyReport> {
    let report = db.lookup_file_copies(entry_id, 50).await?;
    let target = &report.selected;
    if target.is_protected {
        return Err(invalid(
            "This copy is protected as a backup. Unprotect it before removing.",
        ));
    }
    if target.content_id.is_none() {
        return Err(invalid(
            "Verify this file before removing it as a duplicate.",
        ));
    }
    let Some(expected_hex) = target.blake3_hex.as_deref() else {
        return Err(invalid(
            "The selected file has no verified full BLAKE3 content digest.",
        ));
    };
    let expected_size = target
        .entry
        .size_bytes
        .ok_or_else(|| invalid("The selected file size is unknown; refresh its index."))?;
    if report.known_copies.is_empty() {
        return Err(invalid(
            "Cannot remove the final verified copy of this file.",
        ));
    }

    let target_vp = VirtualPath::parse(format!(
        "/{}{}",
        target.account_label, target.entry.logical_path
    ))?;
    let (target_provider, target_rel) = registry.resolve(&target_vp)?;
    let (target_current, target_notes) = inspect_source(registry, &target_vp, target).await;
    if !target_current {
        return Err(invalid(&format!(
            "Target copy changed or is unavailable; refusing deletion ({})",
            target_notes.join("; ")
        )));
    }
    let target_before = target_provider.stat(&target_rel).await?;
    let target_digest = hash_provider_file(
        target_provider.as_ref(),
        &target_rel,
        DEFAULT_BUFFER_SIZE,
        cancel,
    )
    .await?;
    if target_digest != expected_hex {
        return Err(DriveQuiltError::IntegrityMismatch {
            path: target_vp.to_string(),
            expected: expected_hex.to_owned(),
            actual: target_digest,
        });
    }

    // Live-verify at least one distinct retained copy before removing anything.
    let Some(retained_verified) = find_live_verified_copy(
        registry,
        target,
        &report.known_copies,
        expected_size,
        expected_hex,
        cancel,
    )
    .await
    else {
        return Err(invalid(
            "No other verified copy could be confirmed online right now; keeping this copy safely.",
        ));
    };

    // Final target metadata check immediately prior to deletion.
    let target_after = target_provider.stat(&target_rel).await?;
    if target_after.kind != EntryKind::File
        || target_after.size_bytes != target_before.size_bytes
        || target_after.modified_at != target_before.modified_at
        || target_after.etag != target_before.etag
        || target_after.file_id != target_before.file_id
    {
        return Err(invalid(
            "Target copy metadata changed during safety verification; refusing deletion.",
        ));
    }

    target_provider.delete_file(&target_rel).await?;
    let index_warning = match db
        .remove_indexed_file(
            target.account_label.clone(),
            target.entry.logical_path.clone(),
            target.entry.native_id.clone(),
        )
        .await
    {
        Ok(_) => None,
        Err(err) => Some(format!(
            "Copy deleted from storage, but removing it from the local index failed: {err}"
        )),
    };

    Ok(RemovedCopyReport {
        removed: target_vp,
        retained_verified,
        bytes_reclaimed: expected_size,
        index_warning,
    })
}

async fn find_live_verified_copy(
    registry: &StorageRegistry,
    target: &IndexedFile,
    known_copies: &[ContentCopy],
    expected_size: u64,
    expected_hex: &str,
    cancel: &CancellationToken,
) -> Option<VirtualPath> {
    for candidate in known_copies {
        if candidate.account_label == target.account_label
            && candidate.logical_path == target.entry.logical_path
        {
            continue;
        }
        let Ok(cand_vp) = VirtualPath::parse(format!(
            "/{}{}",
            candidate.account_label, candidate.logical_path
        )) else {
            continue;
        };
        let Ok((cand_provider, cand_rel)) = registry.resolve(&cand_vp) else {
            continue;
        };
        let Ok(cand_meta) = cand_provider.stat(&cand_rel).await else {
            continue;
        };
        if cand_meta.kind != EntryKind::File || cand_meta.size_bytes != Some(expected_size) {
            continue;
        }
        let Ok(cand_digest) = hash_provider_file(
            cand_provider.as_ref(),
            &cand_rel,
            DEFAULT_BUFFER_SIZE,
            cancel,
        )
        .await
        else {
            continue;
        };
        if cand_digest == expected_hex {
            return Some(cand_vp);
        }
    }
    None
}

/// Result of checking a local file against verified indexed copies before uploading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadDuplicateCheck {
    /// Local OS source path inspected.
    pub local_path: String,
    /// Exact local file size in bytes.
    pub size_bytes: u64,
    /// Full lowercase BLAKE3 digest of the local file.
    pub blake3_hex: String,
    /// Verified indexed copies already present at the selected destination account.
    pub at_destination: Vec<ContentCopy>,
    /// Verified indexed copies present on other indexed storage accounts.
    pub elsewhere: Vec<ContentCopy>,
}

impl UploadDuplicateCheck {
    /// True if any verified identical copy already exists anywhere in the index.
    #[must_use]
    pub fn has_matches(&self) -> bool {
        !self.at_destination.is_empty() || !self.elsewhere.is_empty()
    }
}

/// Hashes a local file with bounded streaming reads and checks the local index
/// for verified identical copies before uploading to `destination_account`.
pub async fn check_local_upload_duplicates(
    db: &MetadataDb,
    local_path: &Path,
    destination_account: &str,
) -> DriveQuiltResult<UploadDuplicateCheck> {
    let meta = tokio::fs::metadata(local_path)
        .await
        .map_err(|err| DriveQuiltError::io("stat local file for duplicate check", &err))?;
    if !meta.is_file() {
        return Err(invalid(
            "Duplicate upload check requires a regular local file.",
        ));
    }
    let size_bytes = meta.len();
    let blake3_hex = hash_local_file(local_path, DEFAULT_BUFFER_SIZE).await?;
    let matches = db
        .find_verified_by_blake3(blake3_hex.clone(), size_bytes, 50)
        .await?;
    let mut at_destination = Vec::new();
    let mut elsewhere = Vec::new();
    for copy in matches {
        if copy.account_label == destination_account {
            at_destination.push(copy);
        } else {
            elsewhere.push(copy);
        }
    }
    Ok(UploadDuplicateCheck {
        local_path: local_path.to_string_lossy().into_owned(),
        size_bytes,
        blake3_hex,
        at_destination,
        elsewhere,
    })
}
