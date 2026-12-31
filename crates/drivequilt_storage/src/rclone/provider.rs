//! [`StorageProvider`] implementation backed by the supervised loopback `rclone rcd` daemon.
//!
//! Enables `DriveQuilt` to mount, browse, stream, transfer, sync, and verify across
//! **all 70+ `rclone` backends** (Google Drive, Mega, pCloud, Proton Drive, Box,
//! Koofr, Jottacloud, Yandex, Azure Blob, GCS, S3, B2, SFTP, `WebDAV`, etc.) with:
//! - zero `unsafe` Rust
//! - zero plaintext config files on disk (`--config NUL|/dev/null`)
//! - honest capability reporting via `operations/fsinfo`
//! - streaming range reads via loopback `--rc-serve`
//! - bounded-memory uploads via staged temp file + `operations/copyfile`

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    Checksum, ChecksumAlgorithm, DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata,
    FileId, OverwritePolicy, ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId,
    ProviderKind, ProviderPath, QuotaInfo, QuotaStatus,
};
use secrecy::SecretString;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::AsyncWriteExt;

use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};
use crate::rclone::rc::{RcloneDaemon, RcloneFsInfo, RcloneListItem, sanitize_remote_name};

/// Runtime configuration passed to [`RcloneStorageProvider::new`].
#[derive(Clone)]
pub struct RcloneProviderConfigRuntime {
    /// Stable `DriveQuilt` provider slug.
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// `rclone` backend type (e.g., `mega`, `pcloud`, `protondrive`, `drive`, `s3`, `local`).
    pub backend: String,
    /// Remote root prefix inside the backend.
    pub root: String,
    /// Non-secret backend parameters.
    pub public_options: BTreeMap<String, String>,
    /// Secret backend parameters loaded from OS keyring (never logged or written to disk).
    pub secret_options: BTreeMap<String, SecretString>,
    /// If `true`, requests `rclone` to obscure plaintext password fields in memory.
    pub obscure_passwords: bool,
}

/// Lazy, thread-safe handle that spawns a single shared `rclone rcd` subprocess
/// on first async use across all [`RcloneStorageProvider`] instances.
#[derive(Clone)]
pub struct SharedRcloneDaemon {
    explicit_binary: Option<PathBuf>,
    cell: Arc<tokio::sync::OnceCell<RcloneDaemon>>,
}

impl SharedRcloneDaemon {
    /// Creates a lazy shared daemon handle without spawning a subprocess yet.
    #[must_use]
    pub fn new(explicit_binary: Option<PathBuf>) -> Self {
        Self {
            explicit_binary,
            cell: Arc::new(tokio::sync::OnceCell::new()),
        }
    }

    /// Returns the running [`RcloneDaemon`], spawning it on first access.
    pub async fn get_or_start(&self) -> DriveQuiltResult<RcloneDaemon> {
        let bin = self.explicit_binary.clone();
        self.cell
            .get_or_try_init(|| async move { RcloneDaemon::start(bin.as_deref()).await })
            .await
            .cloned()
    }

    /// Gracefully shuts down the daemon if it was started.
    pub async fn shutdown(&self) {
        if let Some(daemon) = self.cell.get() {
            daemon.shutdown().await;
        }
    }
}

/// [`StorageProvider`] adapter delegating to a shared supervised [`RcloneDaemon`].
pub struct RcloneStorageProvider {
    id: ProviderId,
    display_name: String,
    backend: String,
    remote_name: String,
    root: String,
    daemon: SharedRcloneDaemon,
    capabilities: RwLock<ProviderCapabilities>,
    init_config: RcloneProviderConfigRuntime,
    configured: tokio::sync::OnceCell<()>,
}

impl RcloneStorageProvider {
    /// Creates a lazy-initializing [`RcloneStorageProvider`] sharing a running `daemon`.
    #[must_use]
    pub fn new(config: RcloneProviderConfigRuntime, daemon: RcloneDaemon) -> Self {
        let cell = Arc::new(tokio::sync::OnceCell::new());
        let _ = cell.set(daemon);
        Self::with_shared_daemon(
            config,
            SharedRcloneDaemon {
                explicit_binary: None,
                cell,
            },
        )
    }

    /// Creates a lazy-initializing [`RcloneStorageProvider`] sharing a lazy [`SharedRcloneDaemon`].
    #[must_use]
    pub fn with_shared_daemon(
        config: RcloneProviderConfigRuntime,
        daemon: SharedRcloneDaemon,
    ) -> Self {
        let remote_name = sanitize_remote_name(config.id.as_str());
        let root = config.root.trim().trim_matches('/').to_owned();
        Self {
            id: config.id.clone(),
            display_name: config.display_name.clone(),
            backend: config.backend.clone(),
            remote_name,
            root,
            daemon,
            capabilities: RwLock::new(default_rclone_capabilities()),
            init_config: config,
            configured: tokio::sync::OnceCell::new(),
        }
    }

    /// Returns the shared [`RcloneDaemon`] handle, starting it if needed.
    pub async fn daemon(&self) -> DriveQuiltResult<RcloneDaemon> {
        self.daemon.get_or_start().await
    }

    /// Returns the `rclone` backend type name (e.g., `mega`, `pcloud`, `local`).
    #[must_use]
    pub fn backend(&self) -> &str {
        &self.backend
    }

    /// Returns the full `rclone` remote specification (`dq_<id>:<root>`).
    #[must_use]
    pub fn fs_spec(&self) -> String {
        if self.root.is_empty() {
            format!("{}:", self.remote_name)
        } else {
            format!("{}:{}", self.remote_name, self.root)
        }
    }

    /// Ensures the daemon is running, the in-memory remote is registered, and capabilities are refreshed.
    pub async fn ensure_configured(&self) -> DriveQuiltResult<RcloneDaemon> {
        let daemon = self.daemon.get_or_start().await?;
        self.configured
            .get_or_try_init(|| async {
                daemon
                    .configure_remote(
                        &self.remote_name,
                        &self.backend,
                        &self.init_config.public_options,
                        &self.init_config.secret_options,
                        self.init_config.obscure_passwords,
                    )
                    .await?;
                if let Ok(info) = daemon.fs_info(&self.fs_spec()).await {
                    let mapped = map_fs_info_capabilities(&info);
                    if let Ok(mut guard) = self.capabilities.write() {
                        *guard = mapped;
                    }
                }
                Ok::<(), DriveQuiltError>(())
            })
            .await?;
        Ok(daemon)
    }

    fn remote_rel(path: &ProviderPath) -> String {
        path.as_str().trim_matches('/').to_owned()
    }

    fn build_entry(&self, path: &ProviderPath, item: &RcloneListItem) -> EntryMetadata {
        let _ = self;
        let kind = if item.is_dir {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        let size_bytes = if item.is_dir || item.size < 0 {
            None
        } else {
            u64::try_from(item.size).ok()
        };
        let modified_at = if item.mod_time.is_empty() {
            None
        } else {
            OffsetDateTime::parse(&item.mod_time, &Rfc3339).ok()
        };
        let checksum = pick_best_checksum(&item.hashes);
        let file_id = if !item.id.is_empty() {
            FileId::new(item.id.clone()).ok()
        } else if !item.orig_id.is_empty() {
            FileId::new(item.orig_id.clone()).ok()
        } else {
            None
        };
        let name = if item.name.is_empty() {
            path.file_name()
                .map_or_else(|| "/".to_owned(), ToOwned::to_owned)
        } else {
            item.name.clone()
        };

        EntryMetadata {
            name,
            path: path.clone(),
            kind,
            size_bytes,
            modified_at,
            content_type: (!item.mime_type.is_empty()).then(|| item.mime_type.clone()),
            etag: None,
            checksum,
            file_id,
            dir_id: None,
        }
    }
}

#[async_trait]
impl StorageProvider for RcloneStorageProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let loc = if self.root.is_empty() {
            format!("rclone://{}", self.backend)
        } else {
            format!("rclone://{}/{}", self.backend, self.root)
        };
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::Rclone,
            capabilities: self.capabilities(),
            location: loc,
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
            .read()
            .map_or_else(|_| default_rclone_capabilities(), |g| *g)
    }

    async fn health(&self) -> ProviderHealth {
        let daemon = match self.ensure_configured().await {
            Ok(d) => d,
            Err(err) => {
                return ProviderHealth::Unavailable {
                    reason: err.to_string(),
                };
            }
        };
        match daemon.fs_info(&self.fs_spec()).await {
            Ok(_) => ProviderHealth::Online,
            Err(DriveQuiltError::PermissionDenied { .. }) => ProviderHealth::NeedsReauth,
            Err(err) => ProviderHealth::Offline {
                reason: err.to_string(),
            },
        }
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        let daemon = self.ensure_configured().await?;
        let now = Some(OffsetDateTime::now_utc());
        match daemon.about(&self.fs_spec()).await {
            Ok(about) => {
                let total_bytes = about.total.and_then(|v| u64::try_from(v).ok());
                let used_bytes = about.used.and_then(|v| u64::try_from(v).ok());
                let available_bytes =
                    about.free.and_then(|v| u64::try_from(v).ok()).or_else(|| {
                        match (total_bytes, used_bytes) {
                            (Some(t), Some(u)) => Some(t.saturating_sub(u)),
                            _ => None,
                        }
                    });
                let status = if total_bytes.is_some() {
                    QuotaStatus::Available
                } else {
                    QuotaStatus::Unknown
                };
                Ok(QuotaInfo {
                    total_bytes,
                    used_bytes,
                    available_bytes,
                    is_shared: false,
                    status,
                    retrieved_at: now,
                })
            }
            Err(DriveQuiltError::UnsupportedOperation { .. }) => Ok(QuotaInfo {
                status: QuotaStatus::Unknown,
                retrieved_at: now,
                ..QuotaInfo::default()
            }),
            Err(err) => Err(err),
        }
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        let items = daemon.list(&self.fs_spec(), &rel, false, true).await?;
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let child_rel = if rel.is_empty() {
                item.name.clone()
            } else {
                format!("{rel}/{}", item.name)
            };
            let child_path = ProviderPath::parse(&child_rel)?;
            out.push(self.build_entry(&child_path, &item));
        }
        Ok(out)
    }

    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        let Some(item) = daemon.stat(&self.fs_spec(), &rel, true).await? else {
            return Err(DriveQuiltError::NotFound {
                path: path.to_string(),
            });
        };
        Ok(self.build_entry(path, &item))
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        match daemon.stat(&self.fs_spec(), &rel, false).await {
            Ok(Some(_)) => Ok(true),
            Ok(None) | Err(DriveQuiltError::NotFound { .. }) => Ok(false),
            Err(err) => Err(err),
        }
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        daemon.mkdir(&self.fs_spec(), &rel).await
    }

    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        daemon.read_stream(&self.fs_spec(), &rel, range).await
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        daemon.read_range(&self.fs_spec(), &rel, range).await
    }

    async fn open_writer(
        &self,
        path: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<Box<dyn StorageWriter>> {
        let daemon = self.ensure_configured().await?;
        if overwrite == OverwritePolicy::Fail && self.exists(path).await? {
            return Err(DriveQuiltError::AlreadyExists {
                path: path.to_string(),
            });
        }
        let skip_if_exists = if overwrite == OverwritePolicy::Skip {
            daemon
                .stat(&self.fs_spec(), &Self::remote_rel(path), true)
                .await?
                .map(|item| self.build_entry(path, &item))
        } else {
            None
        };

        let staging_dir = std::env::temp_dir().join("drivequilt-rclone-stage");
        tokio::fs::create_dir_all(&staging_dir)
            .await
            .map_err(|err| DriveQuiltError::io("create rclone staging dir", &err))?;
        let stage_name = format!("upload-{}.tmp", uuid::Uuid::now_v7());
        let stage_path = staging_dir.join(&stage_name);
        let file = tokio::fs::File::create(&stage_path)
            .await
            .map_err(|err| DriveQuiltError::io("create rclone staging file", &err))?;

        Ok(Box::new(RcloneStagedWriter {
            daemon,
            fs_spec: self.fs_spec(),
            target_path: path.clone(),
            overwrite,
            skip_existing: skip_if_exists,
            stage_dir: staging_dir,
            stage_name,
            stage_path,
            file: Some(file),
        }))
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        daemon.delete_file(&self.fs_spec(), &rel).await
    }

    async fn delete_empty_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let daemon = self.ensure_configured().await?;
        let rel = Self::remote_rel(path);
        let children = daemon.list(&self.fs_spec(), &rel, false, false).await?;
        if !children.is_empty() {
            return Err(DriveQuiltError::DirectoryNotEmpty {
                path: path.to_string(),
            });
        }
        daemon.rmdir(&self.fs_spec(), &rel).await
    }

    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        let daemon = self.ensure_configured().await?;
        match overwrite {
            OverwritePolicy::Fail => {
                if self.exists(to).await? {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: to.to_string(),
                    });
                }
            }
            OverwritePolicy::Skip => {
                if let Some(item) = daemon
                    .stat(&self.fs_spec(), &Self::remote_rel(to), true)
                    .await?
                {
                    return Ok(self.build_entry(to, &item));
                }
            }
            OverwritePolicy::Overwrite => {}
        }
        let fs_spec = self.fs_spec();
        daemon
            .copy_file(
                &fs_spec,
                &Self::remote_rel(from),
                &fs_spec,
                &Self::remote_rel(to),
            )
            .await?;
        self.stat(to).await
    }

    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        let daemon = self.ensure_configured().await?;
        match overwrite {
            OverwritePolicy::Fail => {
                if self.exists(to).await? {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: to.to_string(),
                    });
                }
            }
            OverwritePolicy::Skip => {
                if self.exists(to).await? {
                    return Ok(());
                }
            }
            OverwritePolicy::Overwrite => {}
        }
        let fs_spec = self.fs_spec();
        daemon
            .move_file(
                &fs_spec,
                &Self::remote_rel(from),
                &fs_spec,
                &Self::remote_rel(to),
            )
            .await
    }
}

struct RcloneStagedWriter {
    daemon: RcloneDaemon,
    fs_spec: String,
    target_path: ProviderPath,
    overwrite: OverwritePolicy,
    skip_existing: Option<EntryMetadata>,
    stage_dir: PathBuf,
    stage_name: String,
    stage_path: PathBuf,
    file: Option<tokio::fs::File>,
}

impl RcloneStagedWriter {
    async fn cleanup(&self) {
        if let Err(err) = tokio::fs::remove_file(&self.stage_path).await
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(
                path = %self.stage_path.display(),
                error = %err,
                "failed to remove temporary rclone upload stage file"
            );
        }
    }
}

#[async_trait]
impl StorageWriter for RcloneStagedWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        if self.skip_existing.is_some() {
            return Ok(());
        }
        let Some(ref mut file) = self.file else {
            return Err(DriveQuiltError::Internal(
                "rclone writer already finalized".to_owned(),
            ));
        };
        file.write_all(&chunk)
            .await
            .map_err(|err| DriveQuiltError::io("write rclone staging chunk", &err))?;
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        if let Some(existing) = self.skip_existing.take() {
            drop(self.file.take());
            self.cleanup().await;
            return Ok(existing);
        }

        if let Some(mut file) = self.file.take() {
            file.flush()
                .await
                .map_err(|err| DriveQuiltError::io("flush rclone staging file", &err))?;
        }

        if self.overwrite == OverwritePolicy::Fail
            && self
                .daemon
                .stat(
                    &self.fs_spec,
                    self.target_path.as_str().trim_matches('/'),
                    false,
                )
                .await?
                .is_some()
        {
            self.cleanup().await;
            return Err(DriveQuiltError::AlreadyExists {
                path: self.target_path.to_string(),
            });
        }

        let src_fs = self.stage_dir.to_string_lossy().into_owned();
        let dst_remote = self.target_path.as_str().trim_matches('/');
        let copy_res = self
            .daemon
            .copy_file(&src_fs, &self.stage_name, &self.fs_spec, dst_remote)
            .await;
        self.cleanup().await;
        copy_res?;

        let Some(item) = self.daemon.stat(&self.fs_spec, dst_remote, true).await? else {
            return Err(DriveQuiltError::NotFound {
                path: self.target_path.to_string(),
            });
        };
        let size_bytes = if item.is_dir || item.size < 0 {
            None
        } else {
            u64::try_from(item.size).ok()
        };
        let modified_at = if item.mod_time.is_empty() {
            None
        } else {
            OffsetDateTime::parse(&item.mod_time, &Rfc3339).ok()
        };
        Ok(EntryMetadata {
            name: if item.name.is_empty() {
                self.target_path
                    .file_name()
                    .map_or_else(|| "/".to_owned(), ToOwned::to_owned)
            } else {
                item.name
            },
            path: self.target_path,
            kind: EntryKind::File,
            size_bytes,
            modified_at,
            content_type: (!item.mime_type.is_empty()).then_some(item.mime_type),
            etag: None,
            checksum: pick_best_checksum(&item.hashes),
            file_id: (!item.id.is_empty())
                .then(|| FileId::new(item.id))
                .and_then(Result::ok),
            dir_id: None,
        })
    }

    async fn abort(mut self: Box<Self>) -> DriveQuiltResult<()> {
        drop(self.file.take());
        self.cleanup().await;
        Ok(())
    }
}

fn default_rclone_capabilities() -> ProviderCapabilities {
    ProviderCapabilities {
        read: true,
        write: true,
        create_no_replace: false,
        list: true,
        stat: true,
        create_dir: true,
        delete: true,
        copy: true,
        rename: true,
        range_read: true,
        resumable_upload: false,
        multipart_upload: false,
        server_side_copy: false,
        file_versioning: false,
        trash_recovery: false,
        change_notifications: false,
        auth_refresh: false,
        quota_reporting: false,
        stable_file_ids: false,
    }
}

fn map_fs_info_capabilities(info: &RcloneFsInfo) -> ProviderCapabilities {
    ProviderCapabilities {
        read: true,
        write: true,
        create_no_replace: false,
        list: true,
        stat: true,
        create_dir: true,
        delete: true,
        copy: true,
        rename: true,
        range_read: true,
        resumable_upload: info.feature("OpenWriterAt"),
        multipart_upload: info.feature("PutStream"),
        server_side_copy: info.feature("Copy") || info.feature("ServerSideAcrossConfigs"),
        file_versioning: info.feature("MetadataInfo"),
        trash_recovery: info.feature("CleanUp"),
        change_notifications: info.feature("ChangeNotify"),
        auth_refresh: false,
        quota_reporting: info.feature("About"),
        stable_file_ids: info.feature("DuplicateFiles"),
    }
}

fn pick_best_checksum(hashes: &BTreeMap<String, String>) -> Option<Checksum> {
    if let Some(v) = hashes.get("sha256").or_else(|| hashes.get("SHA-256")) {
        return Some(Checksum::new(ChecksumAlgorithm::Sha256, v));
    }
    if let Some(v) = hashes.get("sha1").or_else(|| hashes.get("SHA-1")) {
        return Some(Checksum::new(ChecksumAlgorithm::Sha1, v));
    }
    if let Some(v) = hashes.get("md5").or_else(|| hashes.get("MD5")) {
        return Some(Checksum::new(ChecksumAlgorithm::Md5, v));
    }
    None
}
