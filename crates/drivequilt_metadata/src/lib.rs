//! SQLite WAL + FTS5 metadata database, versioned migrations, corruption recovery,
//! and Spacedrive-inspired tiered indexer for `DriveQuilt` (Phase 3).

mod content;
mod db;
mod error;
mod indexer;
mod migrations;
mod models;
mod transfers;

use std::path::PathBuf;

pub use content::{
    ContentCopy, FileCopies, IndexedFile, VerifiedDuplicateGroup, VerifiedDuplicateMember,
    VerifiedDuplicateSummary, VerifiedTransferRegistration, lookup_file_copies_blocking,
    verify_indexed_file,
};
pub use db::{MetadataDb, OpenReport};
pub use error::{MetadataError, MetadataResult};
pub use indexer::{IndexOptions, compute_content_identity, index_provider};
pub use migrations::LATEST_SCHEMA_VERSION;
pub use models::{
    AccountRecord, DEFAULT_BATCH_SIZE, DbStats, DiskUsageSnapshot, EntryRecord, IndexMode,
    IndexRunSummary, PendingTransferAllocation, TransferJobRecord, TransferJobState,
    TransferOpKind,
};

/// Resolves the default OS data directory path for `metadata.db`.
///
/// Honors `DRIVEQUILT_DB` when set; otherwise uses:
/// - Windows: `%LOCALAPPDATA%\drivequilt\metadata.db`
/// - macOS: `~/Library/Application Support/drivequilt/metadata.db`
/// - Linux/Unix: `$XDG_DATA_HOME/drivequilt/metadata.db` or `~/.local/share/drivequilt/metadata.db`
pub fn default_db_path() -> MetadataResult<PathBuf> {
    if let Some(override_path) = std::env::var_os("DRIVEQUILT_DB")
        && !override_path.is_empty()
    {
        return Ok(PathBuf::from(override_path));
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))
        {
            return Ok(PathBuf::from(base).join("drivequilt").join("metadata.db"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("drivequilt")
                .join("metadata.db"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("drivequilt").join("metadata.db"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("drivequilt")
                .join("metadata.db"));
        }
    }

    Ok(PathBuf::from("metadata.db"))
}
