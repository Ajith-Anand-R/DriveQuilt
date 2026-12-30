//! Strictly read-only `HTTP(S)` provider backed by Apache `OpenDAL` (`services-http`).
//!
//! Enforces `HTTPS` unless `allow_insecure_http` is explicitly set to `true`.
//! All mutating operations (`create_dir`, `open_writer`, `delete_file`, `delete_empty_dir`,
//! `copy`, `rename`) and directory listing (`list`) are honestly advertised as unsupported
//! and return [`DriveQuiltError::UnsupportedOperation`].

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
use url::Url;

use crate::network::NetworkPolicy;
use crate::opendal_adapter::{
    map_capabilities, map_error, map_metadata, opendal_read_range, opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Optional authentication credentials for [`HttpReadOnlyProvider`].
#[derive(Clone)]
pub enum HttpAuth {
    /// No authentication header.
    None,
    /// HTTP Bearer token authentication.
    Bearer(SecretString),
    /// HTTP Basic authentication.
    Basic {
        /// Non-secret username.
        username: String,
        /// Password retrieved at runtime from the OS credential vault.
        password: SecretString,
    },
}

impl fmt::Debug for HttpAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Bearer(_) => f.debug_tuple("Bearer").field(&"[REDACTED]").finish(),
            Self::Basic { username, .. } => f
                .debug_struct("Basic")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Configuration for creating an [`HttpReadOnlyProvider`].
#[derive(Debug, Clone)]
pub struct HttpReadOnlyConfig {
    /// Stable provider slug (e.g., `public-mirror`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Base `HTTP(S)` endpoint URL (`HTTPS` required unless `allow_insecure_http` is `true`).
    pub endpoint: String,
    /// Optional root path prefix on the remote server.
    pub root: String,
    /// Optional bearer or basic authentication credentials.
    pub auth: HttpAuth,
    /// Explicitly permit unencrypted `http://` (e.g., loopback mock testing only).
    pub allow_insecure_http: bool,
    /// Network timeout policy for `HEAD` health probes.
    pub network: NetworkPolicy,
}

/// Read-only `HTTP(S)` storage provider implementing [`StorageProvider`].
#[derive(Clone)]
pub struct HttpReadOnlyProvider {
    id: ProviderId,
    display_name: String,
    endpoint: String,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl fmt::Debug for HttpReadOnlyProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpReadOnlyProvider")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("endpoint", &self.endpoint)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

impl HttpReadOnlyProvider {
    /// Validates endpoint TLS policy and constructs a read-only `HTTP(S)` provider.
    ///
    /// Rejects plain `http://` unless `cfg.allow_insecure_http` is explicitly `true`.
    /// Never disables TLS certificate verification.
    pub fn new(cfg: HttpReadOnlyConfig) -> DriveQuiltResult<Self> {
        let parsed = Url::parse(&cfg.endpoint).map_err(|e| DriveQuiltError::InvalidConfig {
            reason: format!("invalid HTTP endpoint '{}': {e}", cfg.endpoint),
        })?;
        match parsed.scheme() {
            "https" => {}
            "http" if cfg.allow_insecure_http => {}
            "http" => {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!(
                        "refusing insecure http:// endpoint '{}'; use https:// or explicitly opt in with allow_insecure_http = true",
                        cfg.endpoint
                    ),
                });
            }
            other => {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("unsupported HTTP endpoint URL scheme '{other}'"),
                });
            }
        }
        if parsed.host_str().is_none_or(str::is_empty) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("HTTP endpoint '{}' must include a host", cfg.endpoint),
            });
        }
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "HTTP endpoint '{}' must not contain a query string or fragment",
                    cfg.endpoint
                ),
            });
        }

        opendal::install_default();

        let endpoint_norm = cfg.endpoint.trim_end_matches('/').to_owned();
        let mut builder = services::Http::default()
            .endpoint(&endpoint_norm)
            .root(&cfg.root);

        match &cfg.auth {
            HttpAuth::None => {}
            HttpAuth::Bearer(tok) => {
                builder = builder.token(tok.expose_secret());
            }
            HttpAuth::Basic { username, password } => {
                builder = builder
                    .username(username)
                    .password(password.expose_secret());
            }
        }

        let op = Operator::new(builder).map_err(|e| map_error(cfg.id.as_str(), "/", &e))?;
        let mut capabilities = map_capabilities(&op.info().capability(), true);
        // Strictly enforce honest read-only capabilities regardless of backend hints.
        capabilities.write = false;
        capabilities.list = false;
        capabilities.create_dir = false;
        capabilities.delete = false;
        capabilities.copy = false;
        capabilities.rename = false;
        capabilities.multipart_upload = false;
        capabilities.resumable_upload = false;
        capabilities.server_side_copy = false;
        capabilities.quota_reporting = false;

        Ok(Self {
            id: cfg.id,
            display_name: cfg.display_name,
            endpoint: endpoint_norm,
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
impl StorageProvider for HttpReadOnlyProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::Http,
            capabilities: self.capabilities,
            location: self.endpoint.clone(),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        match self.op.stat("/").await {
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

    async fn list(&self, _path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        Err(self.unsupported("list (read-only HTTP provider does not support directory listing)"))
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
        self.op
            .exists(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn create_dir(&self, _path: &ProviderPath) -> DriveQuiltResult<()> {
        Err(self.unsupported("create_dir"))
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
        _path: &ProviderPath,
        _overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<Box<dyn StorageWriter>> {
        Err(self.unsupported("write"))
    }

    async fn delete_file(&self, _path: &ProviderPath) -> DriveQuiltResult<()> {
        Err(self.unsupported("delete_file"))
    }

    async fn delete_empty_dir(&self, _path: &ProviderPath) -> DriveQuiltResult<()> {
        Err(self.unsupported("delete_empty_dir"))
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
