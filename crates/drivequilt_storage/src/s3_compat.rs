//! S3-compatible object storage provider backed by Apache `OpenDAL` (`services-s3`).
//!
//! Covers **Amazon S3**, **Cloudflare R2**, and **Backblaze B2** (S3-compatible API)
//! via [`S3CompatFlavor`].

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
use time::OffsetDateTime;
use url::Url;

use crate::config::S3CompatFlavor;
use crate::network::NetworkPolicy;
use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Configuration for creating an [`S3CompatProvider`].
#[derive(Clone)]
pub struct S3CompatConfig {
    /// Stable provider slug (e.g., `aws-archive`, `r2-media`, `b2-backup`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Specific S3-compatible provider flavor.
    pub flavor: S3CompatFlavor,
    /// Target bucket name (must be non-empty).
    pub bucket: String,
    /// Signing region identifier (e.g., `us-east-1`, `auto` for Cloudflare R2).
    pub region: String,
    /// Optional custom endpoint URL (HTTPS enforced unless `allow_insecure_http` is `true`).
    pub endpoint: Option<String>,
    /// Optional object key prefix root inside the bucket.
    pub root: String,
    /// When `true`, use path-style addressing; when `false`, use virtual-hosted style.
    pub path_style: bool,
    /// Access key ID (non-secret identifier).
    pub access_key_id: String,
    /// Secret access key retrieved at runtime from the OS credential vault.
    pub secret_access_key: SecretString,
    /// Optional temporary session token retrieved at runtime from the OS credential vault.
    pub session_token: Option<SecretString>,
    /// Explicitly permit unencrypted `http://` endpoints (e.g., loopback mock testing only).
    pub allow_insecure_http: bool,
    /// Network timeout policy (retained for consistent provider configuration).
    pub network: NetworkPolicy,
}

impl fmt::Debug for S3CompatConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3CompatConfig")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("flavor", &self.flavor)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .field("root", &self.root)
            .field("path_style", &self.path_style)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"[REDACTED]")
            .field(
                "session_token",
                &self.session_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("allow_insecure_http", &self.allow_insecure_http)
            .field("network", &self.network)
            .finish()
    }
}

/// S3-compatible object storage provider (Amazon S3, Cloudflare R2, Backblaze B2).
#[derive(Clone)]
pub struct S3CompatProvider {
    id: ProviderId,
    display_name: String,
    flavor: S3CompatFlavor,
    bucket: String,
    region: String,
    location: String,
    op: Operator,
    capabilities: ProviderCapabilities,
}

impl fmt::Debug for S3CompatProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3CompatProvider")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("flavor", &self.flavor)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("location", &self.location)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

/// Maps an [`S3CompatFlavor`] to its canonical [`ProviderKind`].
#[must_use]
pub const fn flavor_to_provider_kind(flavor: S3CompatFlavor) -> ProviderKind {
    match flavor {
        S3CompatFlavor::S3 => ProviderKind::S3,
        S3CompatFlavor::CloudflareR2 => ProviderKind::CloudflareR2,
        S3CompatFlavor::BackblazeB2 => ProviderKind::BackblazeB2,
    }
}

fn validate_s3_endpoint(endpoint: &str, allow_insecure_http: bool) -> DriveQuiltResult<String> {
    let parsed = Url::parse(endpoint).map_err(|e| DriveQuiltError::InvalidConfig {
        reason: format!("invalid S3 endpoint '{endpoint}': {e}"),
    })?;
    match parsed.scheme() {
        "https" => {}
        "http" if allow_insecure_http => {}
        "http" => {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "refusing insecure http:// S3 endpoint '{endpoint}'; use https:// or explicitly opt in with allow_insecure_http = true"
                ),
            });
        }
        other => {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("unsupported S3 endpoint URL scheme '{other}'"),
            });
        }
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(DriveQuiltError::InvalidConfig {
            reason: format!("S3 endpoint '{endpoint}' must include a host"),
        });
    }
    Ok(endpoint.trim_end_matches('/').to_owned())
}

impl S3CompatProvider {
    /// Validates endpoint TLS policy and constructs an S3-compatible provider instance.
    ///
    /// Rejects plain `http://` endpoints unless `cfg.allow_insecure_http` is explicitly `true`.
    /// Never disables TLS certificate verification.
    pub fn new(cfg: S3CompatConfig) -> DriveQuiltResult<Self> {
        if cfg.bucket.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("S3 provider '{}' bucket cannot be empty", cfg.id),
            });
        }
        if cfg.region.trim().is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("S3 provider '{}' region cannot be empty", cfg.id),
            });
        }

        let normalized_endpoint = match cfg.endpoint.as_deref() {
            Some(ep) if !ep.trim().is_empty() => {
                Some(validate_s3_endpoint(ep, cfg.allow_insecure_http)?)
            }
            _ => None,
        };

        // Ensure the Tokio executor and rustls reqwest transport are installed once.
        opendal::install_default();

        let mut builder = services::S3::default()
            .bucket(&cfg.bucket)
            .region(&cfg.region)
            .root(&cfg.root)
            .disable_config_load()
            .disable_ec2_metadata();

        if let Some(ep) = &normalized_endpoint {
            builder = builder.endpoint(ep);
        }
        if !cfg.path_style {
            builder = builder.enable_virtual_host_style();
        }
        if !cfg.access_key_id.is_empty() {
            builder = builder.access_key_id(&cfg.access_key_id);
        }
        let secret = cfg.secret_access_key.expose_secret();
        if !secret.is_empty() {
            builder = builder.secret_access_key(secret);
        }
        if let Some(tok) = &cfg.session_token {
            let tok_val = tok.expose_secret();
            if !tok_val.is_empty() {
                builder = builder.session_token(tok_val);
            }
        }

        let op = Operator::new(builder).map_err(|e| map_error(cfg.id.as_str(), "/", &e))?;
        let raw_cap = op.info().capability();
        let mut capabilities = map_capabilities(&raw_cap, true);
        capabilities.server_side_copy = raw_cap.copy();
        capabilities.quota_reporting = false;

        let location = normalized_endpoint.as_deref().map_or_else(
            || format!("s3://{} ({})", cfg.bucket, cfg.region),
            |ep| format!("{ep}/{}", cfg.bucket),
        );

        Ok(Self {
            id: cfg.id,
            display_name: cfg.display_name,
            flavor: cfg.flavor,
            bucket: cfg.bucket,
            region: cfg.region,
            location,
            op,
            capabilities,
        })
    }

    /// Returns the configured S3-compatible flavor.
    #[must_use]
    pub const fn flavor(&self) -> S3CompatFlavor {
        self.flavor
    }

    /// Returns the configured bucket name.
    #[must_use]
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// Returns the configured signing region.
    #[must_use]
    pub fn region(&self) -> &str {
        &self.region
    }
}

#[async_trait]
impl StorageProvider for S3CompatProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: flavor_to_provider_kind(self.flavor),
            capabilities: self.capabilities,
            location: self.location.clone(),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        match self.op.list("/").await {
            Ok(_) => ProviderHealth::Online,
            Err(err)
                if err.kind() == opendal::ErrorKind::PermissionDenied
                    || err.to_string().contains("401")
                    || err.to_string().contains("403") =>
            {
                ProviderHealth::NeedsReauth
            }
            Err(err) => ProviderHealth::Offline {
                reason: err.to_string(),
            },
        }
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        // Object storage buckets do not expose fixed capacity quotas via the S3 API.
        Ok(QuotaInfo {
            total_bytes: None,
            used_bytes: None,
            available_bytes: None,
            is_shared: false,
            status: QuotaStatus::Unlimited,
            retrieved_at: Some(OffsetDateTime::now_utc()),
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

        match self.op.stat(path.as_str()).await {
            Ok(meta) => Ok(map_metadata(path, &meta)),
            Err(err) if err.kind() == opendal::ErrorKind::NotFound => {
                let dir_key = path.as_opendal_dir();
                match self.op.stat(&dir_key).await {
                    Ok(meta) => Ok(map_metadata(path, &meta)),
                    Err(dir_err) if dir_err.kind() == opendal::ErrorKind::NotFound => {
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
                                kind: EntryKind::Directory,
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
            .copy_with(from.as_str(), to.as_str())
            .if_not_exists(overwrite != OverwritePolicy::Overwrite)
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
