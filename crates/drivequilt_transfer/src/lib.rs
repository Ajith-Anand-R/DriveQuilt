//! Durable `SQLite`-backed transfer queue, bounded concurrency worker pool,
//! crash recovery, and verified non-destructive cross-provider move engine.
//!
//! Reuses:
//! - [`drivequilt_metadata::MetadataDb`] `transfer_jobs` table (WAL single-writer actor).
//! - [`drivequilt_storage`] streaming transfer primitives and `BLAKE3` verification.
//! - `backon` (`Apache-2.0`, Xuanwo) for jittered exponential retry backoff.

mod placement;
mod scheduler;
mod source_guard;

pub use placement::{
    CopyDestinationPreview, CopyDestinationState, CopyPlacementPreview, RemovedCopyReport,
    UploadDuplicateCheck, check_local_upload_duplicates, enqueue_copy_placement,
    preview_copy_placement, remove_redundant_copy,
};

pub use scheduler::{
    JobEventCallback, TransferEngine, TransferEngineConfig, TransferEngineSummary,
    compute_backoff_ms, decode_overwrite_policy, encode_overwrite_policy,
};
