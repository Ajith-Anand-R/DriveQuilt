//! Error types for native file operations.

use std::path::PathBuf;

/// Errors returned by [`crate`] native file operations.
#[derive(Debug, thiserror::Error)]
pub enum NativeOpError {
    /// The requested path does not exist.
    #[error("path not found: {path}")]
    NotFound {
        /// Missing path.
        path: PathBuf,
    },
    /// Access was denied by the operating system.
    #[error("permission denied: {path}")]
    AccessDenied {
        /// Inaccessible path.
        path: PathBuf,
    },
    /// Destination already exists under a non-overwrite conflict policy.
    #[error("destination already exists: {path}")]
    AlreadyExists {
        /// Existing destination path.
        path: PathBuf,
    },
    /// Operation was cancelled cooperatively by caller.
    #[error("operation cancelled")]
    Cancelled,
    /// A path name is invalid on the target operating system.
    #[error("invalid path or name: {reason}")]
    InvalidName {
        /// Human-readable reason.
        reason: String,
    },
    /// Insufficient space on the destination volume.
    #[error("insufficient disk space on {path}: need {needed} bytes, {available} bytes free")]
    InsufficientSpace {
        /// Target volume/directory path.
        path: PathBuf,
        /// Bytes required.
        needed: u64,
        /// Bytes currently free.
        available: u64,
    },
    /// Verification detected a mismatch between source and destination.
    #[error("verification failed for {path}: {reason}")]
    VerificationFailed {
        /// Destination path that failed verification.
        path: PathBuf,
        /// Mismatch details.
        reason: String,
    },
    /// Source and destination resolve to the same physical file.
    #[error("source and destination are the same file: {path}")]
    SameFile {
        /// Path that matched.
        path: PathBuf,
    },
    /// A platform feature is not available on this OS.
    #[error("unsupported on this platform: {feature}")]
    Unsupported {
        /// Feature name.
        feature: String,
    },
    /// Underlying OS I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// What operation was attempted.
        context: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// Win32 API error code with context.
    #[error("{context} (OS error {code})")]
    OsCode {
        /// What operation was attempted.
        context: String,
        /// Raw OS error code.
        code: u32,
    },
}

impl NativeOpError {
    /// Converts an `std::io::Error` into the most specific [`NativeOpError`] variant.
    #[must_use]
    pub fn from_io(
        context: impl Into<String>,
        path: impl Into<PathBuf>,
        source: std::io::Error,
    ) -> Self {
        let path = path.into();
        match source.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound { path },
            std::io::ErrorKind::PermissionDenied => Self::AccessDenied { path },
            std::io::ErrorKind::AlreadyExists => Self::AlreadyExists { path },
            _ => Self::Io {
                context: context.into(),
                source,
            },
        }
    }

    /// Returns `true` if this error indicates cancellation.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }

    /// Returns `true` if this error indicates permission denial.
    #[must_use]
    pub const fn is_access_denied(&self) -> bool {
        matches!(self, Self::AccessDenied { .. })
    }

    /// Returns `true` if this error indicates a missing path.
    #[must_use]
    pub const fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }

    /// Returns `true` if this error indicates a destination collision.
    #[must_use]
    pub const fn is_already_exists(&self) -> bool {
        matches!(self, Self::AlreadyExists { .. })
    }
}

/// Convenience result alias for native file operations.
pub type NativeOpResult<T> = Result<T, NativeOpError>;
