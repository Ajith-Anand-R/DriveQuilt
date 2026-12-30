//! SQLite WAL + FTS5 metadata database, versioned migrations, corruption recovery,
//! and Spacedrive-inspired tiered indexer for Alpha Nexus (Phase 3).

mod db;
mod error;
mod indexer;
mod migrations;
mod models;

use std::path::PathBuf;

pub use db::{MetadataDb, OpenReport};
pub use error::{MetadataError, MetadataResult};
pub use indexer::{IndexOptions, compute_content_identity, index_provider};
pub use migrations::LATEST_SCHEMA_VERSION;
pub use models::{
    AccountRecord, DEFAULT_BATCH_SIZE, DbStats, DiskUsageSnapshot, EntryRecord, IndexMode,
    IndexRunSummary,
};

/// Resolves the default OS data directory path for `metadata.db`.
///
/// Honors `ALPHA_NEXUS_DB` when set; otherwise uses:
/// - Windows: `%LOCALAPPDATA%\alpha-nexus\metadata.db`
/// - macOS: `~/Library/Application Support/alpha-nexus/metadata.db`
/// - Linux/Unix: `$XDG_DATA_HOME/alpha-nexus/metadata.db` or `~/.local/share/alpha-nexus/metadata.db`
pub fn default_db_path() -> MetadataResult<PathBuf> {
    if let Some(override_path) = std::env::var_os("ALPHA_NEXUS_DB")
        && !override_path.is_empty()
    {
        return Ok(PathBuf::from(override_path));
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))
        {
            return Ok(PathBuf::from(base).join("alpha-nexus").join("metadata.db"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("alpha-nexus")
                .join("metadata.db"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("alpha-nexus").join("metadata.db"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("alpha-nexus")
                .join("metadata.db"));
        }
    }

    Ok(PathBuf::from("metadata.db"))
}
