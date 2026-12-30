//! `FTP` / `FTPS` storage provider backed by Apache `OpenDAL` (`services-ftp`).
//!
//! Plain `FTP` transmits credentials and file contents in **unencrypted plaintext** and is
//! explicitly discouraged. Constructing a plaintext `FTP` provider fails unless
//! `allow_insecure_plaintext = true` is explicitly set.

use std::fmt;
use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, OverwritePolicy,
    ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind,
    ProviderPath, QuotaInfo, QuotaStatus,
};
use opendal::{Operator, services};
use secrecy::{ExposeSecret, SecretString};
use tracing::warn;

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Prominent security warning displayed whenever plaintext `FTP` is requested.
pub const FTP_PLAINTEXT_WARNING: &str = "WARNING: Plain FTP transmits usernames, passwords, and file contents in unencrypted plaintext. Prefer SFTP, WebDAV over HTTPS, or FTPS whenever possible.";

/// Configuration for creating an [`FtpProvider`].
#[derive(Clone)]
pub struct FtpConfig {
    /// Stable provider slug (e.g., `legacy-ftp`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// FTP hostname or IP address.
    pub host: String,
    /// FTP port (commonly `21`).
    pub port: u16,
    /// Non-secret FTP username.
    pub username: String,
    /// FTP password retrieved at runtime from the OS credential vault.
    pub password: SecretString,
    /// Remote root directory path.
    pub root: String,
    /// Explicit user opt-in required to allow plaintext unencrypted `FTP` transport.
    pub allow_insecure_plaintext: bool,
    /// Use `FTPS` (TLS) instead of plaintext `FTP` when supported by the server.
    pub use_ftps: bool,
}

impl fmt::Debug for FtpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpConfig")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("root", &self.root)
            .field("allow_insecure_plaintext", &self.allow_insecure_plaintext)
            .field("use_ftps", &self.use_ftps)
            .finish()
    }
}

/// `FTP` / `FTPS` storage provider implementing [`StorageProvider`].
#[derive(Clone)]
pub struct FtpProvider {
    id: ProviderId,
    display_name: String,
    host: String,
    port: u16,
    root: String,
    use_ftps: bool,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl fmt::Debug for FtpProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpProvider")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("root", &self.root)
            .field("use_ftps", &self.use_ftps)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

fn format_ftp_endpoint(scheme: &str, host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("{scheme}://[{trimmed}]:{port}")
    } else {
        format!("{scheme}://{trimmed}:{port}")
    }
}

impl FtpProvider {
    /// Validates plaintext transport opt-in and constructs an `FTP` or `FTPS` provider.
    ///
    /// Refuses plaintext `FTP` unless `cfg.allow_insecure_plaintext` is explicitly `true`.
    pub fn new(cfg: FtpConfig) -> DriveQuiltResult<Self> {
        if cfg.host.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("FTP provider '{}' host cannot be empty", cfg.id),
            });
        }
        if cfg.port == 0 {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("FTP provider '{}' port must be > 0", cfg.id),
            });
        }
        if cfg.username.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("FTP provider '{}' username cannot be empty", cfg.id),
            });
        }
        if !cfg.allow_insecure_plaintext {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "refusing insecure FTP connection for provider '{}' ({}:{}): {FTP_PLAINTEXT_WARNING} Set allow_insecure_plaintext = true to explicitly acknowledge this risk.",
                    cfg.id, cfg.host, cfg.port
                ),
            });
        }

        if !cfg.use_ftps {
            warn!(
                provider = %cfg.id,
                host = %cfg.host,
                port = cfg.port,
                "{FTP_PLAINTEXT_WARNING}"
            );
        }

        opendal::install_default();

        let scheme = if cfg.use_ftps { "ftps" } else { "ftp" };
        let endpoint = format_ftp_endpoint(scheme, &cfg.host, cfg.port);
        let builder = services::Ftp::default()
            .endpoint(&endpoint)
            .root(&cfg.root)
            .user(&cfg.username)
            .password(cfg.password.expose_secret());

        let op = Operator::new(builder).map_err(|e| map_error(cfg.id.as_str(), "/", &e))?;
        let mut capabilities = map_capabilities(&op.info().capability(), true);
        capabilities.copy = false;
        capabilities.rename = false;
        capabilities.server_side_copy = false;
        capabilities.quota_reporting = false;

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
            use_ftps: cfg.use_ftps,
            op,
            capabilities,
        })
    }

    fn unsupported(&self, operation: &str) -> DriveQuiltError {
        DriveQuiltError::UnsupportedOperation {
            provider: self.id.to_string(),
            operation: operation.to_owned(),
        }
    }
}

#[async_trait]
impl StorageProvider for FtpProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let scheme = if self.use_ftps { "ftps" } else { "ftp" };
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::Ftp,
            capabilities: self.capabilities,
            location: format!(
                "{}{}",
                format_ftp_endpoint(scheme, &self.host, self.port),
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
        if overwrite == OverwritePolicy::Fail && self.exists(path).await? {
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
        _from: &ProviderPath,
        _to: &ProviderPath,
        _overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        Err(self.unsupported("copy"))
    }

    async fn rename(
        &self,
        _from: &ProviderPath,
        _to: &ProviderPath,
        _overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        Err(self.unsupported("rename"))
    }
}
