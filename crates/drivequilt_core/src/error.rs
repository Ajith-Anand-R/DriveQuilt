//! Structured error taxonomy shared across `DriveQuilt` crates.

use std::fmt;

use thiserror::Error;

/// Top-level error categories shared across `DriveQuilt` crates.
#[derive(Debug, Error)]
pub enum DriveQuiltError {
    /// Invalid unified virtual path syntax or unsafe segment.
    #[error("invalid virtual path '{path}': {reason}")]
    InvalidVirtualPath {
        /// Original offending path input.
        path: String,
        /// Explanation of why validation failed.
        reason: String,
    },

    /// Invalid provider-relative path syntax or unsafe segment.
    #[error("invalid provider path '{path}': {reason}")]
    InvalidProviderPath {
        /// Original offending path input.
        path: String,
        /// Explanation of why validation failed.
        reason: String,
    },

    /// Invalid provider identifier slug.
    #[error("invalid provider id '{value}': {reason}")]
    InvalidProviderId {
        /// Offending identifier string.
        value: String,
        /// Explanation of the format violation.
        reason: String,
    },

    /// Generic invalid opaque identifier.
    #[error("invalid {kind}: {reason}")]
    InvalidIdentifier {
        /// Identifier type name.
        kind: &'static str,
        /// Explanation of the violation.
        reason: String,
    },

    /// Path escaped a configured storage root boundary (e.g., via traversal or symlink).
    #[error("path escape blocked for provider '{provider}': {reason}")]
    PathEscape {
        /// Provider identifier where the escape was attempted.
        provider: String,
        /// Explanation of the violation.
        reason: String,
    },

    /// Referenced provider identifier is not registered.
    #[error("unknown provider '{provider}'")]
    UnknownProvider {
        /// Missing provider identifier.
        provider: String,
    },

    /// Attempted to register a provider with an already-used identifier.
    #[error("provider '{provider}' is already registered")]
    DuplicateProvider {
        /// Conflicting provider identifier.
        provider: String,
    },

    /// Requested file or directory does not exist.
    #[error("not found: {path}")]
    NotFound {
        /// Logical or virtual path that could not be found.
        path: String,
    },

    /// Operation was rejected due to insufficient permissions.
    #[error("permission denied: {path}")]
    PermissionDenied {
        /// Logical or virtual path where access was denied.
        path: String,
    },

    /// Expected a file, but encountered a directory.
    #[error("path is a directory: {path}")]
    IsADirectory {
        /// Offending path.
        path: String,
    },

    /// Expected a directory, but encountered a file.
    #[error("path is not a directory: {path}")]
    NotADirectory {
        /// Offending path.
        path: String,
    },

    /// Attempted to delete a directory that still contains entries.
    #[error("directory is not empty: {path}")]
    DirectoryNotEmpty {
        /// Offending directory path.
        path: String,
    },

    /// Requested operation is not supported by the target storage provider.
    #[error("operation '{operation}' is not supported by provider '{provider}'")]
    UnsupportedOperation {
        /// Provider identifier.
        provider: String,
        /// Unsupported operation or capability name.
        operation: String,
    },

    /// Destination already exists and overwrite policy forbids replacing it.
    #[error("destination already exists: {path}")]
    AlreadyExists {
        /// Conflicting destination path.
        path: String,
    },

    /// Target storage provider lacks free capacity.
    #[error("insufficient storage space on provider '{provider}': {reason}")]
    StorageExhausted {
        /// Provider identifier.
        provider: String,
        /// Context describing the shortfall.
        reason: String,
    },

    /// Configuration file or provider settings failed validation.
    #[error("invalid configuration: {reason}")]
    InvalidConfig {
        /// Description of the configuration error.
        reason: String,
    },

    /// Transfer was explicitly cancelled by the caller.
    #[error("transfer cancelled after {bytes_transferred} bytes")]
    TransferCancelled {
        /// Number of bytes written before cancellation.
        bytes_transferred: u64,
    },

    /// Transfer was interrupted before completion.
    #[error("transfer interrupted after {bytes_transferred} bytes: {reason}")]
    TransferInterrupted {
        /// Number of bytes written before interruption.
        bytes_transferred: u64,
        /// Underlying failure explanation.
        reason: String,
    },

    /// Computed integrity checksum did not match expected value.
    #[error("integrity mismatch for '{path}': expected {expected}, actual {actual}")]
    IntegrityMismatch {
        /// Path of the affected file.
        path: String,
        /// Expected digest hex string.
        expected: String,
        /// Actual digest hex string.
        actual: String,
    },

    /// Provider is currently disconnected or unreachable.
    #[error("provider '{provider}' is unavailable: {reason}")]
    ProviderUnavailable {
        /// Provider identifier.
        provider: String,
        /// Context explaining why it is unavailable.
        reason: String,
    },

    /// Invalid range request.
    #[error("invalid byte range for '{path}': {reason}")]
    InvalidRange {
        /// Target path.
        path: String,
        /// Reason the byte range cannot be satisfied.
        reason: String,
    },

    /// Destructive operation refused without explicit confirmation.
    #[error("confirmation required: {action}")]
    ConfirmationRequired {
        /// Description of the destructive action requiring confirmation.
        action: String,
    },

    /// Underlying I/O failure with contextual message.
    #[error("io error ({context}): {message}")]
    Io {
        /// Operation context (sanitized).
        context: String,
        /// Error description.
        message: String,
    },

    /// Unexpected internal failure.
    #[error("internal error: {0}")]
    Internal(String),
}

impl DriveQuiltError {
    /// Returns `true` if the error represents a transient condition worth retrying.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::ProviderUnavailable { .. } | Self::TransferInterrupted { .. }
        )
    }

    /// Maps an error category to a stable CLI exit code.
    ///
    /// - `2`: Invalid input / path / configuration / confirmation required
    /// - `3`: Unavailable provider
    /// - `4`: Conflict / already exists / directory not empty
    /// - `1`: General operational error
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidVirtualPath { .. }
            | Self::InvalidProviderPath { .. }
            | Self::InvalidProviderId { .. }
            | Self::InvalidIdentifier { .. }
            | Self::InvalidConfig { .. }
            | Self::InvalidRange { .. }
            | Self::ConfirmationRequired { .. } => 2,
            Self::ProviderUnavailable { .. } => 3,
            Self::AlreadyExists { .. }
            | Self::DuplicateProvider { .. }
            | Self::DirectoryNotEmpty { .. } => 4,
            _ => 1,
        }
    }

    /// Constructs a sanitized [`DriveQuiltError::Io`] from an `std::io::Error`.
    #[must_use]
    pub fn io(context: impl Into<String>, err: &std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            message: err.to_string(),
        }
    }
}

/// Convenience result alias for `DriveQuilt` operations.
pub type DriveQuiltResult<T> = Result<T, DriveQuiltError>;

/// Safe display wrapper for sensitive or optional strings in diagnostics.
#[derive(Clone, Copy)]
pub struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}
