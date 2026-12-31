//! Structured error types for `drivequilt_sync`.

use drivequilt_core::DriveQuiltError;
use drivequilt_metadata::MetadataError;
use thiserror::Error;

/// Errors returned by the sync & backup engine.
#[derive(Debug, Error)]
pub enum SyncError {
    /// An ignore glob pattern failed to compile or was invalid.
    #[error("invalid ignore pattern '{pattern}': {reason}")]
    InvalidPattern {
        /// Offending pattern string.
        pattern: String,
        /// Human-readable explanation.
        reason: String,
    },

    /// A sync pair configuration failed validation.
    #[error("invalid sync configuration: {reason}")]
    InvalidConfig {
        /// Human-readable validation failure.
        reason: String,
    },

    /// A relative or provider path was invalid or escaped its root.
    #[error("invalid sync path '{path}': {reason}")]
    InvalidPath {
        /// Offending path string.
        path: String,
        /// Human-readable explanation.
        reason: String,
    },

    /// Requested sync pair, run, or conflict record was not found.
    #[error("sync record not found: {0}")]
    NotFound(String),

    /// Conflict resolution could not be completed safely.
    #[error("conflict resolution failed: {0}")]
    ConflictResolution(String),

    /// Deletion safety guard paused execution before mutating files.
    #[error("deletion safety guard paused backup: {0}")]
    DeletionGuard(String),

    /// `SQLite` persistence error against sync tables.
    #[error("sync store error: {0}")]
    Database(String),

    /// JSON serialization or deserialization error.
    #[error("sync serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Underlying storage provider error.
    #[error(transparent)]
    Storage(#[from] DriveQuiltError),

    /// Sync operation was cancelled by caller.
    #[error("sync operation cancelled")]
    Cancelled,

    /// Background blocking task failed to join.
    #[error("sync background task failed: {0}")]
    TaskJoin(String),
}

/// Convenience result alias for sync operations.
pub type SyncResult<T> = Result<T, SyncError>;

impl From<MetadataError> for SyncError {
    fn from(err: MetadataError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<SyncError> for DriveQuiltError {
    fn from(err: SyncError) -> Self {
        match err {
            SyncError::Cancelled => Self::TransferCancelled {
                bytes_transferred: 0,
            },
            SyncError::InvalidConfig { reason } => Self::InvalidConfig { reason },
            SyncError::InvalidPattern { pattern, reason } => Self::InvalidConfig {
                reason: format!("invalid ignore pattern '{pattern}': {reason}"),
            },
            SyncError::InvalidPath { path, reason } => Self::InvalidProviderPath { path, reason },
            SyncError::NotFound(msg) => Self::NotFound { path: msg },
            SyncError::Storage(inner) => inner,
            other => Self::Internal(other.to_string()),
        }
    }
}
