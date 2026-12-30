//! One-way backup and conflict-aware bidirectional sync engine for `DriveQuilt` (Phase 7).
//!
//! Components:
//! - [`ignore`]: `.gitignore`-style [`IgnoreMatcher`] backed by `globset`.
//! - [`models`]: sync pair configs, snapshot/baseline entries, actions, plans, and conflict records.
//! - [`guard`]: configurable [`DeletionGuard`] pausing mass deletions before execution.
//! - [`planner`]: pure deterministic diff planner implementing the conflict resolution matrix.
//! - [`store`]: `SQLite` persistence against `sync_pairs`, `sync_baselines`, `sync_runs`, and `sync_conflicts`.
//! - [`engine`]: [`SyncEngine`] executing verified streaming syncs and explicit conflict resolution.

pub mod engine;
pub mod error;
pub mod guard;
pub mod ignore;
pub mod models;
pub mod planner;
pub mod store;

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
pub use store::SyncStore;
