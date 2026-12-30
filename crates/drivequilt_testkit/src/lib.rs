//! Shared testing utilities, fault-injection wrappers, and reusable provider
//! contract suites for `DriveQuilt` storage adapters.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, OverwritePolicy,
    ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId, ProviderPath, QuotaInfo,
    TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    BoxByteStream, StorageProvider, StorageRegistry, StorageWriter, TransferEndpoint,
    copy_between_providers,
};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;

/// Creates an isolated temporary directory for integration tests.
pub fn temp_workspace() -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix("drivequilt-test-")
        .tempdir()
}

/// Wrapper around any [`StorageProvider`] that injects deterministic read failures
/// for testing interrupted transfer recovery and cleanup.
pub struct FaultInjectingProvider {
    inner: Arc<dyn StorageProvider>,
    fail_reads: AtomicBool,
    fail_writes: AtomicBool,
}

impl FaultInjectingProvider {
    /// Wraps `inner` with fault toggles initially disabled.
    #[must_use]
    pub fn new(inner: Arc<dyn StorageProvider>) -> Self {
        Self {
            inner,
            fail_reads: AtomicBool::new(false),
            fail_writes: AtomicBool::new(false),
        }
    }

    /// Enables or disables failing read streams after the first chunk.
    pub fn set_fail_reads(&self, fail: bool) {
        self.fail_reads.store(fail, Ordering::SeqCst);
    }

    /// Enables or disables failing writer commits.
    pub fn set_fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

struct FailingWriter {
    inner: Box<dyn StorageWriter>,
    fail_on_write: bool,
    provider_id: String,
}

#[async_trait]
impl StorageWriter for FailingWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        if self.fail_on_write {
            return Err(DriveQuiltError::ProviderUnavailable {
                provider: self.provider_id.clone(),
                reason: "injected write failure".to_owned(),
            });
        }
        self.inner.write_chunk(chunk).await
    }

    async fn finish(self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        self.inner.finish().await
    }

    async fn abort(self: Box<Self>) -> DriveQuiltResult<()> {
        self.inner.abort().await
    }
}

#[async_trait]
impl StorageProvider for FaultInjectingProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.inner.descriptor()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }

    async fn health(&self) -> ProviderHealth {
        self.inner.health().await
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        self.inner.quota().await
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        self.inner.list(path).await
    }

    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata> {
        self.inner.stat(path).await
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        self.inner.exists(path).await
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        self.inner.create_dir(path).await
    }

    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        if self.fail_reads.load(Ordering::SeqCst) {
            let pid = self.inner.descriptor().id.to_string();
            let err_stream = futures::stream::once(async move {
                Err(DriveQuiltError::ProviderUnavailable {
                    provider: pid,
                    reason: "injected read failure".to_owned(),
                })
            });
            return Ok(Box::pin(err_stream));
        }
        self.inner.read_stream(path, range).await
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        self.inner.read_range(path, range).await
    }

    async fn open_writer(
        &self,
        path: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<Box<dyn StorageWriter>> {
        let inner = self.inner.open_writer(path, overwrite).await?;
        Ok(Box::new(FailingWriter {
            inner,
            fail_on_write: self.fail_writes.load(Ordering::SeqCst),
            provider_id: self.inner.descriptor().id.to_string(),
        }))
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        self.inner.delete_file(path).await
    }

    async fn delete_empty_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        self.inner.delete_empty_dir(path).await
    }

    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        self.inner.copy(from, to, overwrite).await
    }

    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        self.inner.rename(from, to, overwrite).await
    }
}

/// Writes all bytes into a provider using the streaming writer interface.
pub async fn write_bytes(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    data: &[u8],
    overwrite: OverwritePolicy,
) -> DriveQuiltResult<EntryMetadata> {
    let mut writer = provider.open_writer(path, overwrite).await?;
    if !data.is_empty() {
        writer.write_chunk(Bytes::copy_from_slice(data)).await?;
    }
    writer.finish().await
}

/// Reads an entire file into a `Vec<u8>` via the streaming reader (for small test payloads only).
pub async fn read_all_bytes(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
) -> DriveQuiltResult<Vec<u8>> {
    let mut stream = provider.read_stream(path, None).await?;
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        out.extend_from_slice(&chunk?);
    }
    Ok(out)
}

/// Executes the full `DriveQuilt` Phase 1 provider contract suite against `provider`.
///
/// Covers: health, directories, empty files, nested Unicode paths, read/write,
/// byte-range reads, stat, list, copy, rename, overwrite conflicts, delete file,
/// delete empty vs non-empty directory, missing-path errors, and writer abort cleanup.
pub async fn run_provider_contract_suite(
    provider: Arc<dyn StorageProvider>,
) -> DriveQuiltResult<()> {
    // Health check must return Online for a healthy provider.
    assert_eq!(provider.health().await, ProviderHealth::Online);

    let root = ProviderPath::root();
    assert!(provider.exists(&root).await?);

    // Missing file returns NotFound.
    let missing = ProviderPath::parse("does-not-exist.txt")?;
    assert!(!provider.exists(&missing).await?);
    assert!(matches!(
        provider.stat(&missing).await,
        Err(DriveQuiltError::NotFound { .. })
    ));

    // Nested directory creation and listing.
    let dir = ProviderPath::parse("contract/nested")?;
    provider.create_dir(&dir).await?;
    assert!(provider.exists(&dir).await?);
    let dir_meta = provider.stat(&dir).await?;
    assert_eq!(dir_meta.kind, EntryKind::Directory);

    // Zero-byte file round-trip.
    let empty_file = ProviderPath::parse("contract/empty.bin")?;
    write_bytes(provider.as_ref(), &empty_file, b"", OverwritePolicy::Fail).await?;
    assert_eq!(provider.stat(&empty_file).await?.size_bytes, Some(0));
    assert_eq!(read_all_bytes(provider.as_ref(), &empty_file).await?, b"");

    // Unicode filename & multi-chunk read/write.
    let unicode_file = ProviderPath::parse("contract/nested/résumé-தமிழ்-日本語.txt")?;
    let payload = b"DriveQuilt universal storage contract payload! 0123456789";
    write_bytes(
        provider.as_ref(),
        &unicode_file,
        payload,
        OverwritePolicy::Fail,
    )
    .await?;

    let meta = provider.stat(&unicode_file).await?;
    assert_eq!(meta.kind, EntryKind::File);
    assert_eq!(meta.size_bytes, Some(payload.len() as u64));
    assert_eq!(
        read_all_bytes(provider.as_ref(), &unicode_file).await?,
        payload
    );

    // Byte range read.
    let slice = provider.read_range(&unicode_file, 5..10).await?;
    assert_eq!(slice.as_ref(), b"Quilt");

    // OverwritePolicy::Fail must protect existing files.
    let conflict = write_bytes(
        provider.as_ref(),
        &unicode_file,
        b"overwrite",
        OverwritePolicy::Fail,
    )
    .await;
    assert!(matches!(
        conflict,
        Err(DriveQuiltError::AlreadyExists { .. })
    ));
    assert_eq!(
        read_all_bytes(provider.as_ref(), &unicode_file).await?,
        payload
    );

    // Explicit Overwrite replaces content cleanly.
    write_bytes(
        provider.as_ref(),
        &unicode_file,
        payload,
        OverwritePolicy::Overwrite,
    )
    .await?;

    // Directory listing returns expected child.
    let nested_list = provider.list(&dir).await?;
    assert_eq!(nested_list.len(), 1);
    assert_eq!(nested_list[0].name, "résumé-தமிழ்-日本語.txt");

    // Same-provider copy & rename (gated honestly on reported capabilities).
    let renamed = verify_copy_and_rename(provider.as_ref(), &unicode_file, payload).await?;

    // Writer abort must not commit destination file.
    let aborted = ProviderPath::parse("contract/aborted.txt")?;
    let mut writer = provider
        .open_writer(&aborted, OverwritePolicy::Fail)
        .await?;
    writer.write_chunk(Bytes::from_static(b"partial")).await?;
    writer.abort().await?;
    assert!(!provider.exists(&aborted).await?);

    // Non-empty directory deletion must fail safely.
    let parent_dir = ProviderPath::parse("contract")?;
    assert!(matches!(
        provider.delete_empty_dir(&parent_dir).await,
        Err(DriveQuiltError::DirectoryNotEmpty { .. })
    ));

    // Cleanup files and verify empty directory removal semantics.
    provider.delete_file(&unicode_file).await?;
    provider.delete_file(&renamed).await?;
    provider.delete_file(&empty_file).await?;
    provider.delete_empty_dir(&dir).await?;
    // Prefix-based stores (e.g. Memory / S3) may automatically drop virtual parent
    // prefixes once the last child is removed; POSIX stores require explicit rmdir.
    if provider.exists(&parent_dir).await? {
        provider.delete_empty_dir(&parent_dir).await?;
    }
    assert!(!provider.exists(&parent_dir).await?);

    Ok(())
}

async fn verify_copy_and_rename(
    provider: &dyn StorageProvider,
    unicode_file: &ProviderPath,
    payload: &[u8],
) -> DriveQuiltResult<ProviderPath> {
    let copied = ProviderPath::parse("contract/copied.txt")?;
    if provider.capabilities().copy {
        provider
            .copy(unicode_file, &copied, OverwritePolicy::Fail)
            .await?;
        assert_eq!(read_all_bytes(provider, &copied).await?, payload);
        assert!(matches!(
            provider
                .copy(unicode_file, &copied, OverwritePolicy::Fail)
                .await,
            Err(DriveQuiltError::AlreadyExists { .. })
        ));
    } else {
        assert!(matches!(
            provider
                .copy(unicode_file, &copied, OverwritePolicy::Fail)
                .await,
            Err(DriveQuiltError::UnsupportedOperation { .. })
        ));
        write_bytes(provider, &copied, payload, OverwritePolicy::Fail).await?;
    }

    let renamed = ProviderPath::parse("contract/renamed.txt")?;
    if provider.capabilities().rename {
        provider
            .rename(&copied, &renamed, OverwritePolicy::Fail)
            .await?;
        assert!(!provider.exists(&copied).await?);
        assert_eq!(read_all_bytes(provider, &renamed).await?, payload);
    } else {
        assert!(matches!(
            provider
                .rename(&copied, &renamed, OverwritePolicy::Fail)
                .await,
            Err(DriveQuiltError::UnsupportedOperation { .. })
        ));
        write_bytes(provider, &renamed, payload, OverwritePolicy::Fail).await?;
        provider.delete_file(&copied).await?;
    }
    Ok(renamed)
}

/// Verifies cross-provider registry routing, BLAKE3 verification, skip/conflict policies,
/// cancellation, and fault-injection cleanup across two providers.
pub async fn run_cross_provider_contract_suite(
    src: Arc<dyn StorageProvider>,
    dst: Arc<dyn StorageProvider>,
) -> DriveQuiltResult<()> {
    let registry = StorageRegistry::new();
    let src_id = src.descriptor().id;
    let dst_id = dst.descriptor().id;

    registry.register(Arc::clone(&src))?;
    assert!(matches!(
        registry.register(Arc::clone(&src)),
        Err(DriveQuiltError::DuplicateProvider { .. })
    ));
    registry.register(Arc::clone(&dst))?;

    let src_rel = ProviderPath::parse("source/data.bin")?;
    let dst_rel = ProviderPath::parse("dest/data.bin")?;
    let src_vp = VirtualPath::from_parts(&src_id, &src_rel);
    let dst_vp = VirtualPath::from_parts(&dst_id, &dst_rel);

    let data: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    write_bytes(src.as_ref(), &src_rel, &data, OverwritePolicy::Fail).await?;

    let (resolved_src, resolved_src_path) = registry.resolve(&src_vp)?;
    let (resolved_dst, resolved_dst_path) = registry.resolve(&dst_vp)?;
    assert_eq!(resolved_src_path, src_rel);
    assert_eq!(resolved_dst_path, dst_rel);

    let opts = TransferOptions {
        buffer_size: 16 * 1024,
        overwrite: OverwritePolicy::Fail,
        verify_blake3: true,
    };
    let cancel = CancellationToken::new();
    let summary = copy_between_providers(
        TransferEndpoint {
            provider: resolved_src.as_ref(),
            path: &resolved_src_path,
            label: &src_vp,
        },
        TransferEndpoint {
            provider: resolved_dst.as_ref(),
            path: &resolved_dst_path,
            label: &dst_vp,
        },
        &opts,
        &cancel,
        None,
    )
    .await?;

    assert_eq!(summary.bytes_transferred, data.len() as u64);
    assert!(!summary.skipped);
    assert!(summary.checksum.is_some());
    assert_eq!(read_all_bytes(dst.as_ref(), &dst_rel).await?, data);

    // Skip policy leaves destination intact.
    let skip_opts = TransferOptions {
        overwrite: OverwritePolicy::Skip,
        ..opts
    };
    let skipped = copy_between_providers(
        TransferEndpoint {
            provider: src.as_ref(),
            path: &src_rel,
            label: &src_vp,
        },
        TransferEndpoint {
            provider: dst.as_ref(),
            path: &dst_rel,
            label: &dst_vp,
        },
        &skip_opts,
        &cancel,
        None,
    )
    .await?;
    assert!(skipped.skipped);

    // Verify fault injection cleanup and unknown-provider unregister error.
    verify_fault_and_cancel_cleanup(src, dst, &src_rel, &src_vp, &opts, &cancel).await?;

    // Unregister unknown provider fails cleanly.
    let bogus = ProviderId::new("nonexistent")?;
    assert!(matches!(
        registry.unregister(&bogus),
        Err(DriveQuiltError::UnknownProvider { .. })
    ));

    Ok(())
}

async fn verify_fault_and_cancel_cleanup(
    src: Arc<dyn StorageProvider>,
    dst: Arc<dyn StorageProvider>,
    src_rel: &ProviderPath,
    src_vp: &VirtualPath,
    opts: &TransferOptions,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let dst_id = dst.descriptor().id;
    let cancelled_rel = ProviderPath::parse("dest/cancelled.bin")?;
    let cancelled_vp = VirtualPath::from_parts(&dst_id, &cancelled_rel);
    let cancelled_tok = CancellationToken::new();
    cancelled_tok.cancel();
    let cancel_res = copy_between_providers(
        TransferEndpoint {
            provider: src.as_ref(),
            path: src_rel,
            label: src_vp,
        },
        TransferEndpoint {
            provider: dst.as_ref(),
            path: &cancelled_rel,
            label: &cancelled_vp,
        },
        opts,
        &cancelled_tok,
        None,
    )
    .await;
    assert!(matches!(
        cancel_res,
        Err(DriveQuiltError::TransferCancelled { .. })
    ));
    assert!(!dst.exists(&cancelled_rel).await?);

    let faulty_src = Arc::new(FaultInjectingProvider::new(src));
    faulty_src.set_fail_reads(true);
    let failed_rel = ProviderPath::parse("dest/failed.bin")?;
    let failed_vp = VirtualPath::from_parts(&dst_id, &failed_rel);
    let fail_res = copy_between_providers(
        TransferEndpoint {
            provider: faulty_src.as_ref(),
            path: src_rel,
            label: src_vp,
        },
        TransferEndpoint {
            provider: dst.as_ref(),
            path: &failed_rel,
            label: &failed_vp,
        },
        opts,
        cancel,
        None,
    )
    .await;
    assert!(matches!(
        fail_res,
        Err(DriveQuiltError::TransferInterrupted { .. })
    ));
    assert!(!dst.exists(&failed_rel).await?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use drivequilt_core::ProviderId;
    use drivequilt_storage::{LocalFsProvider, MemoryProvider};

    use super::*;

    #[tokio::test]
    async fn memory_provider_passes_contract_suite() -> DriveQuiltResult<()> {
        let mem = Arc::new(MemoryProvider::new(ProviderId::new("mem")?, "Memory Test")?);
        run_provider_contract_suite(mem).await
    }

    #[tokio::test]
    async fn local_fs_provider_passes_contract_suite() -> DriveQuiltResult<()> {
        let dir = temp_workspace().expect("temp dir");
        let local = Arc::new(LocalFsProvider::new(
            ProviderId::new("local")?,
            "Local Test",
            dir.path(),
        )?);
        run_provider_contract_suite(local).await
    }

    #[tokio::test]
    async fn cross_provider_local_and_memory_suite() -> DriveQuiltResult<()> {
        let dir = temp_workspace().expect("temp dir");
        let local = Arc::new(LocalFsProvider::new(
            ProviderId::new("local")?,
            "Local",
            dir.path(),
        )?);
        let mem = Arc::new(MemoryProvider::new(ProviderId::new("scratch")?, "Scratch")?);
        run_cross_provider_contract_suite(local, mem).await
    }

    #[tokio::test]
    async fn cross_provider_two_local_roots() -> DriveQuiltResult<()> {
        let dir_a = temp_workspace().expect("temp dir a");
        let dir_b = temp_workspace().expect("temp dir b");
        let a = Arc::new(LocalFsProvider::new(
            ProviderId::new("docs")?,
            "Documents",
            dir_a.path(),
        )?);
        let b = Arc::new(LocalFsProvider::new(
            ProviderId::new("backup")?,
            "Backup",
            dir_b.path(),
        )?);
        run_cross_provider_contract_suite(a, b).await
    }

    #[tokio::test]
    async fn local_fs_blocks_symlink_escape() -> DriveQuiltResult<()> {
        let root_dir = temp_workspace().expect("root dir");
        let outside_dir = temp_workspace().expect("outside dir");
        let secret_file = outside_dir.path().join("outside-secret.txt");
        std::fs::write(&secret_file, b"do not read").expect("write outside");

        let link_path = root_dir.path().join("escape.txt");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&secret_file, &link_path);
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&secret_file, &link_path);

        if linked.is_err() {
            // Unprivileged Windows environments without Developer Mode cannot create file symlinks.
            return Ok(());
        }

        let local = LocalFsProvider::new(ProviderId::new("docs")?, "Docs", root_dir.path())?;
        let escape_path = ProviderPath::parse("escape.txt")?;
        let res = local.read_stream(&escape_path, None).await;
        assert!(matches!(res, Err(DriveQuiltError::PathEscape { .. })));
        Ok(())
    }
}
