//! Google Drive provider implementation backed by Drive REST API v3 + `drivequilt_auth`.
//!
//! Why thin Drive v3 integration alongside `OpenDAL`?
//! - `OpenDAL 0.60.0`'s `GdriveConfig` accepts static tokens and does not expose
//!   `about.get` quota/shared-usage metadata, `drive.file` duplicate-name disambiguation,
//!   Google Workspace `VirtualDocument` classification, safe `trash` deletion, or
//!   single-flight `CredentialStore` refresh coordination.
//! - Configurable `api_base_url` / `upload_base_url` allow full deterministic testing
//!   against in-process mock HTTP servers without contacting live Google endpoints.

use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_auth::{CredentialId, GoogleDriveScope, OAuthClientConfig, TokenManager};
use drivequilt_core::{
    Checksum, ChecksumAlgorithm, DirId, DriveQuiltError, DriveQuiltResult, EntryKind,
    EntryMetadata, FileId, OverwritePolicy, ProviderCapabilities, ProviderDescriptor,
    ProviderHealth, ProviderId, ProviderKind, ProviderPath, QuotaInfo, QuotaStatus,
};
use futures::StreamExt;
use secrecy::ExposeSecret;
use serde::Deserialize;
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::network::{FailureClass, NetworkPolicy, classify_http_status, execute_with_retry};
use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Official Google Drive REST API v3 base URL.
pub const GOOGLE_DRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3";
/// Official Google Drive multipart/media upload base URL.
pub const GOOGLE_DRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GOOGLE_APPS_PREFIX: &str = "application/vnd.google-apps.";
const DEFAULT_PAGE_SIZE: usize = 100;

/// Configuration for creating a [`GoogleDriveProvider`] instance.
#[derive(Debug, Clone)]
pub struct GoogleDriveConfig {
    /// Stable `DriveQuilt` provider slug (e.g., `personal`, `college`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Vault key holding the isolated `OAuth2` token bundle for this account.
    pub credential_id: CredentialId,
    /// OAuth desktop client configuration (BYO Client ID or verified app identity).
    pub oauth_client: OAuthClientConfig,
    /// Requested Google Drive permission scope.
    pub scope: GoogleDriveScope,
    /// Optional Shared Drive ID (defaults to My Drive).
    pub drive_id: Option<String>,
    /// Optional custom root folder ID (defaults to `"root"`).
    pub root_folder_id: String,
    /// API base URL (overridable for mock server tests).
    pub api_base_url: String,
    /// Upload base URL (overridable for mock server tests).
    pub upload_base_url: String,
    /// Network timeout, retry, backoff, and concurrency policy.
    pub network: NetworkPolicy,
    /// Use soft-delete (`trashed = true`) instead of permanent deletion (default: `true`).
    pub trash_on_delete: bool,
}

impl GoogleDriveConfig {
    /// Builds a production configuration targeting official Google Drive v3 endpoints.
    #[must_use]
    pub fn production(
        id: ProviderId,
        display_name: impl Into<String>,
        credential_id: CredentialId,
        oauth_client: OAuthClientConfig,
        scope: GoogleDriveScope,
    ) -> Self {
        Self {
            id,
            display_name: display_name.into(),
            credential_id,
            oauth_client,
            scope,
            drive_id: None,
            root_folder_id: "root".to_owned(),
            api_base_url: GOOGLE_DRIVE_API_BASE.to_owned(),
            upload_base_url: GOOGLE_DRIVE_UPLOAD_BASE.to_owned(),
            network: NetworkPolicy::default(),
            trash_on_delete: true,
        }
    }
}

/// Google account identity returned from Drive `about.get`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleAccountIdentity {
    /// Primary email address if exposed.
    pub email: Option<String>,
    /// Account display name if exposed.
    pub display_name: Option<String>,
    /// Stable Drive permission ID for duplicate-account detection.
    pub permission_id: Option<String>,
}

/// Multi-account Google Drive provider implementing [`StorageProvider`].
pub struct GoogleDriveProvider {
    cfg: GoogleDriveConfig,
    http: reqwest::Client,
    tokens: TokenManager,
    limiter: Arc<Semaphore>,
    capabilities: ProviderCapabilities,
}

impl GoogleDriveProvider {
    /// Creates a new Google Drive provider backed by `tokens` and `cfg`.
    #[must_use]
    pub fn new(cfg: GoogleDriveConfig, http: reqwest::Client, tokens: TokenManager) -> Self {
        let limiter = cfg.network.concurrency_limiter();
        let capabilities = ProviderCapabilities {
            read: true,
            write: true,
            list: true,
            stat: true,
            create_dir: true,
            delete: true,
            copy: true,
            rename: true,
            range_read: true,
            resumable_upload: false,
            multipart_upload: true,
            server_side_copy: true,
            file_versioning: false,
            trash_recovery: cfg.trash_on_delete,
            change_notifications: false,
            auth_refresh: true,
            quota_reporting: true,
            stable_file_ids: true,
        };
        Self {
            cfg,
            http,
            tokens,
            limiter,
            capabilities,
        }
    }

    /// Retrieves the authenticated Google account identity and shared quota snapshot.
    pub async fn fetch_about(&self) -> DriveQuiltResult<(GoogleAccountIdentity, QuotaInfo)> {
        let url = format!(
            "{}/about?fields=user(emailAddress,displayName,permissionId),storageQuota(limit,usage,usageInDrive,usageInDriveTrash)",
            self.cfg.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .authed_request(true, |tok| self.http.get(&url).bearer_auth(tok))
            .await?;
        let raw: RawAboutResponse = resp.json().await.map_err(|e| DriveQuiltError::Io {
            context: format!("{}:about", self.cfg.id),
            message: format!("invalid Drive about JSON: {e}"),
        })?;

        let identity = GoogleAccountIdentity {
            email: raw.user.as_ref().and_then(|u| u.email_address.clone()),
            display_name: raw.user.as_ref().and_then(|u| u.display_name.clone()),
            permission_id: raw.user.as_ref().and_then(|u| u.permission_id.clone()),
        };

        let quota = match raw.storage_quota {
            None => QuotaInfo {
                total_bytes: None,
                used_bytes: None,
                available_bytes: None,
                is_shared: true,
                status: QuotaStatus::Unknown,
                retrieved_at: Some(OffsetDateTime::now_utc()),
            },
            Some(q) => {
                let total = q.limit.as_deref().and_then(|s| s.parse::<u64>().ok());
                let used = q.usage.as_deref().and_then(|s| s.parse::<u64>().ok());
                let (status, available) = match (total, used) {
                    (Some(t), Some(u)) => (QuotaStatus::Available, Some(t.saturating_sub(u))),
                    (None, Some(_)) => (QuotaStatus::Unlimited, None),
                    (Some(t), None) => (QuotaStatus::Available, Some(t)),
                    (None, None) => (QuotaStatus::Unknown, None),
                };
                QuotaInfo {
                    total_bytes: total,
                    used_bytes: used,
                    available_bytes: available,
                    is_shared: true,
                    status,
                    retrieved_at: Some(OffsetDateTime::now_utc()),
                }
            }
        };

        Ok((identity, quota))
    }

    async fn authed_request<F>(
        &self,
        idempotent: bool,
        mut make_req: F,
    ) -> DriveQuiltResult<reqwest::Response>
    where
        F: FnMut(&str) -> reqwest::RequestBuilder,
    {
        let cancel = CancellationToken::new();
        let mut refreshed_once = false;

        loop {
            let access = self
                .tokens
                .get_valid_access_token(&self.cfg.credential_id, &self.cfg.oauth_client)
                .await
                .map_err(|e| map_auth_error(self.cfg.id.as_str(), &e))?;

            let res = execute_with_retry(
                &self.cfg.network,
                &self.limiter,
                &cancel,
                idempotent,
                || {
                    let req =
                        make_req(access.expose_secret()).timeout(self.cfg.network.request_timeout);
                    let pid = self.cfg.id.clone();
                    async move {
                        let resp = req.send().await.map_err(|e| {
                            (
                                FailureClass::Transient,
                                DriveQuiltError::ProviderUnavailable {
                                    provider: pid.to_string(),
                                    reason: e.to_string(),
                                },
                            )
                        })?;
                        let status = resp.status();
                        if status.is_success() {
                            return Ok(resp);
                        }
                        let class = classify_http_status(status, resp.headers());
                        let body = resp.text().await.unwrap_or_default();
                        let err = map_drive_http_error(pid.as_str(), status, &body);
                        Err((class, err))
                    }
                },
            )
            .await;

            match res {
                Ok(resp) => return Ok(resp),
                Err((FailureClass::AuthExpired, _)) if !refreshed_once => {
                    refreshed_once = true;
                    self.tokens
                        .force_refresh(&self.cfg.credential_id, &self.cfg.oauth_client)
                        .await
                        .map_err(|e| map_auth_error(self.cfg.id.as_str(), &e))?;
                }
                Err((_, err)) => return Err(err),
            }
        }
    }

    /// Lists all direct non-trashed children inside `parent_id`, handling `pageToken` pagination.
    async fn list_children_by_id(&self, parent_id: &str) -> DriveQuiltResult<Vec<RawDriveFile>> {
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let escaped = escape_drive_query(parent_id);
            let q = format!("'{escaped}' in parents and trashed = false");
            let mut url = url::Url::parse(&format!(
                "{}/files",
                self.cfg.api_base_url.trim_end_matches('/')
            ))
            .map_err(|e| DriveQuiltError::InvalidConfig {
                reason: format!("invalid Drive API URL: {e}"),
            })?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs
                    .append_pair("q", &q)
                    .append_pair("pageSize", &DEFAULT_PAGE_SIZE.to_string())
                    .append_pair(
                        "fields",
                        "nextPageToken,files(id,name,mimeType,size,modifiedTime,md5Checksum,trashed,shared)",
                    )
                    .append_pair("supportsAllDrives", "true")
                    .append_pair("includeItemsFromAllDrives", "true");
                if let Some(drive_id) = &self.cfg.drive_id {
                    pairs
                        .append_pair("corpora", "drive")
                        .append_pair("driveId", drive_id);
                }
                if let Some(tok) = &page_token {
                    pairs.append_pair("pageToken", tok);
                }
            }
            let url_str = url.to_string();
            let resp = self
                .authed_request(true, |tok| self.http.get(&url_str).bearer_auth(tok))
                .await?;
            let page: RawFileList = resp.json().await.map_err(|e| DriveQuiltError::Io {
                context: format!("{}:list", self.cfg.id),
                message: format!("invalid Drive file list JSON: {e}"),
            })?;
            all.extend(page.files);
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(tok) => page_token = Some(tok),
                None => break,
            }
        }
        Ok(all)
    }

    /// Resolves a `ProviderPath` to a single unambiguous Drive file, returning an explicit
    /// error if duplicate filenames exist at any segment along the path.
    async fn resolve_unique(&self, path: &ProviderPath) -> DriveQuiltResult<ResolvedDriveEntry> {
        if path.is_root() {
            return Ok(ResolvedDriveEntry::Root(self.cfg.root_folder_id.clone()));
        }

        let mut current_id = self.cfg.root_folder_id.clone();
        let segs: Vec<&str> = path.segments().collect();
        for (idx, seg) in segs.iter().enumerate() {
            let children = self.list_children_by_id(&current_id).await?;
            let matches: Vec<RawDriveFile> = children
                .into_iter()
                .filter(|f| f.name == *seg && !f.trashed.unwrap_or(false))
                .collect();

            match matches.len() {
                0 => {
                    return Err(DriveQuiltError::NotFound {
                        path: path.to_string(),
                    });
                }
                1 => {
                    let Some(file) = matches.into_iter().next() else {
                        return Err(DriveQuiltError::NotFound {
                            path: path.to_string(),
                        });
                    };
                    if idx + 1 == segs.len() {
                        return Ok(ResolvedDriveEntry::File(file));
                    }
                    if file.mime_type != FOLDER_MIME {
                        return Err(DriveQuiltError::NotADirectory {
                            path: path.to_string(),
                        });
                    }
                    current_id = file.id;
                }
                n => {
                    return Err(DriveQuiltError::InvalidProviderPath {
                        path: path.to_string(),
                        reason: format!(
                            "ambiguous Google Drive path: found {n} items named '{seg}' in the same folder; refusing to guess target"
                        ),
                    });
                }
            }
        }
        Err(DriveQuiltError::NotFound {
            path: path.to_string(),
        })
    }

    async fn resolve_parent_and_name(
        &self,
        path: &ProviderPath,
    ) -> DriveQuiltResult<(String, String)> {
        let Some(name) = path.file_name() else {
            return Err(DriveQuiltError::InvalidProviderPath {
                path: path.to_string(),
                reason: "root path has no filename".to_owned(),
            });
        };
        let parent = path.parent().unwrap_or_default();
        let parent_id = match self.resolve_unique(&parent).await? {
            ResolvedDriveEntry::Root(id) => id,
            ResolvedDriveEntry::File(f) if f.mime_type == FOLDER_MIME => f.id,
            ResolvedDriveEntry::File(_) => {
                return Err(DriveQuiltError::NotADirectory {
                    path: parent.to_string(),
                });
            }
        };
        Ok((parent_id, name.to_owned()))
    }

    async fn create_folder_child(
        &self,
        parent_id: &str,
        name: &str,
    ) -> DriveQuiltResult<RawDriveFile> {
        let url = format!(
            "{}/files?supportsAllDrives=true&fields=id,name,mimeType,modifiedTime",
            self.cfg.api_base_url.trim_end_matches('/')
        );
        let payload = serde_json::json!({
            "name": name,
            "mimeType": FOLDER_MIME,
            "parents": [parent_id],
        });
        let resp = self
            .authed_request(false, |tok| {
                self.http.post(&url).bearer_auth(tok).json(&payload)
            })
            .await?;
        resp.json().await.map_err(|e| DriveQuiltError::Io {
            context: format!("{}:mkdir", self.cfg.id),
            message: format!("invalid create folder JSON: {e}"),
        })
    }

    async fn upload_multipart(
        &self,
        parent_id: &str,
        name: &str,
        existing_id: Option<&str>,
        data: Bytes,
        path: &ProviderPath,
    ) -> DriveQuiltResult<EntryMetadata> {
        let (method_patch, url) = match existing_id {
            Some(id) => (
                true,
                format!(
                    "{}/files/{id}?uploadType=multipart&supportsAllDrives=true&fields=id,name,mimeType,size,modifiedTime,md5Checksum",
                    self.cfg.upload_base_url.trim_end_matches('/')
                ),
            ),
            None => (
                false,
                format!(
                    "{}/files?uploadType=multipart&supportsAllDrives=true&fields=id,name,mimeType,size,modifiedTime,md5Checksum",
                    self.cfg.upload_base_url.trim_end_matches('/')
                ),
            ),
        };
        let meta_json = if method_patch {
            serde_json::json!({ "name": name })
        } else {
            serde_json::json!({ "name": name, "parents": [parent_id] })
        };
        let meta_bytes = meta_json.to_string();

        let resp = self
            .authed_request(method_patch, |tok| {
                let form = reqwest::multipart::Form::new()
                    .part(
                        "metadata",
                        reqwest::multipart::Part::text(meta_bytes.clone())
                            .mime_str("application/json")
                            .unwrap_or_else(|_| reqwest::multipart::Part::text(meta_bytes.clone())),
                    )
                    .part(
                        "file",
                        reqwest::multipart::Part::bytes(data.to_vec())
                            .mime_str("application/octet-stream")
                            .unwrap_or_else(|_| reqwest::multipart::Part::bytes(data.to_vec())),
                    );
                let builder = if method_patch {
                    self.http.patch(&url)
                } else {
                    self.http.post(&url)
                };
                builder.bearer_auth(tok).multipart(form)
            })
            .await?;

        let raw: RawDriveFile = resp.json().await.map_err(|e| DriveQuiltError::Io {
            context: format!("{}:upload", self.cfg.id),
            message: format!("invalid upload response JSON: {e}"),
        })?;
        Ok(raw_to_metadata(path, &raw))
    }
}

struct DriveBufferWriter {
    provider: Arc<GoogleDriveProvider>,
    parent_id: String,
    name: String,
    existing_id: Option<String>,
    path: ProviderPath,
    buf: Vec<u8>,
}

#[async_trait]
impl StorageWriter for DriveBufferWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        self.buf.extend_from_slice(&chunk);
        Ok(())
    }

    async fn finish(self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        self.provider
            .upload_multipart(
                &self.parent_id,
                &self.name,
                self.existing_id.as_deref(),
                Bytes::from(self.buf),
                &self.path,
            )
            .await
    }

    async fn abort(self: Box<Self>) -> DriveQuiltResult<()> {
        // Nothing was sent until multipart finish().
        Ok(())
    }
}

#[async_trait]
impl StorageProvider for GoogleDriveProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let drive_label = self.cfg.drive_id.as_deref().map_or("My Drive", |d| d);
        ProviderDescriptor {
            id: self.cfg.id.clone(),
            display_name: self.cfg.display_name.clone(),
            kind: ProviderKind::GoogleDrive,
            capabilities: self.capabilities,
            location: format!("gdrive://{drive_label} ({})", self.cfg.scope.as_uri()),
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities
    }

    async fn health(&self) -> ProviderHealth {
        match self.fetch_about().await {
            Ok(_) => ProviderHealth::Online,
            Err(DriveQuiltError::ProviderUnavailable { reason, .. })
                if reason.contains("re-authentication") =>
            {
                ProviderHealth::NeedsReauth
            }
            Err(err) => ProviderHealth::Degraded {
                reason: err.to_string(),
            },
        }
    }

    async fn quota(&self) -> DriveQuiltResult<QuotaInfo> {
        let (_, quota) = self.fetch_about().await?;
        Ok(quota)
    }

    async fn list(&self, path: &ProviderPath) -> DriveQuiltResult<Vec<EntryMetadata>> {
        let folder_id = match self.resolve_unique(path).await? {
            ResolvedDriveEntry::Root(id) => id,
            ResolvedDriveEntry::File(f) if f.mime_type == FOLDER_MIME => f.id,
            ResolvedDriveEntry::File(_) => {
                return Err(DriveQuiltError::NotADirectory {
                    path: path.to_string(),
                });
            }
        };

        let files = self.list_children_by_id(&folder_id).await?;
        let mut entries = Vec::with_capacity(files.len());
        for f in files {
            if f.trashed.unwrap_or(false) {
                continue;
            }
            let child_path = path.join(&f.name).unwrap_or_else(|_| path.clone());
            entries.push(raw_to_metadata(&child_path, &f));
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    async fn stat(&self, path: &ProviderPath) -> DriveQuiltResult<EntryMetadata> {
        match self.resolve_unique(path).await? {
            ResolvedDriveEntry::Root(id) => Ok(EntryMetadata {
                name: "/".to_owned(),
                path: ProviderPath::root(),
                kind: EntryKind::Directory,
                size_bytes: None,
                modified_at: None,
                content_type: Some(FOLDER_MIME.to_owned()),
                etag: None,
                checksum: None,
                file_id: None,
                dir_id: DirId::new(id).ok(),
            }),
            ResolvedDriveEntry::File(f) => Ok(raw_to_metadata(path, &f)),
        }
    }

    async fn exists(&self, path: &ProviderPath) -> DriveQuiltResult<bool> {
        match self.resolve_unique(path).await {
            Ok(_) => Ok(true),
            Err(DriveQuiltError::NotFound { .. }) => Ok(false),
            Err(err) => Err(err),
        }
    }

    async fn create_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        if path.is_root() {
            return Ok(());
        }
        let mut parent_id = self.cfg.root_folder_id.clone();
        for seg in path.segments() {
            let children = self.list_children_by_id(&parent_id).await?;
            let existing: Vec<RawDriveFile> = children
                .into_iter()
                .filter(|f| {
                    f.name == seg && f.mime_type == FOLDER_MIME && !f.trashed.unwrap_or(false)
                })
                .collect();
            match existing.len() {
                0 => {
                    let created = self.create_folder_child(&parent_id, seg).await?;
                    parent_id = created.id;
                }
                1 => {
                    if let Some(f) = existing.into_iter().next() {
                        parent_id = f.id;
                    }
                }
                n => {
                    return Err(DriveQuiltError::InvalidProviderPath {
                        path: path.to_string(),
                        reason: format!("ambiguous folder '{seg}': found {n} duplicates"),
                    });
                }
            }
        }
        Ok(())
    }

    async fn read_stream(
        &self,
        path: &ProviderPath,
        range: Option<Range<u64>>,
    ) -> DriveQuiltResult<BoxByteStream> {
        let file = match self.resolve_unique(path).await? {
            ResolvedDriveEntry::Root(_) => {
                return Err(DriveQuiltError::IsADirectory {
                    path: path.to_string(),
                });
            }
            ResolvedDriveEntry::File(f) => f,
        };
        if file.mime_type == FOLDER_MIME {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }
        if file.mime_type.starts_with(GOOGLE_APPS_PREFIX) {
            return Err(DriveQuiltError::UnsupportedOperation {
                provider: self.cfg.id.to_string(),
                operation: format!(
                    "cannot raw-read Google Workspace virtual document ({}); export required",
                    file.mime_type
                ),
            });
        }

        let url = format!(
            "{}/files/{}?alt=media&supportsAllDrives=true",
            self.cfg.api_base_url.trim_end_matches('/'),
            file.id
        );
        let range_header = range.map(|r| {
            let end_inclusive = r.end.saturating_sub(1);
            format!("bytes={}-{end_inclusive}", r.start)
        });

        let resp = self
            .authed_request(true, |tok| {
                let mut req = self.http.get(&url).bearer_auth(tok);
                if let Some(rh) = &range_header {
                    req = req.header(reqwest::header::RANGE, rh);
                }
                req
            })
            .await?;

        let pid = self.cfg.id.to_string();
        let p_str = path.to_string();
        let mapped = resp.bytes_stream().map(move |item| {
            item.map_err(|e| DriveQuiltError::Io {
                context: format!("{pid}:{p_str}"),
                message: e.to_string(),
            })
        });
        Ok(Box::pin(mapped))
    }

    async fn read_range(&self, path: &ProviderPath, range: Range<u64>) -> DriveQuiltResult<Bytes> {
        if range.start > range.end {
            return Err(DriveQuiltError::InvalidRange {
                path: path.to_string(),
                reason: format!("start ({}) exceeds end ({})", range.start, range.end),
            });
        }
        if range.start == range.end {
            return Ok(Bytes::new());
        }
        let mut stream = self.read_stream(path, Some(range)).await?;
        let mut out = Vec::new();
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk?);
        }
        Ok(Bytes::from(out))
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
        let (parent_id, name) = self.resolve_parent_and_name(path).await?;
        let existing_id = match self.resolve_unique(path).await {
            Ok(ResolvedDriveEntry::File(f)) => {
                if f.mime_type == FOLDER_MIME {
                    return Err(DriveQuiltError::IsADirectory {
                        path: path.to_string(),
                    });
                }
                if overwrite == OverwritePolicy::Overwrite {
                    return Err(DriveQuiltError::UnsupportedOperation {
                        provider: self.cfg.id.to_string(),
                        operation:
                            "Google Drive upload with overwrite; choose a different destination name"
                                .to_owned(),
                    });
                }
                return Err(DriveQuiltError::AlreadyExists {
                    path: path.to_string(),
                });
            }
            Ok(ResolvedDriveEntry::Root(_)) => {
                return Err(DriveQuiltError::IsADirectory {
                    path: path.to_string(),
                });
            }
            Err(DriveQuiltError::NotFound { .. }) => None,
            Err(err) => return Err(err),
        };

        Ok(Box::new(DriveBufferWriter {
            provider: Arc::new(Self::new(
                self.cfg.clone(),
                self.http.clone(),
                self.tokens.clone(),
            )),
            parent_id,
            name,
            existing_id,
            path: path.clone(),
            buf: Vec::new(),
        }))
    }

    async fn delete_file(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let file = match self.resolve_unique(path).await? {
            ResolvedDriveEntry::Root(_) => {
                return Err(DriveQuiltError::IsADirectory {
                    path: path.to_string(),
                });
            }
            ResolvedDriveEntry::File(f) => f,
        };
        if file.mime_type == FOLDER_MIME {
            return Err(DriveQuiltError::IsADirectory {
                path: path.to_string(),
            });
        }

        if self.cfg.trash_on_delete {
            let url = format!(
                "{}/files/{}?supportsAllDrives=true",
                self.cfg.api_base_url.trim_end_matches('/'),
                file.id
            );
            let body = serde_json::json!({ "trashed": true });
            let _ = self
                .authed_request(true, |tok| {
                    self.http.patch(&url).bearer_auth(tok).json(&body)
                })
                .await?;
        } else {
            let url = format!(
                "{}/files/{}?supportsAllDrives=true",
                self.cfg.api_base_url.trim_end_matches('/'),
                file.id
            );
            let _ = self
                .authed_request(true, |tok| self.http.delete(&url).bearer_auth(tok))
                .await?;
        }
        Ok(())
    }

    async fn delete_empty_dir(&self, path: &ProviderPath) -> DriveQuiltResult<()> {
        let file = match self.resolve_unique(path).await? {
            ResolvedDriveEntry::Root(_) => {
                return Err(DriveQuiltError::PermissionDenied {
                    path: path.to_string(),
                });
            }
            ResolvedDriveEntry::File(f) => f,
        };
        if file.mime_type != FOLDER_MIME {
            return Err(DriveQuiltError::NotADirectory {
                path: path.to_string(),
            });
        }
        let children = self.list_children_by_id(&file.id).await?;
        if !children.is_empty() {
            return Err(DriveQuiltError::DirectoryNotEmpty {
                path: path.to_string(),
            });
        }
        let url = format!(
            "{}/files/{}?supportsAllDrives=true",
            self.cfg.api_base_url.trim_end_matches('/'),
            file.id
        );
        if self.cfg.trash_on_delete {
            let body = serde_json::json!({ "trashed": true });
            let _ = self
                .authed_request(true, |tok| {
                    self.http.patch(&url).bearer_auth(tok).json(&body)
                })
                .await?;
        } else {
            let _ = self
                .authed_request(true, |tok| self.http.delete(&url).bearer_auth(tok))
                .await?;
        }
        Ok(())
    }

    async fn copy(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<EntryMetadata> {
        let src = match self.resolve_unique(from).await? {
            ResolvedDriveEntry::Root(_) => {
                return Err(DriveQuiltError::IsADirectory {
                    path: from.to_string(),
                });
            }
            ResolvedDriveEntry::File(f) => f,
        };
        if self.exists(to).await? {
            match overwrite {
                OverwritePolicy::Fail => {
                    return Err(DriveQuiltError::AlreadyExists {
                        path: to.to_string(),
                    });
                }
                OverwritePolicy::Skip => return self.stat(to).await,
                OverwritePolicy::Overwrite => {
                    return Err(DriveQuiltError::UnsupportedOperation {
                        provider: self.cfg.id.to_string(),
                        operation:
                            "Google Drive copy with overwrite; choose a different destination name"
                                .to_owned(),
                    });
                }
            }
        }
        let (parent_id, name) = self.resolve_parent_and_name(to).await?;
        let url = format!(
            "{}/files/{}/copy?supportsAllDrives=true&fields=id,name,mimeType,size,modifiedTime,md5Checksum",
            self.cfg.api_base_url.trim_end_matches('/'),
            src.id
        );
        let payload = serde_json::json!({
            "name": name,
            "parents": [parent_id],
        });
        let resp = self
            .authed_request(false, |tok| {
                self.http.post(&url).bearer_auth(tok).json(&payload)
            })
            .await?;
        let raw: RawDriveFile = resp.json().await.map_err(|e| DriveQuiltError::Io {
            context: format!("{}:copy", self.cfg.id),
            message: format!("invalid copy response JSON: {e}"),
        })?;
        Ok(raw_to_metadata(to, &raw))
    }

    async fn rename(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<()> {
        let src = match self.resolve_unique(from).await? {
            ResolvedDriveEntry::Root(_) => {
                return Err(DriveQuiltError::PermissionDenied {
                    path: from.to_string(),
                });
            }
            ResolvedDriveEntry::File(f) => f,
        };
        if from == to {
            return Ok(());
        }
        if from.parent() != to.parent() {
            return Err(DriveQuiltError::UnsupportedOperation {
                provider: self.cfg.id.to_string(),
                operation: "Google Drive move between folders".to_owned(),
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
                OverwritePolicy::Overwrite => {
                    return Err(DriveQuiltError::UnsupportedOperation {
                        provider: self.cfg.id.to_string(),
                        operation:
                            "Google Drive rename with overwrite; choose a different destination name"
                                .to_owned(),
                    });
                }
            }
        }
        let (_, new_name) = self.resolve_parent_and_name(to).await?;
        let url = format!(
            "{}/files/{}?supportsAllDrives=true&fields=id,name",
            self.cfg.api_base_url.trim_end_matches('/'),
            src.id
        );
        let payload = serde_json::json!({ "name": new_name });
        let _ = self
            .authed_request(true, |tok| {
                self.http.patch(&url).bearer_auth(tok).json(&payload)
            })
            .await?;
        Ok(())
    }
}

enum ResolvedDriveEntry {
    Root(String),
    File(RawDriveFile),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAboutResponse {
    user: Option<RawDriveUser>,
    storage_quota: Option<RawStorageQuota>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDriveUser {
    email_address: Option<String>,
    display_name: Option<String>,
    permission_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStorageQuota {
    limit: Option<String>,
    usage: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFileList {
    next_page_token: Option<String>,
    #[serde(default)]
    files: Vec<RawDriveFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDriveFile {
    id: String,
    name: String,
    mime_type: String,
    size: Option<String>,
    modified_time: Option<String>,
    md5_checksum: Option<String>,
    trashed: Option<bool>,
}

fn raw_to_metadata(path: &ProviderPath, f: &RawDriveFile) -> EntryMetadata {
    let kind = if f.mime_type == FOLDER_MIME {
        EntryKind::Directory
    } else if f.mime_type.starts_with(GOOGLE_APPS_PREFIX) {
        EntryKind::VirtualDocument
    } else {
        EntryKind::File
    };
    let size_bytes = if kind == EntryKind::File {
        f.size.as_deref().and_then(|s| s.parse::<u64>().ok())
    } else {
        None
    };
    let modified_at = f.modified_time.as_deref().and_then(|s| {
        OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
    });
    let checksum = f
        .md5_checksum
        .as_deref()
        .map(|m| Checksum::new(ChecksumAlgorithm::Md5, m));

    EntryMetadata {
        name: f.name.clone(),
        path: path.clone(),
        kind,
        size_bytes,
        modified_at,
        content_type: Some(f.mime_type.clone()),
        etag: None,
        checksum,
        file_id: if kind == EntryKind::Directory {
            None
        } else {
            FileId::new(&f.id).ok()
        },
        dir_id: if kind == EntryKind::Directory {
            DirId::new(&f.id).ok()
        } else {
            None
        },
    }
}

fn escape_drive_query(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\'', "\\'")
}

fn map_auth_error(provider: &str, err: &drivequilt_auth::AuthError) -> DriveQuiltError {
    match err {
        drivequilt_auth::AuthError::NeedsReauth(reason)
        | drivequilt_auth::AuthError::ConsentDenied(reason) => {
            DriveQuiltError::ProviderUnavailable {
                provider: provider.to_owned(),
                reason: format!("re-authentication required: {reason}"),
            }
        }
        drivequilt_auth::AuthError::CredentialNotFound(_) => DriveQuiltError::ProviderUnavailable {
            provider: provider.to_owned(),
            reason: "re-authentication required: no stored credentials".to_owned(),
        },
        drivequilt_auth::AuthError::TransientNetwork(reason) => {
            DriveQuiltError::ProviderUnavailable {
                provider: provider.to_owned(),
                reason: reason.clone(),
            }
        }
        other => DriveQuiltError::Internal(format!("auth error for '{provider}': {other}")),
    }
}

fn map_drive_http_error(
    provider: &str,
    status: reqwest::StatusCode,
    body: &str,
) -> DriveQuiltError {
    let lower = body.to_ascii_lowercase();
    if status == reqwest::StatusCode::NOT_FOUND {
        return DriveQuiltError::NotFound {
            path: provider.to_owned(),
        };
    }
    if status == reqwest::StatusCode::FORBIDDEN
        && (lower.contains("storagequotaexceeded") || lower.contains("quota exceeded"))
    {
        return DriveQuiltError::StorageExhausted {
            provider: provider.to_owned(),
            reason: "Google Drive storage quota exceeded".to_owned(),
        };
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return DriveQuiltError::ProviderUnavailable {
            provider: provider.to_owned(),
            reason: "re-authentication required: HTTP 401".to_owned(),
        };
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        return DriveQuiltError::PermissionDenied {
            path: provider.to_owned(),
        };
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return DriveQuiltError::ProviderUnavailable {
            provider: provider.to_owned(),
            reason: "rate limited by Google Drive API (HTTP 429)".to_owned(),
        };
    }
    DriveQuiltError::Io {
        context: format!("{provider}:http_{}", status.as_u16()),
        message: if body.len() > 240 {
            format!("{}...", &body[..240])
        } else {
            body.to_owned()
        },
    }
}
