//! Domain models for sync pairs, baselines, plans, conflicts, and run summaries.

use std::fmt;

use drivequilt_core::EntryKind;
use serde::{Deserialize, Serialize};

use crate::error::{SyncError, SyncResult};
use crate::guard::{DEFAULT_MAX_DELETE_PCT, DEFAULT_MIN_FILES, DeletionGuardTriggered};

/// Synchronization direction and semantics for a sync pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// One-way backup from local root to remote destination.
    OneWayBackup,
    /// Two-way baseline-tracked sync with explicit conflict preservation.
    Bidirectional,
}

impl SyncMode {
    /// Returns the `SQLite` column representation used in `sync_pairs.mode`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneWayBackup => "one_way_backup",
            Self::Bidirectional => "bidirectional",
        }
    }

    /// Parses a `SQLite` `sync_pairs.mode` value.
    pub fn parse_str(raw: &str) -> SyncResult<Self> {
        match raw {
            "one_way_backup" => Ok(Self::OneWayBackup),
            "bidirectional" => Ok(Self::Bidirectional),
            other => Err(SyncError::InvalidConfig {
                reason: format!("unknown sync mode '{other}'"),
            }),
        }
    }
}

impl fmt::Display for SyncMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Policy controlling how deletions propagate across a sync pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeletePolicy {
    /// Never delete files on the opposite side; preserve them safely.
    Preserve,
    /// Move deleted files into an archive prefix instead of hard-deleting them.
    TrashOrArchive,
    /// Permanently delete files on the opposite side to mirror deletions exactly.
    Mirror,
}

impl DeletePolicy {
    /// Returns a human-readable label for the policy.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preserve => "preserve",
            Self::TrashOrArchive => "trash_or_archive",
            Self::Mirror => "mirror",
        }
    }
}

/// Configuration for a persistent sync or backup pair (`sync_pairs` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairConfig {
    /// Stable slug identifier for this sync pair.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Backup or bidirectional mode.
    pub mode: SyncMode,
    /// Relative root prefix inside the local `StorageProvider`.
    pub local_root: String,
    /// Remote account identifier referencing `accounts.id`.
    pub remote_account_id: String,
    /// Relative root prefix inside the remote `StorageProvider`.
    pub remote_root: String,
    /// Custom `.gitignore`-style ignore patterns layered on top of defaults.
    pub ignore_patterns: Vec<String>,
    /// Policy governing deletions.
    pub delete_policy: DeletePolicy,
    /// Pause execution if deletions exceed this percentage (0–100).
    pub delete_guard_pct: u8,
    /// Minimum baseline file count before the deletion guard activates.
    pub delete_guard_min_files: usize,
    /// Short label identifying this device in conflict filenames.
    pub device_label: String,
    /// Relative archive prefix used when [`DeletePolicy::TrashOrArchive`] is active.
    pub archive_prefix: String,
    /// Whether this pair is enabled for execution.
    pub enabled: bool,
    /// Unix epoch milliseconds of the last completed run, if any.
    pub last_run_at: Option<i64>,
    /// Unix epoch milliseconds when the pair was created.
    pub created_at: i64,
    /// Unix epoch milliseconds when the pair was last updated.
    pub updated_at: i64,
}

impl SyncPairConfig {
    /// Constructs a new [`SyncPairConfig`] with safe consumer defaults.
    ///
    /// One-way backup defaults to [`DeletePolicy::Preserve`]; bidirectional sync
    /// defaults to [`DeletePolicy::TrashOrArchive`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        mode: SyncMode,
        local_root: impl Into<String>,
        remote_account_id: impl Into<String>,
        remote_root: impl Into<String>,
    ) -> Self {
        let now = unix_epoch_ms();
        let delete_policy = match mode {
            SyncMode::OneWayBackup => DeletePolicy::Preserve,
            SyncMode::Bidirectional => DeletePolicy::TrashOrArchive,
        };
        Self {
            id: id.into(),
            name: name.into(),
            mode,
            local_root: local_root.into(),
            remote_account_id: remote_account_id.into(),
            remote_root: remote_root.into(),
            ignore_patterns: Vec::new(),
            delete_policy,
            delete_guard_pct: DEFAULT_MAX_DELETE_PCT,
            delete_guard_min_files: DEFAULT_MIN_FILES,
            device_label: "local".to_owned(),
            archive_prefix: ".drivequilt-archive".to_owned(),
            enabled: true,
            last_run_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Validates configuration invariants before planning or persistence.
    pub fn validate(&self) -> SyncResult<()> {
        if self.id.trim().is_empty() {
            return Err(SyncError::InvalidConfig {
                reason: "sync pair id cannot be empty".to_owned(),
            });
        }
        if self.name.trim().is_empty() {
            return Err(SyncError::InvalidConfig {
                reason: "sync pair name cannot be empty".to_owned(),
            });
        }
        if self.remote_account_id.trim().is_empty() {
            return Err(SyncError::InvalidConfig {
                reason: "remote account id cannot be empty".to_owned(),
            });
        }
        if self.delete_guard_pct > 100 {
            return Err(SyncError::InvalidConfig {
                reason: format!(
                    "delete_guard_pct must be between 0 and 100 (got {})",
                    self.delete_guard_pct
                ),
            });
        }
        if self.device_label.trim().is_empty() {
            return Err(SyncError::InvalidConfig {
                reason: "device_label cannot be empty".to_owned(),
            });
        }
        Ok(())
    }
}

/// Snapshot metadata for a single file or directory discovered during a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotEntry {
    /// Normalized forward-slash relative path inside the sync root.
    pub rel_path: String,
    /// File or directory entry kind.
    pub entry_kind: EntryKind,
    /// Exact byte size for files when known.
    pub size_bytes: Option<u64>,
    /// Modification timestamp in Unix epoch milliseconds, if exposed.
    pub modified_at: Option<i64>,
    /// Optional checksum algorithm name (e.g., `"blake3"`).
    pub checksum_kind: Option<String>,
    /// Optional lowercase hexadecimal digest matching `checksum_kind`.
    pub checksum_value: Option<String>,
    /// Optional immutable provider-native identifier.
    pub native_id: Option<String>,
}

impl SnapshotEntry {
    /// Returns `true` if `self` and `other` represent identical file content.
    #[must_use]
    pub fn has_same_content(&self, other: &Self) -> bool {
        if self.entry_kind != other.entry_kind {
            return false;
        }
        if self.entry_kind == EntryKind::Directory {
            return true;
        }
        if let (Some(ka), Some(va), Some(kb), Some(vb)) = (
            self.checksum_kind.as_deref(),
            self.checksum_value.as_deref(),
            other.checksum_kind.as_deref(),
            other.checksum_value.as_deref(),
        ) && ka.eq_ignore_ascii_case(kb)
        {
            let size_ok = match (self.size_bytes, other.size_bytes) {
                (Some(sa), Some(sb)) => sa == sb,
                _ => true,
            };
            return size_ok && va.eq_ignore_ascii_case(vb);
        }

        match (self.size_bytes, other.size_bytes) {
            (Some(sa), Some(sb)) if sa != sb => false,
            (Some(_), Some(_)) => match (self.modified_at, other.modified_at) {
                (Some(ma), Some(mb)) => ma == mb,
                _ => false,
            },
            _ => false,
        }
    }

    /// Returns `true` if this entry matches a recorded [`BaselineEntry`].
    #[must_use]
    pub fn matches_baseline(&self, base: &BaselineEntry) -> bool {
        if self.entry_kind != base.entry_kind {
            return false;
        }
        if self.entry_kind == EntryKind::Directory {
            return true;
        }
        if let (Some(ka), Some(va), Some(kb), Some(vb)) = (
            self.checksum_kind.as_deref(),
            self.checksum_value.as_deref(),
            base.checksum_kind.as_deref(),
            base.checksum_value.as_deref(),
        ) && ka.eq_ignore_ascii_case(kb)
        {
            let size_ok = match (self.size_bytes, base.size_bytes) {
                (Some(sa), Some(sb)) => sa == sb,
                _ => true,
            };
            return size_ok && va.eq_ignore_ascii_case(vb);
        }

        match (self.size_bytes, base.size_bytes) {
            (Some(sa), Some(sb)) if sa != sb => false,
            (Some(_), Some(_)) => match (self.modified_at, base.modified_at) {
                (Some(ma), Some(mb)) => ma == mb,
                _ => false,
            },
            _ => false,
        }
    }

    /// Returns a strong `(checksum_kind, checksum_value, size_bytes)` identity tuple
    /// when both a checksum and exact file size are present.
    #[must_use]
    pub fn content_key(&self) -> Option<(String, String, u64)> {
        if self.entry_kind != EntryKind::File {
            return None;
        }
        let kind = self.checksum_kind.as_deref()?.to_ascii_lowercase();
        let value = self.checksum_value.as_deref()?.to_ascii_lowercase();
        let size = self.size_bytes?;
        Some((kind, value, size))
    }
}

/// Last-known-good synchronized entry stored in `sync_baselines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineEntry {
    /// Owning sync pair ID.
    pub pair_id: String,
    /// Normalized relative path inside the pair root.
    pub rel_path: String,
    /// File or directory entry kind.
    pub entry_kind: EntryKind,
    /// Exact byte size for files when known.
    pub size_bytes: Option<u64>,
    /// Modification timestamp in Unix epoch milliseconds.
    pub modified_at: Option<i64>,
    /// Checksum algorithm (e.g., `"blake3"`).
    pub checksum_kind: Option<String>,
    /// Lowercase hexadecimal digest string.
    pub checksum_value: Option<String>,
    /// Optional immutable remote file ID.
    pub native_id: Option<String>,
    /// ID of the sync run that verified this baseline entry.
    pub last_sync_run_id: Option<String>,
    /// Unix epoch milliseconds when this baseline row was updated.
    pub updated_at: i64,
}

impl BaselineEntry {
    /// Builds a baseline entry from a verified [`SnapshotEntry`].
    #[must_use]
    pub fn from_snapshot(
        pair_id: impl Into<String>,
        entry: &SnapshotEntry,
        run_id: Option<String>,
        updated_at: i64,
    ) -> Self {
        Self {
            pair_id: pair_id.into(),
            rel_path: entry.rel_path.clone(),
            entry_kind: entry.entry_kind,
            size_bytes: entry.size_bytes,
            modified_at: entry.modified_at,
            checksum_kind: entry.checksum_kind.clone(),
            checksum_value: entry.checksum_value.clone(),
            native_id: entry.native_id.clone(),
            last_sync_run_id: run_id,
            updated_at,
        }
    }

    /// Returns a strong `(checksum_kind, checksum_value, size_bytes)` identity tuple
    /// when both a checksum and exact file size are present.
    #[must_use]
    pub fn content_key(&self) -> Option<(String, String, u64)> {
        if self.entry_kind != EntryKind::File {
            return None;
        }
        let kind = self.checksum_kind.as_deref()?.to_ascii_lowercase();
        let value = self.checksum_value.as_deref()?.to_ascii_lowercase();
        let size = self.size_bytes?;
        Some((kind, value, size))
    }
}

/// Classification of explicit sync conflicts that must never overwrite silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncConflictKind {
    /// Both local and remote modified the file since baseline (or both exist with differing content and no baseline).
    ModifiedModified,
    /// Local modified the file while remote deleted it.
    ModifiedDeleted,
    /// Local deleted the file while remote modified it.
    DeletedModified,
    /// One side has a file where the other side has a directory.
    TypeMismatch,
}

impl SyncConflictKind {
    /// Returns the `SQLite` column representation used in `sync_conflicts.conflict_kind`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModifiedModified => "modify_modify",
            Self::ModifiedDeleted => "local_mod_remote_del",
            Self::DeletedModified => "local_del_remote_mod",
            Self::TypeMismatch => "type_mismatch",
        }
    }

    /// Parses a `SQLite` `sync_conflicts.conflict_kind` string.
    pub fn parse_str(raw: &str) -> SyncResult<Self> {
        match raw {
            "modify_modify" => Ok(Self::ModifiedModified),
            "local_mod_remote_del" => Ok(Self::ModifiedDeleted),
            "local_del_remote_mod" => Ok(Self::DeletedModified),
            "type_mismatch" => Ok(Self::TypeMismatch),
            other => Err(SyncError::ConflictResolution(format!(
                "unknown conflict kind '{other}'"
            ))),
        }
    }
}

impl fmt::Display for SyncConflictKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit user-chosen resolution for a recorded conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    /// Keep both versions (leaving the preserved `.conflict-...` copy in place).
    KeepBoth,
    /// Prefer the local version and overwrite remote.
    KeepLocal,
    /// Prefer the remote version and overwrite local.
    KeepRemote,
}

impl ConflictResolution {
    /// Returns the `SQLite` column representation used in `sync_conflicts.resolution`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeepBoth => "keep_both",
            Self::KeepLocal => "keep_local",
            Self::KeepRemote => "keep_remote",
        }
    }

    /// Parses a `SQLite` `sync_conflicts.resolution` string.
    pub fn parse_str(raw: &str) -> SyncResult<Self> {
        match raw {
            "keep_both" => Ok(Self::KeepBoth),
            "keep_local" => Ok(Self::KeepLocal),
            "keep_remote" => Ok(Self::KeepRemote),
            other => Err(SyncError::ConflictResolution(format!(
                "unknown conflict resolution '{other}'"
            ))),
        }
    }
}

/// Single planned action produced by the pure diff planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SyncAction {
    /// Upload a new or modified local entry to remote.
    Push {
        /// Normalized relative path.
        rel_path: String,
        /// Snapshot of the local entry.
        local: SnapshotEntry,
        /// Human-readable reason for the action.
        reason: String,
    },
    /// Download a new or modified remote entry to local.
    Pull {
        /// Normalized relative path.
        rel_path: String,
        /// Snapshot of the remote entry.
        remote: SnapshotEntry,
        /// Human-readable reason for the action.
        reason: String,
    },
    /// Rename/move an existing remote entry cleanly instead of re-uploading.
    RenameRemote {
        /// Previous normalized relative path.
        from_path: String,
        /// New normalized relative path.
        to_path: String,
        /// Snapshot of the local entry at the destination path.
        entry: SnapshotEntry,
    },
    /// Rename/move an existing local entry cleanly instead of re-downloading.
    RenameLocal {
        /// Previous normalized relative path.
        from_path: String,
        /// New normalized relative path.
        to_path: String,
        /// Snapshot of the remote entry at the destination path.
        entry: SnapshotEntry,
    },
    /// Propagate a local deletion to remote according to `policy`.
    DeleteRemote {
        /// Normalized relative path to delete or archive on remote.
        rel_path: String,
        /// Effective deletion policy.
        policy: DeletePolicy,
    },
    /// Propagate a remote deletion to local according to `policy`.
    DeleteLocal {
        /// Normalized relative path to delete or archive on local.
        rel_path: String,
        /// Effective deletion policy.
        policy: DeletePolicy,
    },
    /// Explicit conflict — never silently overwrite either side.
    Conflict {
        /// Normalized relative path.
        rel_path: String,
        /// Conflict category.
        kind: SyncConflictKind,
        /// Local snapshot when present.
        local: Option<Box<SnapshotEntry>>,
        /// Remote snapshot when present.
        remote: Option<Box<SnapshotEntry>>,
        /// Last-known-good baseline entry when present.
        baseline: Option<Box<BaselineEntry>>,
    },
    /// Entry matches across sides (or intentionally preserved without mutation).
    Unchanged {
        /// Normalized relative path.
        rel_path: String,
    },
}

/// Counts summarizing a [`SyncPlan`] or executed sync run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncSummary {
    /// Number of files or directories pushed local -> remote.
    pub pushed: u64,
    /// Number of files or directories pulled remote -> local.
    pub pulled: u64,
    /// Number of clean renames applied on local.
    pub renamed_local: u64,
    /// Number of clean renames applied on remote.
    pub renamed_remote: u64,
    /// Number of deletions (or archives) applied on local.
    pub deleted_local: u64,
    /// Number of deletions (or archives) applied on remote.
    pub deleted_remote: u64,
    /// Number of explicit conflicts detected/preserved.
    pub conflicts: u64,
    /// Number of unchanged entries.
    pub unchanged: u64,
    /// Total bytes transferred during execution (`0` in dry-run).
    pub bytes_transferred: u64,
    /// Whether this summary reflects a dry-run preview.
    pub dry_run: bool,
    /// Deletion guard report if the run was paused before executing deletes.
    pub guard_triggered: Option<DeletionGuardTriggered>,
}

/// Complete deterministic execution plan produced by the diff planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncPlan {
    /// Sync pair ID.
    pub pair_id: String,
    /// Sync mode used to build this plan.
    pub mode: SyncMode,
    /// Effective deletion policy.
    pub delete_policy: DeletePolicy,
    /// Ordered list of planned actions.
    pub actions: Vec<SyncAction>,
    /// Pre-execution summary counts.
    pub summary: SyncSummary,
    /// Baseline file paths that no longer exist on either side (safe to prune).
    pub stale_baseline_paths: Vec<String>,
}

impl SyncPlan {
    /// Returns the number of planned local file deletions.
    #[must_use]
    pub fn planned_local_deletes(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, SyncAction::DeleteLocal { .. }))
            .count()
    }

    /// Returns the number of planned remote file deletions.
    #[must_use]
    pub fn planned_remote_deletes(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, SyncAction::DeleteRemote { .. }))
            .count()
    }

    /// Returns the number of planned conflicts.
    #[must_use]
    pub fn planned_conflicts(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, SyncAction::Conflict { .. }))
            .count()
    }
}

/// Lifecycle state stored in `sync_runs.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncRunState {
    /// Run is currently executing.
    Running,
    /// Run finished without fatal errors.
    Completed,
    /// Run paused automatically because the deletion safety guard tripped.
    PausedGuard,
    /// Run was cancelled by the caller.
    Cancelled,
    /// Run failed with an unrecoverable error.
    Failed,
}

impl SyncRunState {
    /// Returns the `SQLite` column representation used in `sync_runs.state`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::PausedGuard => "paused_guard",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// Persisted sync run record mirroring `sync_runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRunRecord {
    /// `UUIDv7` run identifier.
    pub id: String,
    /// Owning sync pair ID.
    pub pair_id: String,
    /// Run lifecycle state.
    pub state: SyncRunState,
    /// Whether this run was a dry-run preview.
    pub dry_run: bool,
    /// Number of pushed entries.
    pub pushed_count: u64,
    /// Number of pulled entries.
    pub pulled_count: u64,
    /// Number of deleted local entries.
    pub deleted_local_count: u64,
    /// Number of deleted remote entries.
    pub deleted_remote_count: u64,
    /// Number of conflicts recorded.
    pub conflict_count: u64,
    /// Whether the deletion safety guard tripped.
    pub guard_triggered: bool,
    /// Optional error message if failed or paused.
    pub error_message: Option<String>,
    /// Start timestamp in Unix epoch ms.
    pub started_at: i64,
    /// Finish timestamp in Unix epoch ms.
    pub finished_at: Option<i64>,
}

/// Persisted conflict record mirroring `sync_conflicts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictRecord {
    /// `UUIDv7` conflict identifier.
    pub id: String,
    /// Owning sync pair ID.
    pub pair_id: String,
    /// Optional run ID that detected the conflict.
    pub run_id: Option<String>,
    /// Normalized relative path of the conflicting entry.
    pub rel_path: String,
    /// Conflict classification.
    pub conflict_kind: SyncConflictKind,
    /// Local file size when present.
    pub local_size: Option<u64>,
    /// Remote file size when present.
    pub remote_size: Option<u64>,
    /// Local modification timestamp in Unix epoch ms.
    pub local_modified_at: Option<i64>,
    /// Remote modification timestamp in Unix epoch ms.
    pub remote_modified_at: Option<i64>,
    /// Local checksum hex digest when available.
    pub local_checksum: Option<String>,
    /// Remote checksum hex digest when available.
    pub remote_checksum: Option<String>,
    /// Path of the preserved conflict copy, if created.
    pub preserved_path: Option<String>,
    /// User resolution, `None` while unresolved.
    pub resolution: Option<ConflictResolution>,
    /// Unix epoch ms when resolved.
    pub resolved_at: Option<i64>,
    /// Unix epoch ms when recorded.
    pub created_at: i64,
}

/// Runtime options passed to sync execution.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct SyncExecuteOptions {
    /// When `true`, guarantees zero filesystem/provider mutations.
    pub dry_run: bool,
    /// Explicit override allowing execution even when the deletion guard trips.
    pub allow_large_delete: bool,
    /// Streaming copy buffer size in bytes.
    pub buffer_size: usize,
    /// Verify every streamed write with `BLAKE3`.
    pub verify_blake3: bool,
    /// Compute `BLAKE3` digests while scanning files that lack provider checksums.
    pub compute_checksums_on_scan: bool,
    /// Optional deterministic timestamp suffix for conflict filenames.
    pub timestamp_label: Option<String>,
}

impl Default for SyncExecuteOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            allow_large_delete: false,
            buffer_size: drivequilt_core::DEFAULT_BUFFER_SIZE,
            verify_blake3: true,
            compute_checksums_on_scan: true,
            timestamp_label: None,
        }
    }
}

/// Full report returned after planning or executing a sync run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncExecutionReport {
    /// `UUIDv7` identifier for this run.
    pub run_id: String,
    /// Final lifecycle state.
    pub state: SyncRunState,
    /// Generated plan that drove the run.
    pub plan: SyncPlan,
    /// Final execution summary.
    pub summary: SyncSummary,
    /// Conflict records generated during this run.
    pub conflicts_created: Vec<SyncConflictRecord>,
    /// Non-fatal per-entry errors encountered during execution.
    pub errors: Vec<String>,
}

/// Current wall-clock time as Unix epoch milliseconds.
#[must_use]
pub fn unix_epoch_ms() -> i64 {
    let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).unwrap_or(i64::MAX)
}
