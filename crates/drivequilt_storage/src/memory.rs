//! Deterministic in-memory storage provider backed by Apache `OpenDAL` (`services-memory`).

use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryMetadata, OverwritePolicy, ProviderCapabilities,
    ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind, ProviderPath, QuotaInfo,
    TransferOptions, TransferSummary, VirtualPath,
};
use opendal::{Operator, services};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};
use crate::transfer::{TransferEndpoint, copy_between_providers};

/// Deterministic in-memory provider suitable for automated tests and scratch workspaces.
#[derive(Debug, Clone)]
pub struct MemoryProvider {
    id: ProviderId,
    display_name: String,
    op: Operator,
    capabilities: ProviderCapabilities,
    mutation_lock: Arc<Mutex<()>>,
}

impl MemoryProvider {
    /// Creates a new isolated in-memory provider instance.
    pub fn new(id: ProviderId, display_name: impl Into<String>) -> DriveQuiltResult<Self> {
        let op = Operator::new(services::Memory::default())
            .map_err(|e| map_error(id.as_str(), "/", &e))?;
        let raw_cap = op.info().capability();
        let mut capabilities = map_capabilities(&raw_cap, true);
        capabilities.quota_reporting = false;
        capabilities.create_no_replace = true;
        capabilities.server_side_copy = false;
        // Implemented through verified streaming copy plus source deletion.
        capabilities.copy = true;
        capabilities.rename = true;

        Ok(Self {
            id,
            display_name: display_name.into(),
            op,
            capabilities,
            mutation_lock: Arc::new(Mutex::new(())),
        })
    }

    async fn copy_verified(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<TransferSummary> {
        let src_label = VirtualPath::from_parts(&self.id, from);
        let dst_label = VirtualPath::from_parts(&self.id, to);
        copy_between_providers(
            TransferEndpoint {
                provider: self,
                path: from,
                label: &src_label,
            },
            TransferEndpoint {
                provider: self,
                path: to,
                label: &dst_label,
            },
            &TransferOptions {
                overwrite,
                ..TransferOptions::default()
            },
            &CancellationToken::new(),
            None,
        )
        .await
    }
}

struct MemoryWriter {
    inner: OpenDalWriter,
    _mutation_guard: OwnedMutexGuard<()>,
}

#[async_trait]
impl StorageWriter for MemoryWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        self.inner.write_chunk(chunk).await
    }

    async fn finish(self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        Box::new(self.inner).finish().await
    }

    async fn abort(self: Box<Self>) -> DriveQuiltResult<()> {
        Box::new(self.inner).abort().await
    }
}

#[async_trait]
impl StorageProvider for MemoryProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::Memory,
            capabilities: self.capabilities,
            location: "memory://".to_owned(),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        ProviderHealth::Online
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        Ok(QuotaInfo::default())
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let dir_key = path.as_opendal_dir();
        let entries = self
            .op
            .list(&dir_key)
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;

        if !path.is_root() {
            let has_self_or_child = !entries.is_empty()
                || self
                    .op
                    .exists(&dir_key)
                    .await
                    .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
            if !has_self_or_child {
                if self
                    .op
                    .exists(path.as_str())
                    .await
                    .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
                {
                    return Err(DriveQuiltError::NotADirectory {
                        path: path.to_string(),
                    });
                }
                return Err(DriveQuiltError::NotFound {
                    path: path.to_string(),
                });
            }
        }

        let mut results = Vec::new();
        for entry in entries {
            let raw_path = entry.path().trim_matches('/');
            if raw_path == path.as_str() {
                continue;
            }
            let Ok(child_path) = ProviderPath::parse(raw_path) else {
                continue;
            };
            if child_path.is_root() {
                continue;
            }
            results.push(map_metadata(&child_path, entry.metadata()));
        }
        results.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(results)
    }

    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata> {
        if path.is_root() {
            let meta = self
                .op
                .stat("/")
                .await
                .map_err(|e| map_error(self.id.as_str(), "/", &e))?;
            return Ok(map_metadata(path, &meta));
        }

        match self.op.stat(path.as_str()).await {
            Ok(meta) => Ok(map_metadata(path, &meta)),
            Err(err) if err.kind() == opendal::ErrorKind::NotFound => {
                let dir_key = path.as_opendal_dir();
                match self.op.stat(&dir_key).await {
                    Ok(meta) => Ok(map_metadata(path, &meta)),
                    Err(dir_err) if dir_err.kind() == opendal::ErrorKind::NotFound => {
                        // In prefix-based stores (like OpenDAL Memory / S3), intermediate parent
                        // directories exist virtually whenever any child key shares the prefix.
                        let children = self
                            .op
                            .list(&dir_key)
                            .await
                            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
                        let has_child = children
                            .iter()
                            .any(|e| e.path().trim_matches('/') != path.as_str());
                        if has_child {
                            Ok(EntryMetadata {
                                name: path
                                    .file_name()
                                    .map_or_else(|| "/".to_owned(), ToOwned::to_owned),
                                path: path.clone(),
                                kind: drivequilt_core::EntryKind::Directory,
                                size_bytes: None,
                                modified_at: None,
                                content_type: None,
                                etag: None,
                                checksum: None,
                                file_id: None,
                                dir_id: None,
                            })
                        } else {
                            Err(DriveQuiltError::NotFound {
                                path: path.to_string(),
                            })
                        }
                    }
                    Err(dir_err) => Err(map_error(self.id.as_str(), path.as_str(), &dir_err)),
                }
            }
            Err(err) => Err(map_error(self.id.as_str(), path.as_str(), &err)),
        }
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        if path.is_root() {
            return Ok(true);
        }
        if self
            .op
            .exists(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
        {
            return Ok(true);
        }
        if self
            .op
            .exists(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
        {
            return Ok(true);
        }
        let children = self
            .op
            .list(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        Ok(children
            .iter()
            .any(|e| e.path().trim_matches('/') != path.as_str()))
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if path.is_root() {
            return Ok(());
        }
        let _guard = self.mutation_lock.lock().await;
        self.op
            .create_dir(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        let meta = self.stat(path).await?;
        if meta.kind == drivequilt_core::EntryKind::Directory {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        opendal_read_stream(&self.op, self.id.as_str(), path, range).await
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        opendal_read_range(&self.op, self.id.as_str(), path, range).await
    }

    async fn open_writer(
        &self,
        path: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<Box<dyn StorageWriter>> {
        let guard = self.mutation_lock.clone().lock_owned().await;
        if path.is_root() {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        if self
            .op
            .exists(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
        {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        if overwrite != OverwritePolicy::Overwrite
            && self
                .op
                .exists(path.as_str())
                .await
                .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
        {
            return Err(DriveQuiltError::AlreadyExists {
                path: path.to_string(),
            });
        }
        let writer = self
            .op
            .writer(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        Ok(Box::new(MemoryWriter {
            inner: OpenDalWriter {
                writer,
                provider_id: self.id.to_string(),
                path: path.clone(),
            },
            _mutation_guard: guard,
        }))
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let _guard = self.mutation_lock.lock().await;
        if path.is_root() {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        let meta = self.stat(path).await?;
        if meta.kind == drivequilt_core::EntryKind::Directory {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        self.op
            .delete(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn delete_empty_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let _guard = self.mutation_lock.lock().await;
        if path.is_root() {
            return Err(DriveQuiltError::PermissionDenied {
                path: path.to_string(),
            });
        }
        let meta = self.stat(path).await?;
        if meta.kind != drivequilt_core::EntryKind::Directory {
            return Err(DriveQuiltError::NotADirectory {
                path: path.to_string(),
            });
        }
        let children = self.list(path).await?;
        if !children.is_empty() {
            return Err(DriveQuiltError::DirectoryNotEmpty {
                path: path.to_string(),
            });
        }
        self.op
            .delete(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        let source = self.stat(from).await?;
        if from == to {
            return match overwrite {
                OverwritePolicy::Fail => Err(DriveQuiltError::AlreadyExists {
                    path: to.to_string(),
                }),
                OverwritePolicy::Skip | OverwritePolicy::Overwrite => Ok(source),
            };
        }
        self.copy_verified(from, to, overwrite).await?;
        self.stat(to).await
    }

    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        let _guard = self.mutation_lock.lock().await;
        if from == to {
            self.stat(from).await?;
            return Ok(());
        }
        let source = self.stat(from).await?;
        if source.kind == drivequilt_core::EntryKind::Directory {
            return Err(DriveQuiltError::IsADirectory {
                path: from.to_string(),
            });
        }
        if self.exists(to).await? {
            match overwrite {
                OverwritePolicy::Fail => {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: to.to_string(),
                    });
                }
                OverwritePolicy::Skip => return Ok(()),
                OverwritePolicy::Overwrite => {}
            }
        }
        let source_bytes = self
            .op
            .read(from.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), from.as_str(), &e))?
            .to_bytes();
        self.op
            .write(to.as_str(), source_bytes.clone())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))?;
        let destination_bytes = self
            .op
            .read(to.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))?
            .to_bytes();
        if destination_bytes != source_bytes {
            return Err(DriveQuiltError::IntegrityMismatch {
                path: to.to_string(),
                expected: blake3::hash(&source_bytes).to_hex().to_string(),
                actual: blake3::hash(&destination_bytes).to_hex().to_string(),
            });
        }
        self.op
            .delete(from.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), from.as_str(), &e))
    }
}
