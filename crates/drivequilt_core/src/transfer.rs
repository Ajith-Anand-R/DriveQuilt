//! Shared transfer options, policies, progress, and pooling mode enums.

use serde::{Deserialize, Serialize};

use crate::{Checksum, VirtualPath};

/// Default bounded transfer buffer size (1 MiB).
pub const DEFAULT_BUFFER_SIZE: usize = 1024 * 1024;
/// Minimum allowed transfer buffer size (4 KiB).
pub const MIN_BUFFER_SIZE: usize = 4 * 1024;
/// Maximum allowed transfer buffer size (16 MiB).
pub const MAX_BUFFER_SIZE: usize = 16 * 1024 * 1024;

/// Operating modes defined by the `DriveQuilt` storage pooling architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    /// Each connected account remains independently addressable in the unified namespace.
    Namespace,
    /// Destinations are chosen dynamically by policy, free capacity, and reliability.
    IntelligentPool,
    /// Redundant copies are maintained across independent storage providers.
    Protection,
}

/// Explicit conflict handling policy when a transfer destination already exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverwritePolicy {
    /// Fail with [`crate::DriveQuiltError::AlreadyExists`] without modifying destination.
    #[default]
    Fail,
    /// Skip the transfer and keep the existing destination file untouched.
    Skip,
    /// Explicitly replace the existing destination file after staging completes.
    Overwrite,
}

/// Tuning and safety options for a streaming file transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferOptions {
    /// Bounded chunk buffer size in bytes (clamped between 4 KiB and 16 MiB).
    pub buffer_size: usize,
    /// Conflict handling policy for existing destinations.
    pub overwrite: OverwritePolicy,
    /// Whether to compute and verify a BLAKE3 digest across the transfer stream.
    pub verify_blake3: bool,
}

impl Default for TransferOptions {
    fn default() -> Self {
        Self {
            buffer_size: DEFAULT_BUFFER_SIZE,
            overwrite: OverwritePolicy::Fail,
            verify_blake3: true,
        }
    }
}

impl TransferOptions {
    /// Returns the validated buffer size clamped into `[MIN_BUFFER_SIZE, MAX_BUFFER_SIZE]`.
    #[must_use]
    pub fn clamped_buffer_size(&self) -> usize {
        self.buffer_size.clamp(MIN_BUFFER_SIZE, MAX_BUFFER_SIZE)
    }
}

/// Snapshot of progress emitted during a streaming transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    /// Bytes transferred so far.
    pub bytes_transferred: u64,
    /// Total expected bytes, if known.
    pub total_bytes: Option<u64>,
}

/// Outcome returned after a completed or skipped transfer operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferSummary {
    /// Source virtual or local descriptor.
    pub source: String,
    /// Destination virtual or local descriptor.
    pub destination: String,
    /// Exact bytes written (`0` if skipped).
    pub bytes_transferred: u64,
    /// Whether the operation was skipped due to [`OverwritePolicy::Skip`].
    pub skipped: bool,
    /// Whether a same-provider native copy shortcut was used.
    pub used_native_copy: bool,
    /// Verified BLAKE3 checksum if computed.
    pub checksum: Option<Checksum>,
    /// Optional resolved virtual path of destination.
    pub destination_virtual_path: Option<VirtualPath>,
}
