//! Capability-based asynchronous storage provider trait.

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltResult, EntryMetadata, OverwritePolicy, ProviderCapabilities, ProviderDescriptor,
    ProviderHealth, ProviderPath, QuotaInfo,
};
use futures::stream::BoxStream;

/// Boxed asynchronous stream of byte chunks yielded by provider reads.
pub type BoxByteStream = BoxStream<'static, DriveQuiltResult<Bytes>>;

/// Streaming writer handle returned by [`StorageProvider::open_writer`].
///
/// Callers stream bounded chunks via [`Self::write_chunk`], finalize with
/// [`Self::finish`], or discard incomplete uploads via [`Self::abort`].
#[async_trait]
pub trait StorageWriter: Send {
    /// Writes a chunk of bytes into the destination stream.
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()>;

    /// Commits and closes the upload, returning final destination metadata.
    async fn finish(self: Box<Self>) -> DriveQuiltResult<EntryMetadata>;

    /// Aborts and cleans up any incomplete upload state.
    async fn abort(self: Box<Self>) -> DriveQuiltResult<()>;
}

/// Unified asynchronous interface implemented by every storage provider adapter.
///
/// Future phases extend this trait with optional control-plane operations
/// (resumable upload sessions, versioning, trash recovery, change cursors,
/// and OAuth token refresh) gated honestly by [`ProviderCapabilities`].
#[async_trait]
pub trait StorageProvider: Send + Sync {
    /// Returns static descriptor metadata for this provider instance.
    fn descriptor(&self) -> ProviderDescriptor;

    /// Returns accurate capability flags supported by this instance.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Returns the validated canonical OS root directory when this provider is directly
    /// backed by the local filesystem (enabling native `drivequilt_native_ops` fast paths).
    fn native_local_root(&self) -> Option<&std::path::Path> {
        None
    }

    /// Checks live provider availability without mutating user data.
    async fn health(&self) -> ProviderHealth;

    /// Retrieves storage quota information if supported by the backend.
    async fn quota(&self) -> DriveQuiltResult<QuotaInfo>;

    /// Lists direct child entries of a directory path.
    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>>;

    /// Retrieves normalized metadata for a file or directory.
    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata>;

    /// Returns `true` if a file or directory exists at `path`.
    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool>;

    /// Creates a directory (and missing parent directories where supported).
    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()>;

    /// Opens a streaming reader for the entire file or an optional `[start..end)` byte range.
    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream>;

    /// Reads an exact `[start..end)` byte range into memory.
    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes>;

    /// Opens a streaming writer for uploading a file.
    ///
    /// Conflict handling (`overwrite`) must be enforced before committing.
    async fn open_writer(
        &self,
        path: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<Box<dyn StorageWriter>>;

    /// Deletes a single file at `path`.
    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()>;

    /// Deletes an empty directory at `path`.
    ///
    /// Returns [`drivequilt_core::DriveQuiltError::DirectoryNotEmpty`] if children exist.
    async fn delete_empty_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()>;

    /// Copies a file within this same provider.
    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata>;

    /// Renames or moves a file within this same provider.
    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()>;
}
