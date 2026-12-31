//! `SFTP` storage provider backed by Apache `OpenDAL` (`services-sftp`).
//!
//! Host-key verification defaults to [`SftpHostKeyPolicy::Strict`] (verifies against
//! OpenSSH `known_hosts` files). Weakening verification to [`SftpHostKeyPolicy::Add`]
//! or [`SftpHostKeyPolicy::Accept`] requires an explicit caller opt-in.

use std::fmt;
use std::ops::Range;
use std::path::PathBuf;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, OverwritePolicy,
    ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind,
    ProviderPath, QuotaInfo, QuotaStatus,
};
use opendal::{Operator, services};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Explicit SSH host-key verification policy passed to `OpenDAL`'s `SFTP` backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpHostKeyPolicy {
    /// Reject any host key not already verified in OpenSSH `known_hosts` (recommended default).
    #[default]
    Strict,
    /// Trust-on-first-use: accept and record unknown host keys, reject changed keys.
    Add,
    /// Accept any host key without reading or writing `known_hosts` (**insecure; testing only**).
    Accept,
}

impl SftpHostKeyPolicy {
    /// Returns the `OpenDAL` `known_hosts_strategy` string representation.
    #[must_use]
    pub const fn as_opendal_strategy(self) -> &'static str {
        match self {
            Self::Strict => "Strict",
            Self::Add => "Add",
            Self::Accept => "Accept",
        }
    }
}

/// Configuration for creating an [`SftpProvider`].
#[derive(Clone)]
pub struct SftpConfig {
    /// Stable provider slug (e.g., `home-nas-sftp`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// SSH hostname or IP address.
    pub host: String,
    /// SSH port (commonly `22`).
    pub port: u16,
    /// Remote root directory path.
    pub root: String,
    /// Non-secret SSH username.
    pub username: String,
    /// Optional path to a local SSH private key file (mutually exclusive with `password`).
    pub key_path: Option<PathBuf>,
    /// Optional SSH password retrieved at runtime from the OS credential vault
    /// (mutually exclusive with `key_path`).
    pub password: Option<SecretString>,
    /// SSH host-key verification policy (defaults to [`SftpHostKeyPolicy::Strict`]).
    pub host_key_policy: SftpHostKeyPolicy,
}

impl fmt::Debug for SftpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SftpConfig")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("root", &self.root)
            .field("username", &self.username)
            .field("key_path", &self.key_path)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("host_key_policy", &self.host_key_policy)
            .finish()
    }
}

/// `SFTP` storage provider implementing [`StorageProvider`].
#[derive(Clone)]
pub struct SftpProvider {
    id: ProviderId,
    display_name: String,
    host: String,
    port: u16,
    root: String,
    host_key_policy: SftpHostKeyPolicy,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl fmt::Debug for SftpProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SftpProvider")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("root", &self.root)
            .field("host_key_policy", &self.host_key_policy)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

fn format_ssh_endpoint(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

impl SftpProvider {
    /// Validates configuration and constructs an `SFTP` provider instance.
    ///
    /// Note that `OpenDAL`'s `SFTP` backend treats `key_path` and `password` as mutually
    /// exclusive authentication mechanisms; supplying both returns [`DriveQuiltError::InvalidConfig`].
    pub fn new(cfg: SftpConfig) -> DriveQuiltResult<Self> {
        if cfg.host.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("SFTP provider '{}' host cannot be empty", cfg.id),
            });
        }
        if cfg.port == 0 {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("SFTP provider '{}' port must be > 0", cfg.id),
            });
        }
        if cfg.username.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("SFTP provider '{}' username cannot be empty", cfg.id),
            });
        }
        if cfg.key_path.is_some() && cfg.password.is_some() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "SFTP provider '{}' cannot specify both key_path and password; choose one authentication method",
                    cfg.id
                ),
            });
        }

        opendal::install_default();

        let endpoint = format_ssh_endpoint(&cfg.host, cfg.port);
        let mut builder = services::Sftp::default()
            .endpoint(&endpoint)
            .user(&cfg.username)
            .root(&cfg.root)
            .known_hosts_strategy(cfg.host_key_policy.as_opendal_strategy());

        if let Some(key_path) = &cfg.key_path {
            let key_str = key_path
                .to_str()
                .ok_or_else(|| DriveQuiltError::InvalidConfig {
                    reason: format!("SFTP provider '{}' key_path must be valid UTF-8", cfg.id),
                })?;
            builder = builder.key(key_str);
        }
        if let Some(password) = &cfg.password {
            builder = builder.password(password.expose_secret());
        }

        let op = Operator::new(builder).map_err(|e| map_error(cfg.id.as_str(), "/", &e))?;
        let mut capabilities = map_capabilities(&op.info().capability(), true);
        capabilities.quota_reporting = false;
        capabilities.server_side_copy = false;

        Ok(Self {
            id: cfg.id,
            display_name: cfg.display_name,
            host: cfg.host,
            port: cfg.port,
            root: if cfg.root.trim().is_empty() {
                "/".to_owned()
            } else {
                cfg.root
            },
            host_key_policy: cfg.host_key_policy,
            op,
            capabilities,
        })
    }

    /// Returns the active SSH host-key verification policy.
    #[must_use]
    pub const fn host_key_policy(&self) -> SftpHostKeyPolicy {
        self.host_key_policy
    }
}

#[async_trait]
impl StorageProvider for SftpProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::Sftp,
            capabilities: self.capabilities,
            location: format!(
                "sftp://{}{}",
                format_ssh_endpoint(&self.host, self.port),
                if self.root.starts_with('/') {
                    self.root.clone()
                } else {
                    format!("/{}", self.root)
                }
            ),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        match self.op.list("/").await {
            Ok(_) => ProviderHealth::Online,
            Err(err) if err.kind() == opendal::ErrorKind::PermissionDenied => {
                ProviderHealth::NeedsReauth
            }
            Err(err) => ProviderHealth::Offline {
                reason: err.to_string(),
            },
        }
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        Ok(QuotaInfo {
            total_bytes: None,
            used_bytes: None,
            available_bytes: None,
            is_shared: false,
            status: QuotaStatus::Unknown,
            retrieved_at: None,
        })
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let dir_key = path.as_opendal_dir();
        let entries = self
            .op
            .list(&dir_key)
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;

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
            return Ok(EntryMetadata {
                name: "/".to_owned(),
                path: path.clone(),
                kind: EntryKind::Directory,
                size_bytes: None,
                modified_at: None,
                content_type: None,
                etag: None,
                checksum: None,
                file_id: None,
                dir_id: None,
            });
        }
        let meta = self
            .op
            .stat(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        Ok(map_metadata(path, &meta))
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
        self.op
            .exists(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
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
        if overwrite != OverwritePolicy::Overwrite && self.exists(path).await? {
            return Err(DriveQuiltError::AlreadyExists {
                path: path.to_string(),
            });
        }
        let writer = self
            .op
            .writer_with(path.as_str())
            .if_not_exists(overwrite != OverwritePolicy::Overwrite)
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
