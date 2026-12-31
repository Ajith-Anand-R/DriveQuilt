//! Structured error types for `drivequilt_metadata`.

use std::path::PathBuf;

use drivequilt_core::DriveQuiltError;
use thiserror::Error;

/// Errors produced by the SQLite metadata database and indexer.
#[derive(Debug, Error)]
pub enum MetadataError {
    /// File metadata changed while its content was being verified.
    #[error("file changed during verification; refresh its index and try again")]
    ContentChanged,

    /// A record contains an incomplete checksum algorithm/value pair.
    #[error("metadata checksum requires both an algorithm and a non-empty value")]
    InvalidChecksum,

    /// Underlying `SQLite` error from `rusqlite`.
    #[error("metadata database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Schema migration error.
    #[error("metadata migration failed (version {version}): {reason}")]
    Migration {
        /// Target migration version.
        version: i64,
        /// Human-readable reason.
        reason: String,
    },

    /// Database integrity check reported corruption.
    #[error("metadata database '{path}' failed integrity check: {detail}")]
    Corrupt {
        /// Path to the corrupted database file.
        path: PathBuf,
        /// Diagnostic string returned by `SQLite`.
        detail: String,
    },

    /// Filesystem I/O error (e.g. creating parent dir or quarantining corrupt DB).
    #[error("metadata I/O error at '{path}': {source}")]
    Io {
        /// Path involved in the failing operation.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// Requested record or account was not found.
    #[error("metadata record not found: {0}")]
    NotFound(String),

    /// Unsupported indexing mode or operation.
    #[error("unsupported metadata operation: {0}")]
    Unsupported(String),

    /// Background writer thread terminated unexpectedly.
    #[error("metadata writer channel closed")]
    WriterClosed,

    /// Operation was cancelled by caller.
    #[error("metadata operation cancelled")]
    Cancelled,

    /// Serialization error for JSON columns (`capabilities`, `cursor_json`).
    #[error("metadata serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Storage provider error encountered during indexing.
    #[error(transparent)]
    Storage(#[from] DriveQuiltError),
}

/// Convenience result alias for metadata operations.
pub type MetadataResult<T> = Result<T, MetadataError>;

impl From<MetadataError> for DriveQuiltError {
    fn from(err: MetadataError) -> Self {
        match err {
            MetadataError::Cancelled => Self::TransferCancelled {
                bytes_transferred: 0,
            },
            MetadataError::NotFound(msg) => Self::NotFound { path: msg },
            MetadataError::Unsupported(op) => Self::UnsupportedOperation {
                provider: "metadata".to_owned(),
                operation: op,
            },
            MetadataError::Storage(inner) => inner,
            other => Self::Internal(other.to_string()),
        }
    }
}
