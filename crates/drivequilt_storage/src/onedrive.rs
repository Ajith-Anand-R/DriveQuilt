//! Microsoft `OneDrive` provider backed by Apache `OpenDAL` (`services-onedrive`).
//!
//! Uses `OpenDAL`'s fixed `HTTPS` Microsoft Graph endpoint (`https://graph.microsoft.com`)
//! with `rustls` certificate verification. Supports either a static [`SecretString`]
//! access token or automatic single-flight refresh via [`TokenManager`].

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_auth::{AuthError, CredentialId, OAuthClientConfig, TokenManager};
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata, OverwritePolicy,
    ProviderCapabilities, ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind,
    ProviderPath, QuotaInfo, QuotaStatus,
};
use opendal::{Operator, services};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::RwLock;

use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Authentication source for [`OneDriveProvider`].
#[derive(Clone)]
pub enum OneDriveAuth {
    /// Time-limited static `OAuth2` bearer access token (caller handles renewal).
    AccessToken(SecretString),
    /// Managed `OAuth2` credentials refreshed automatically via single-flight [`TokenManager`].
    Managed {
        /// Shared thread-safe token manager backed by the OS credential vault.
        token_manager: TokenManager,
        /// Vault key referencing the isolated token bundle for this account.
        credential_id: CredentialId,
        /// `OAuth2` client configuration used for refresh requests.
        oauth_client: OAuthClientConfig,
    },
}

impl fmt::Debug for OneDriveAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccessToken(_) => f.debug_tuple("AccessToken").field(&"[REDACTED]").finish(),
            Self::Managed { credential_id, .. } => f
                .debug_struct("Managed")
                .field("credential_id", credential_id)
                .field("oauth_client", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Configuration for creating a [`OneDriveProvider`].
#[derive(Debug, Clone)]
pub struct OneDriveConfig {
    /// Stable provider slug (e.g., `onedrive-personal`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Optional remote root directory path inside `OneDrive`.
    pub root: String,
    /// Authentication mode (`TokenManager` or static `SecretString` token).
    pub auth: OneDriveAuth,
}

struct CachedOperator {
    token_fingerprint: blake3::Hash,
    op: Operator,
}

/// Microsoft `OneDrive` storage provider implementing [`StorageProvider`].
#[derive(Clone)]
pub struct OneDriveProvider {
    id: ProviderId,
    display_name: String,
    root: String,
    auth: OneDriveAuth,
    capabilities: ProviderCapabilities,
    cached: Arc<RwLock<Option<CachedOperator>>>,
}

impl fmt::Debug for OneDriveProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OneDriveProvider")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("root", &self.root)
            .field("auth", &self.auth)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

impl OneDriveProvider {
    /// Validates configuration and constructs a `OneDrive` provider instance.
    ///
    /// Connections always use `HTTPS` with `rustls` certificate validation.
    pub fn new(cfg: OneDriveConfig) -> DriveQuiltResult<Self> {
        let auth_refresh = match &cfg.auth {
            OneDriveAuth::AccessToken(tok) => {
                if tok.expose_secret().trim().is_empty() {
                    return Err(DriveQuiltError::InvalidConfig {
                        reason: format!(
                            "OneDrive provider '{}' access token cannot be empty",
                            cfg.id
                        ),
                    });
                }
                false
            }
            OneDriveAuth::Managed { oauth_client, .. } => {
                oauth_client
                    .validate()
                    .map_err(|e| DriveQuiltError::InvalidConfig {
                        reason: format!(
                            "invalid OneDrive OAuth client config for '{}': {e}",
                            cfg.id
                        ),
                    })?;
                true
            }
        };

        opendal::install_default();

        // Build an initial probe operator only for static tokens so capability flags
        // reflect the real OpenDAL OneDrive backend accurately without network I/O.
        let mut capabilities = if let OneDriveAuth::AccessToken(tok) = &cfg.auth {
            let op = build_onedrive_operator(cfg.id.as_str(), &cfg.root, tok.expose_secret())?;
            map_capabilities(&op.info().capability(), true)
        } else {
            let op = build_onedrive_operator(cfg.id.as_str(), &cfg.root, "capability-probe")?;
            map_capabilities(&op.info().capability(), true)
        };
        capabilities.auth_refresh = auth_refresh;
        capabilities.quota_reporting = false;
        capabilities.server_side_copy = capabilities.copy;

        let root = if cfg.root.trim().is_empty() {
            "/".to_owned()
        } else {
            cfg.root
        };

        Ok(Self {
            id: cfg.id,
            display_name: cfg.display_name,
            root,
            auth: cfg.auth,
            capabilities,
            cached: Arc::new(RwLock::new(None)),
        })
    }

    async fn resolve_access_token(&self) -> DriveQuiltResult<SecretString> {
        match &self.auth {
            OneDriveAuth::AccessToken(tok) => Ok(tok.clone()),
            OneDriveAuth::Managed {
                token_manager,
                credential_id,
                oauth_client,
            } => token_manager
                .get_valid_access_token(credential_id, oauth_client)
                .await
                .map_err(|e| map_auth_err(self.id.as_str(), &e)),
        }
    }

    async fn operator(&self) -> DriveQuiltResult<Operator> {
        let token = self.resolve_access_token().await?;
        let fingerprint = blake3::hash(token.expose_secret().as_bytes());

        {
            let guard = self.cached.read().await;
            if let Some(entry) = guard.as_ref()
                && entry.token_fingerprint == fingerprint
            {
                return Ok(entry.op.clone());
            }
        }

        let op = build_onedrive_operator(self.id.as_str(), &self.root, token.expose_secret())?;
        let mut guard = self.cached.write().await;
        *guard = Some(CachedOperator {
            token_fingerprint: fingerprint,
            op: op.clone(),
        });
        Ok(op)
    }
}

fn build_onedrive_operator(
    provider_id: &str,
    root: &str,
    token: &str,
) -> DriveQuiltResult<Operator> {
    let builder = services::Onedrive::default().root(root).access_token(token);
    Operator::new(builder).map_err(|e| map_error(provider_id, "/", &e))
}

fn map_auth_err(provider_id: &str, err: &AuthError) -> DriveQuiltError {
    DriveQuiltError::ProviderUnavailable {
        provider: provider_id.to_owned(),
        reason: match err {
            AuthError::NeedsReauth(_) | AuthError::CredentialNotFound(_) => {
                format!("re-authentication required: {err}")
            }
            _ => err.to_string(),
        },
    }
}

#[async_trait]
impl StorageProvider for OneDriveProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: ProviderKind::OneDrive,
            capabilities: self.capabilities,
            location: format!("onedrive://{}", self.root.trim_start_matches('/')),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        let op = match self.operator().await {
            Ok(op) => op,
            Err(DriveQuiltError::ProviderUnavailable { reason, .. })
                if reason.contains("re-authentication") =>
            {
                return ProviderHealth::NeedsReauth;
            }
            Err(err) => {
                return ProviderHealth::Offline {
                    reason: err.to_string(),
                };
            }
        };
        match op.list("/").await {
            Ok(_) => ProviderHealth::Online,
            Err(err)
                if err.kind() == opendal::ErrorKind::PermissionDenied
                    || err.to_string().contains("401") =>
            {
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
            is_shared: true,
            status: QuotaStatus::Unknown,
            retrieved_at: None,
        })
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let op = self.operator().await?;
        let dir_key = path.as_opendal_dir();
        let entries = op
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
        let op = self.operator().await?;
        let meta = op
            .stat(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?;
        Ok(map_metadata(path, &meta))
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        if path.is_root() {
            return Ok(true);
        }
        let op = self.operator().await?;
        if op
            .exists(path.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))?
        {
            return Ok(true);
        }
        op.exists(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if path.is_root() {
            return Ok(());
        }
        let op = self.operator().await?;
        op.create_dir(&path.as_opendal_dir())
            .await
            .map_err(|e| map_error(self.id.as_str(), path.as_str(), &e))
    }

    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        let op = self.operator().await?;
        opendal_read_stream(&op, self.id.as_str(), path, range).await
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        let op = self.operator().await?;
        opendal_read_range(&op, self.id.as_str(), path, range).await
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
        let op = self.operator().await?;
        let writer = op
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
        let op = self.operator().await?;
        op.delete(path.as_str())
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
        let op = self.operator().await?;
        op.delete(&path.as_opendal_dir())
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
        let op = self.operator().await?;
        let meta = op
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
        let op = self.operator().await?;
        op.rename(from.as_str(), to.as_str())
            .await
            .map_err(|e| map_error(self.id.as_str(), to.as_str(), &e))
    }
}
