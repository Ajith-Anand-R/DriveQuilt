//! Local filesystem provider backed by Apache `OpenDAL` (`services-fs`).

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, OverwritePolicy,
    ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind,
    ProviderPath, QuotaInfo,
};
use opendal::{Operator, services};

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

mod writer;

/// Internal staging subdirectory created inside a local storage root for atomic writes.
const ATOMIC_STAGE_DIR: &str = ".drivequilt-stage";

/// Local filesystem storage provider rooted inside a validated directory.
///
/// Guarantees:
/// - All paths are constrained inside `canonical_root`.
/// - Symbolic links resolving outside `canonical_root` are rejected.
/// - Windows reserved device names and trailing dots/spaces are rejected on Windows.
/// - Writes stage through a sibling atomic directory (via `OpenDAL`) so incomplete
///   uploads never corrupt or partially overwrite committed destination files.
#[derive(Debug, Clone)]
pub struct LocalFsProvider {
    id: ProviderId,
    display_name: String,
    configured_root: PathBuf,
    canonical_root: PathBuf,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl LocalFsProvider {
    /// Creates a new local filesystem provider rooted at `root`.
    ///
    /// Returns [`DriveQuiltError::ProviderUnavailable`] if `root` does not exist or is not a directory.
    pub fn new(
        id: ProviderId,
        display_name: impl Into<String>,
        root: impl Into<PathBuf>,
    ) -> DriveQuiltResult<Self> {
        let configured_root = root.into();
        let meta = std::fs::symlink_metadata(&configured_root).map_err(|err| {
            DriveQuiltError::ProviderUnavailable {
                provider: id.to_string(),
                reason: format!("cannot access root '{}': {err}", configured_root.display()),
            }
        })?;
        if !meta.is_dir() && !meta.file_type().is_symlink() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "local provider root '{}' is not a directory",
                    configured_root.display()
                ),
            });
        }
        let canonical_root = std::fs::canonicalize(&configured_root).map_err(|err| {
            DriveQuiltError::ProviderUnavailable {
                provider: id.to_string(),
                reason: format!(
                    "cannot canonicalize root '{}': {err}",
                    configured_root.display()
                ),
            }
        })?;
        if !canonical_root.is_dir() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "local provider root '{}' is not a directory",
                    canonical_root.display()
                ),
            });
        }

        let stage_dir = canonical_root.join(ATOMIC_STAGE_DIR);
        let builder = services::Fs::default()
            .root(&canonical_root.to_string_lossy())
            .atomic_write_dir(&stage_dir.to_string_lossy());
        let op = Operator::new(builder).map_err(|err| map_error(id.as_str(), "/", &err))?;

        let raw_cap = op.info().capability();
        let mut capabilities = map_capabilities(&raw_cap, true);
        // Real OS volume capacity reported via `fs4` (zero unsafe code in DriveQuilt).
        capabilities.quota_reporting = true;
        capabilities.create_no_replace = true;
        capabilities.server_side_copy = false;

        Ok(Self {
            id,
            display_name: display_name.into(),
            configured_root,
            canonical_root,
            op,
            capabilities,
        })
    }

    /// Returns the canonicalized OS root directory path.
    #[must_use]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }

    /// Validates that `path` stays strictly inside `canonical_root` and rejects symlinks
    /// pointing outside the root boundary.
    fn resolve_and_guard(&self, path: &ProviderPath) -> DriveQuiltResult<PathBuf> {
        #[cfg(windows)]
        path.ensure_windows_safe()?;

        let mut candidate = self.canonical_root.clone();
        for seg in path.segments() {
            if seg == ATOMIC_STAGE_DIR {
                return Err(DriveQuiltError::PermissionDenied {
                    path: path.to_string(),
                });
            }
            candidate.push(seg);
        }

        // Walk existing prefixes to catch symlinks escaping the configured root.
        let mut walked = self.canonical_root.clone();
        for seg in path.segments() {
            walked.push(seg);
            match std::fs::symlink_metadata(&walked) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        let resolved = std::fs::canonicalize(&walked).map_err(|_| {
                            DriveQuiltError::PathEscape {
                                provider: self.id.to_string(),
                                reason: format!("broken or unresolvable symlink at '{path}'"),
                            }
                        })?;
                        if !resolved.starts_with(&self.canonical_root) {
                            return Err(DriveQuiltError::PathEscape {
                                provider: self.id.to_string(),
                                reason: format!(
                                    "symlink '{path}' resolves outside configured root"
                                ),
                            });
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                Err(err) => {
                    return Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err));
                }
            }
        }

        // Confirm lexical components never escape root.
        let rel = candidate.strip_prefix(&self.canonical_root).map_err(|_| {
            DriveQuiltError::PathEscape {
                provider: self.id.to_string(),
                reason: "resolved path escaped root prefix".to_owned(),
            }
        })?;
        if rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(DriveQuiltError::PathEscape {
                provider: self.id.to_string(),
                reason: "resolved path contained forbidden component".to_owned(),
            });
        }

        Ok(candidate)
    }

    fn ensure_parent_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if let Some(parent) = path.parent()
            && !parent.is_root()
        {
            let parent_os = self.resolve_and_guard(&parent)?;
            std::fs::create_dir_all(&parent_os)
                .map_err(|err| DriveQuiltError::io(format!("{}:{parent}", self.id), &err))?;
        }
        Ok(())
    }

    fn map_io_exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        let os_path = self.resolve_and_guard(path)?;
        match std::fs::symlink_metadata(&os_path) {
            Ok(_) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err)),
        }
    }

    fn check_staging_dir(&self) -> DriveQuiltResult<()> {
        let stage_dir = self.canonical_root.join(ATOMIC_STAGE_DIR);
        if !stage_dir.exists() {
            std::fs::create_dir_all(&stage_dir)
                .map_err(|err| DriveQuiltError::io(format!("{}:stage_dir", self.id), &err))?;
        }
        let meta = std::fs::symlink_metadata(&stage_dir)
            .map_err(|error| DriveQuiltError::io("inspect local staging directory", &error))?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(DriveQuiltError::PathEscape {
                provider: self.id.to_string(),
                reason: "local staging must be an ordinary directory inside the storage root"
                    .to_owned(),
            });
        }
        let canonical = std::fs::canonicalize(&stage_dir)
            .map_err(|error| DriveQuiltError::io("resolve local staging directory", &error))?;
        if !canonical.starts_with(&self.canonical_root) {
            return Err(DriveQuiltError::PathEscape {
                provider: self.id.to_string(),
                reason: "local staging directory is outside the storage root".to_owned(),
            });
        }
        Ok(())
    }
}

#[async_trait]
impl StorageProvider for LocalFsProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::LocalFs,
            capabilities: self.capabilities,
            location: self.configured_root.to_string_lossy().into_owned(),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    fn native_local_root(&self) -> Option<&Path> {
        Some(&self.canonical_root)
    }

    async fn health(&self) -> ProviderHealth {
        let root = self.canonical_root.clone();
        match tokio::task::spawn_blocking(move || std::fs::metadata(&root)).await {
            Ok(Ok(meta)) if meta.is_dir() => ProviderHealth::Online,
            Ok(Ok(_)) => ProviderHealth::Unavailable {
                reason: "configured root is no longer a directory".to_owned(),
            },
            Ok(Err(err)) => ProviderHealth::Offline {
                reason: err.to_string(),
            },
            Err(err) => ProviderHealth::Unavailable {
                reason: format!("health check task failed: {err}"),
            },
        }
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        let root = self.canonical_root.clone();
        let provider = self.id.to_string();
        let stats = tokio::task::spawn_blocking(move || fs4::statvfs(&root))
            .await
            .map_err(|err| DriveQuiltError::ProviderUnavailable {
                provider: provider.clone(),
                reason: format!("quota check task failed: {err}"),
            })?
            .map_err(|err| DriveQuiltError::io(format!("{provider}:quota"), &err))?;

        let total = stats.total_space();
        let available = stats.available_space();
        let used = total.saturating_sub(available);

        Ok(QuotaInfo {
            total_bytes: Some(total),
            used_bytes: Some(used),
            available_bytes: Some(available),
            is_shared: false,
            status: drivequilt_core::QuotaStatus::Available,
            retrieved_at: Some(time::OffsetDateTime::now_utc()),
        })
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let os_path = self.resolve_and_guard(path)?;
        let provider_id = self.id.clone();
        let parent_rel = path.as_str().to_owned();
        let display_path = path.to_string();

        tokio::task::spawn_blocking(move || {
            match std::fs::symlink_metadata(&os_path) {
                Ok(meta) if !meta.is_dir() => {
                    return Err(DriveQuiltError::NotADirectory { path: display_path });
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return Err(DriveQuiltError::NotFound { path: display_path });
                }
                Err(err) => {
                    return Err(DriveQuiltError::io(
                        format!("{provider_id}:{display_path}"),
                        &err,
                    ));
                }
            }

            let native_entries =
                drivequilt_native_ops::list_dir_all(&os_path).map_err(|err| match err {
                    drivequilt_native_ops::NativeOpError::NotFound { .. } => {
                        DriveQuiltError::NotFound {
                            path: display_path.clone(),
                        }
                    }
                    drivequilt_native_ops::NativeOpError::AccessDenied { .. } => {
                        DriveQuiltError::PermissionDenied {
                            path: display_path.clone(),
                        }
                    }
                    other => {
                        DriveQuiltError::Internal(format!("{provider_id}:{display_path}: {other}"))
                    }
                })?;

            let mut results = Vec::with_capacity(native_entries.len());
            for ne in native_entries {
                if ne.name == ATOMIC_STAGE_DIR {
                    continue;
                }
                let child_raw = if parent_rel.is_empty() {
                    ne.name.clone()
                } else {
                    format!("{parent_rel}/{}", ne.name)
                };
                let Ok(child_path) = ProviderPath::parse(child_raw) else {
                    continue;
                };
                let (kind, size_bytes) = if ne.is_reparse {
                    (EntryKind::Symlink, None)
                } else {
                    match ne.kind {
                        drivequilt_native_ops::NativeEntryKind::Directory => {
                            (EntryKind::Directory, None)
                        }
                        drivequilt_native_ops::NativeEntryKind::File => {
                            (EntryKind::File, Some(ne.size_bytes))
                        }
                        drivequilt_native_ops::NativeEntryKind::Symlink => {
                            (EntryKind::Symlink, None)
                        }
                    }
                };
                let modified_at = ne.modified_ms.and_then(|ms| {
                    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok()
                });
                results.push(EntryMetadata {
                    name: ne.name,
                    path: child_path,
                    kind,
                    size_bytes,
                    modified_at,
                    content_type: None,
                    etag: None,
                    checksum: None,
                    file_id: None,
                    dir_id: None,
                });
            }

            results.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(results)
        })
        .await
        .map_err(|err| DriveQuiltError::Internal(format!("list task failed: {err}")))?
    }

    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata> {
        let os_path = self.resolve_and_guard(path)?;
        let os_meta = match std::fs::symlink_metadata(&os_path) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(DriveQuiltError::NotFound {
                    path: path.to_string(),
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(DriveQuiltError::PermissionDenied {
                    path: path.to_string(),
                });
            }
            Err(err) => return Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err)),
        };

        if os_meta.file_type().is_symlink() {
            let name = path
                .file_name()
                .map_or_else(|| "/".to_owned(), ToOwned::to_owned);
            return Ok(EntryMetadata {
                name,
                path: path.clone(),
                kind: EntryKind::Symlink,
                size_bytes: None,
                modified_at: None,
                content_type: None,
                etag: None,
                checksum: None,
                file_id: None,
                dir_id: None,
            });
        }

        let key = if os_meta.is_dir() {
            path.as_opendal_dir()
        } else {
            path.as_str().to_owned()
        };
        let meta = self
            .op
            .stat(&key)
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        Ok(map_metadata(path, &meta))
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        self.map_io_exists(path)
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if path.is_root() {
            return Ok(());
        }
        let _ = self.resolve_and_guard(path)?;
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
        let os_path = self.resolve_and_guard(path)?;
        match std::fs::symlink_metadata(&os_path) {
            Ok(meta) if meta.is_dir() => {
                return Err(DriveQuiltError::IsADirectory {
                    path: path.to_string(),
                });
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(DriveQuiltError::NotFound {
                    path: path.to_string(),
                });
            }
            Err(err) => return Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err)),
        }
        opendal_read_stream(&self.op, self.id.as_str(), path, range).await
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        let _ = self.resolve_and_guard(path)?;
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
        let os_path = self.resolve_and_guard(path)?;
        match std::fs::symlink_metadata(&os_path) {
            Ok(meta) => {
                if meta.is_dir() {
                    return Err(DriveQuiltError::IsADirectory {
                        path: path.to_string(),
                    });
                }
                if overwrite != OverwritePolicy::Overwrite {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: path.to_string(),
                    });
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(DriveQuiltError::io(
                    "inspect local write destination",
                    &error,
                ));
            }
        }
        self.ensure_parent_dir(path)?;
        self.check_staging_dir()?;

        let writer_path = if overwrite == OverwritePolicy::Overwrite {
            path.clone()
        } else {
            ProviderPath::parse(format!("{ATOMIC_STAGE_DIR}/{}.part", uuid::Uuid::now_v7()))?
        };
        let writer = self
            .op
            .writer(writer_path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        let inner = OpenDalWriter {
            writer,
            provider_id: self.id.to_string(),
            path: writer_path.clone(),
        };
        if overwrite == OverwritePolicy::Overwrite {
            Ok(Box::new(inner))
        } else {
            Ok(Box::new(writer::NoReplaceWriter::new(
                inner,
                self.clone(),
                path.clone(),
                self.canonical_root.join(writer_path.as_str()),
            )))
        }
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if path.is_root() {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        let os_path = self.resolve_and_guard(path)?;
        let meta = match std::fs::symlink_metadata(&os_path) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(DriveQuiltError::NotFound {
                    path: path.to_string(),
                });
            }
            Err(err) => return Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err)),
        };
        if meta.is_dir() {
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
        let os_path = self.resolve_and_guard(path)?;
        let meta = match std::fs::symlink_metadata(&os_path) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(DriveQuiltError::NotFound {
                    path: path.to_string(),
                });
            }
            Err(err) => return Err(DriveQuiltError::io(format!("{}:{path}", self.id), &err)),
        };
        if !meta.is_dir() {
            return Err(DriveQuiltError::NotADirectory {
                path: path.to_string(),
            });
        }
        let mut iter = std::fs::read_dir(&os_path)
            .map_err(|err| DriveQuiltError::io(format!("{}:{path}", self.id), &err))?;
        if iter.next().is_some() {
            return Err(DriveQuiltError::DirectoryNotEmpty {
                path: path.to_string(),
            });
        }
        std::fs::remove_dir(&os_path)
            .map_err(|err| DriveQuiltError::io(format!("{}:{path}", self.id), &err))
    }

    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        let _ = self.resolve_and_guard(from)?;
        let to_os = self.resolve_and_guard(to)?;
        if !self.map_io_exists(from)? {
            return Err(DriveQuiltError::NotFound {
                path: from.to_string(),
            });
        }
        if std::fs::symlink_metadata(&to_os).is_ok() {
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
        self.ensure_parent_dir(to)?;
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
        let _ = self.resolve_and_guard(from)?;
        let to_os = self.resolve_and_guard(to)?;
        if !self.map_io_exists(from)? {
            return Err(DriveQuiltError::NotFound {
                path: from.to_string(),
            });
        }
        if std::fs::symlink_metadata(&to_os).is_ok() {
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
        self.ensure_parent_dir(to)?;
        self.op
            .rename(from.as_str(), to.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))
    }
}
