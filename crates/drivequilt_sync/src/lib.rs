//! One-way backup and conflict-aware bidirectional sync engine for `DriveQuilt` (Phase 7).
//!
//! Components:
//! - [`ignore`]: `.gitignore`-style [`IgnoreMatcher`] backed by `globset`.
//! - [`models`]: sync pair configs, snapshot/baseline entries, actions, plans, and conflict records.
//! - [`guard`]: configurable [`DeletionGuard`] pausing mass deletions before execution.
//! - [`planner`]: pure deterministic diff planner implementing the conflict resolution matrix.
//! - [`store`]: `SQLite` persistence against `sync_pairs`, `sync_baselines`, `sync_runs`, and `sync_conflicts`.
//! - [`engine`]: [`SyncEngine`] executing verified streaming syncs and explicit conflict resolution.

pub mod backup;
pub mod engine;
pub mod error;
pub mod guard;
pub mod ignore;
pub mod models;
pub mod planner;
pub mod recovery;
pub mod scheduler;
pub mod store;

pub use backup::{
    BackupEngineBackend, BackupRecoveryStore, BackupScheduleConfig, BackupSnapshotEntry,
    BackupSnapshotRecord, DEFAULT_BACKUP_INTERVAL_SECS, DEFAULT_DEBOUNCE_SECS, DEFAULT_MAX_RETRIES,
    DEFAULT_RETENTION_KEEP_VERSIONS, DEFAULT_RETENTION_MAX_AGE_DAYS, DEFAULT_RETRY_BACKOFF_SECS,
    RestoreConflictMode, RestoreRunRecord, secs_to_ms,
};
pub use engine::{SyncEngine, format_conflict_path};
pub use error::{SyncError, SyncResult};
pub use guard::{DEFAULT_MAX_DELETE_PCT, DEFAULT_MIN_FILES, DeletionGuard, DeletionGuardTriggered};
pub use ignore::{DEFAULT_IGNORE_PATTERNS, IgnoreMatcher, normalize_rel_path};
pub use models::{
    BaselineEntry, ConflictResolution, DeletePolicy, SnapshotEntry, SyncAction, SyncConflictKind,
    SyncConflictRecord, SyncExecuteOptions, SyncExecutionReport, SyncMode, SyncPairConfig,
    SyncPlan, SyncRunRecord, SyncRunState, SyncSummary,
};
pub use planner::build_sync_plan;
pub use recovery::{
    RestoreOptions, RestoreReport, SNAPSHOT_VERSIONS_SUBDIR, SnapshotPruneReport,
    SnapshotVerifyReport, archive_version_blob, compute_manifest_blake3, create_snapshot,
    prune_snapshots, restore_snapshot, validate_safe_rel_path, verify_snapshot,
    version_blob_rel_path,
};
pub use scheduler::{
    BackupPairRuntime, BackupRuntimeResolver, BackupScheduler, BackupSchedulerEvent,
    SchedulerEventCallback,
};
pub use store::SyncStore;
