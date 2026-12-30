//! Deterministic in-memory storage provider backed by Apache `OpenDAL` (`services-memory`).

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryMetadata, OverwritePolicy, ProviderCapabilities,
    ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind, ProviderPath, QuotaInfo,
};
use opendal::{Operator, services};

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Deterministic in-memory provider suitable for automated tests and scratch workspaces.
#[derive(Debug, Clone)]
pub struct MemoryProvider {
    id: ProviderId,
    display_name: String,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl MemoryProvider {
    /// Creates a new isolated in-memory provider instance.
    pub fn new(id: ProviderId, display_name: impl Into<String>) -> DriveQuiltResult<Self> {
        let op = Operator::new(services::Memory::default())
            .map_err(|e| map_error(id.as_str(), "/", &e))?;
        let raw_cap = op.info().capability();
        let mut capabilities = map_capabilities(&raw_cap, true);
        capabilities.quota_reporting = false;
        capabilities.server_side_copy = false;

        Ok(Self {
            id,
            display_name: display_name.into(),
            op,
            capabilities,
        })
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
        if overwrite == OverwritePolicy::Fail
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
        Ok(Box::new(OpenDalWriter {
            writer,
            provider_id: self.id.to_string(),
            path: path.clone(),
        }))
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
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
        let _ = self.stat(from).await?;
        if self.exists(to).await? {
            match overwrite {
                OverwritePolicy::Fail => {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: to.to_string(),
                    });
                }
                OverwritePolicy::Skip => return self.stat(to).await,
                OverwritePolicy::Overwrite => {}
            }
        }
        let meta = self
            .op
            .copy(from.as_str(), to.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))?;
        Ok(map_metadata(to, &meta))
    }

    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        let _ = self.stat(from).await?;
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
        self.op
            .rename(from.as_str(), to.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))
    }
}
