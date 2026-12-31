//! `WebDAV` storage provider backed by Apache `OpenDAL` (`services-webdav`).
//!
//! Also serves **Alpha Cloud v7.0** directly via its verified `/dav/` endpoint
//! (Basic Auth / App Passwords, HTTP `206` Range, `MKCOL`, `COPY`, `MOVE`, `DELETE`).

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryMetadata, OverwritePolicy, ProviderCapabilities,
    ProviderDescriptor, ProviderHealth, ProviderId, ProviderKind, ProviderPath, QuotaInfo,
};
use opendal::{Operator, services};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::network::NetworkPolicy;
use crate::opendal_adapter::{
    OpenDalWriter, map_capabilities, map_error, map_metadata, opendal_read_range,
    opendal_read_stream,
};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Configuration for creating a [`WebDavProvider`].
#[derive(Clone)]
pub struct WebDavConfig {
    /// Stable provider slug (e.g., `alpha-cloud`, `nas-webdav`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// `WebDAV` server endpoint URL (HTTPS required unless `allow_insecure_http` is `true`).
    pub endpoint: String,
    /// Optional root path prefix inside the `WebDAV` share.
    pub root: String,
    /// Basic authentication username (non-secret).
    pub username: String,
    /// Password or App Password retrieved at runtime from the OS credential vault.
    pub password: SecretString,
    /// Explicitly permit unencrypted `http://` (e.g., private LAN / loopback testing only).
    pub allow_insecure_http: bool,
    /// Avoid `Depth: infinity` `PROPFIND` requests (safer for Alpha Cloud / Nextcloud).
    pub disable_depth_infinity: bool,
    /// Marks this connection as an Alpha Cloud instance (`/dav/`).
    pub is_alpha_cloud: bool,
    /// Network timeout policy for `OPTIONS` health probes.
    pub network: NetworkPolicy,
}

/// `WebDAV` storage provider using Apache `OpenDAL 0.60.0`.
#[derive(Clone)]
pub struct WebDavProvider {
    id: ProviderId,
    display_name: String,
    endpoint: String,
    root: String,
    username: String,
    password: SecretString,
    kind: ProviderKind,
    op: Operator,
    capabilities: ProviderCapabilities,
    http: reqwest::Client,
    request_timeout: std::time::Duration,
}

impl WebDavProvider {
    /// Validates endpoint TLS policy and constructs a `WebDAV` provider instance.
    ///
    /// Rejects plain `http://` unless `cfg.allow_insecure_http` is explicitly `true`.
    /// Never disables TLS certificate validation.
    pub fn new(cfg: WebDavConfig) -> DriveQuiltResult<Self> {
        let parsed = Url::parse(&cfg.endpoint).map_err(|e| DriveQuiltError::InvalidConfig {
            reason: format!("invalid WebDAV endpoint '{}': {e}", cfg.endpoint),
        })?;
        match parsed.scheme() {
            "https" => {}
            "http" if cfg.allow_insecure_http => {}
            "http" => {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!(
                        "refusing insecure http:// WebDAV endpoint '{}'; use https:// or explicitly opt in with --allow-insecure-http",
                        cfg.endpoint
                    ),
                });
            }
            other => {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("unsupported WebDAV URL scheme '{other}'"),
                });
            }
        }

        let endpoint_norm = cfg.endpoint.trim_end_matches('/').to_owned();
        // `default-features = false` omits `auto-register-services`, so explicitly
        // install the Tokio executor and rustls reqwest transport once per process.
        opendal::install_default();
        let builder = services::Webdav::default()
            .endpoint(&endpoint_norm)
            .root(&cfg.root)
            .username(&cfg.username)
            .password(cfg.password.expose_secret())
            .disable_depth_infinity(cfg.disable_depth_infinity);
        let op = Operator::new(builder).map_err(|e| map_error(cfg.id.as_str(), "/", &e))?;

        let raw_cap = op.info().capability();
        let mut capabilities = map_capabilities(&raw_cap, true);
        capabilities.server_side_copy = raw_cap.copy();
        capabilities.quota_reporting = false;

        let http = cfg.network.build_http_client()?;
        let kind = if cfg.is_alpha_cloud {
            ProviderKind::AlphaCloud
        } else {
            ProviderKind::WebDav
        };

        let root_norm = cfg.root.trim_matches('/').to_owned();
        Ok(Self {
            id: cfg.id,
            display_name: cfg.display_name,
            endpoint: endpoint_norm,
            root: root_norm,
            username: cfg.username,
            password: cfg.password,
            kind,
            op,
            capabilities,
            http,
            request_timeout: cfg.network.request_timeout,
        })
    }

    /// Builds a percent-encoded `WebDAV` URL combining `endpoint`, `root`, and `path`.
    fn resource_url(&self, path: &ProviderPath) -> DriveQuiltResult<Url> {
        let mut url = Url::parse(&self.endpoint).map_err(|e| DriveQuiltError::InvalidConfig {
            reason: format!("invalid WebDAV endpoint '{}': {e}", self.endpoint),
        })?;
        {
            let mut segs =
                url.path_segments_mut()
                    .map_err(|()| DriveQuiltError::InvalidConfig {
                        reason: format!("WebDAV endpoint '{}' cannot be a base URL", self.endpoint),
                    })?;
            segs.pop_if_empty();
            for part in self.root.split('/').filter(|s| !s.is_empty()) {
                segs.push(part);
            }
            for part in path.segments() {
                segs.push(part);
            }
        }
        Ok(url)
    }

    /// Executes an RFC 4918 `COPY` with `Overwrite: F` so a racing target is never replaced.
    async fn copy_no_overwrite(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
    ) -> DriveQuiltResult<Option<EntryMetadata>> {
        if let Some(parent) = to.parent()
            && !parent.is_root()
        {
            self.create_dir(&parent).await?;
        }
        let source_url = self.resource_url(from)?;
        let dest_url = self.resource_url(to)?;
        let method = reqwest::Method::from_bytes(b"COPY").map_err(|e| DriveQuiltError::Io {
            context: format!("{}:copy", self.id),
            message: format!("invalid HTTP method COPY: {e}"),
        })?;
        let resp = self
            .http
            .request(method, source_url)
            .basic_auth(&self.username, Some(self.password.expose_secret()))
            .header("Destination", dest_url.as_str())
            .header("Overwrite", "F")
            .timeout(self.request_timeout)
            .send()
            .await
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: self.id.to_string(),
                reason: e.to_string(),
            })?;
        match resp.status() {
            status if status.is_success() => self.stat(to).await.map(Some),
            reqwest::StatusCode::PRECONDITION_FAILED => Ok(None),
            reqwest::StatusCode::NOT_FOUND => Err(DriveQuiltError::NotFound {
                path: from.to_string(),
            }),
            reqwest::StatusCode::UNAUTHORIZED => Err(DriveQuiltError::ProviderUnavailable {
                provider: self.id.to_string(),
                reason: "re-authentication required: HTTP 401".to_owned(),
            }),
            reqwest::StatusCode::FORBIDDEN => Err(DriveQuiltError::PermissionDenied {
                path: to.to_string(),
            }),
            status => Err(DriveQuiltError::Io {
                context: format!("{}:{}", self.id, to),
                message: format!("WebDAV conditional COPY returned HTTP {status}"),
            }),
        }
    }

    /// Probes the `WebDAV` server with an authenticated `OPTIONS` request to inspect `DAV` headers.
    pub async fn probe_options(&self) -> DriveQuiltResult<Option<String>> {
        let resp = self
            .http
            .request(reqwest::Method::OPTIONS, format!("{}/", self.endpoint))
            .basic_auth(&self.username, Some(self.password.expose_secret()))
            .timeout(self.request_timeout)
            .send()
            .await
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: self.id.to_string(),
                reason: e.to_string(),
            })?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(DriveQuiltError::ProviderUnavailable {
                provider: self.id.to_string(),
                reason: "re-authentication required: HTTP 401".to_owned(),
            });
        }
        if !resp.status().is_success() {
            return Err(DriveQuiltError::ProviderUnavailable {
                provider: self.id.to_string(),
                reason: format!("OPTIONS probe returned HTTP {}", resp.status()),
            });
        }
        let dav = resp
            .headers()
            .get("dav")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        Ok(dav)
    }
}

#[async_trait]
impl StorageProvider for WebDavProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            kind: self.kind,
            capabilities: self.capabilities,
            location: self.endpoint.clone(),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        match self.probe_options().await {
            Ok(_) => ProviderHealth::Online,
            Err(DriveQuiltError::ProviderUnavailable { reason, .. })
                if reason.contains("re-authentication") =>
            {
                ProviderHealth::NeedsReauth
            }
            Err(err) => ProviderHealth::Offline {
                reason: err.to_string(),
            },
        }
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
        let key = if path.is_root() {
            "/".to_owned()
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
        if overwrite != OverwritePolicy::Overwrite {
            // OpenDAL's `webdav_copy` hardcodes `Overwrite: T`; issue RFC 4918
            // `COPY` with `Overwrite: F` directly so racing targets survive.
            return match self.copy_no_overwrite(from, to).await? {
                Some(meta) => Ok(meta),
                None if overwrite == OverwritePolicy::Skip => self.stat(to).await,
                None => Err(DriveQuiltError::AlreadyExists {
                    path: to.to_string(),
                }),
            };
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
        match self
            .op
            .rename_with(from.as_str(), to.as_str())
            .if_not_exists(overwrite != OverwritePolicy::Overwrite)
            .await
        {
            Ok(()) => Ok(()),
            Err(err) => {
                let mapped = map_error(self.id.as_str(), to.as_str(), &err);
                if overwrite == OverwritePolicy::Skip
                    && matches!(mapped, DriveQuiltError::AlreadyExists { .. })
                {
                    Ok(())
                } else {
                    Err(mapped)
                }
            }
        }
    }
}
