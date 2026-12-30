//! Capability-based asynchronous storage provider trait.

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;
use nexus_core::{
    EntryMetadata, NexusResult, OverwritePolicy, ProviderCapabilities, ProviderDescriptor,
    ProviderHealth, ProviderPath, QuotaInfo,
};

/// Boxed asynchronous stream of byte chunks yielded by provider reads.
pub type BoxByteStream = BoxStream<'static, NexusResult<Bytes>>;

/// Streaming writer handle returned by [`StorageProvider::open_writer`].
///
/// Callers stream bounded chunks via [`Self::write_chunk`], finalize with
/// [`Self::finish`], or discard incomplete uploads via [`Self::abort`].
#[async_trait]
pub trait StorageWriter: Send {
    /// Writes a chunk of bytes into the destination stream.
    async fn write_chunk(&mut self, chunk: Bytes) -> NexusResult<()>;

    /// Commits and closes the upload, returning final destination metadata.
    async fn finish(self: Box<Self>) -> NexusResult<EntryMetadata>;

    /// Aborts and cleans up any incomplete upload state.
    async fn abort(self: Box<Self>) -> NexusResult<()>;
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

    /// Checks live provider availability without mutating user data.
    async fn health(&self) -> ProviderHealth;

    /// Retrieves storage quota information if supported by the backend.
    async fn quota(&self) -> NexusResult<QuotaInfo>;

    /// Lists direct child entries of a directory path.
    async fn list(&self, path: &ProviderPath) -> NexusResult<Vec<EntryMetadata>>;

    /// Retrieves normalized metadata for a file or directory.
    async fn stat(&self, path: &ProviderPath) -> NexusResult<EntryMetadata>;

    /// Returns `true` if a file or directory exists at `path`.
    async fn exists(&self, path: &ProviderPath) -> NexusResult<bool>;

    /// Creates a directory (and missing parent directories where supported).
    async fn create_dir(&self, path: &ProviderPath) -> NexusResult<()>;

    /// Opens a streaming reader for the entire file or an optional `[start..end)` byte range.
    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> NexusResult<BoxByteStream>;

    /// Reads an exact `[start..end)` byte range into memory.
    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> NexusResult<Bytes>;

    /// Opens a streaming writer for uploading a file.
    ///
    /// Conflict handling (`overwrite`) must be enforced before committing.
    async fn open_writer(
        &self,
        path: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> NexusResult<Box<dyn StorageWriter>>;

    /// Deletes a single file at `path`.
    async fn delete_file(&self, path: &ProviderPath) -> NexusResult<()>;

    /// Deletes an empty directory at `path`.
    ///
    /// Returns [`nexus_core::NexusError::DirectoryNotEmpty`] if children exist.
    async fn delete_empty_dir(&self, path: &ProviderPath) -> NexusResult<()>;

    /// Copies a file within this same provider.
    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> NexusResult<EntryMetadata>;

    /// Renames or moves a file within this same provider.
    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> NexusResult<()>;
}
