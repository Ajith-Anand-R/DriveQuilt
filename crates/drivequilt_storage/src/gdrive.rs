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
/// Google Drive resumable upload chunks (except the final chunk) must be multiples of `256 KiB`.
const RESUMABLE_GRANULARITY: usize = 256 * 1024;
/// Bounded in-memory buffer size for Google Drive resumable uploads (`4 MiB` = 16 × `256 KiB`).
pub const GOOGLE_DRIVE_UPLOAD_CHUNK_SIZE: usize = 16 * RESUMABLE_GRANULARITY;
/// Official Google Drive per-file upload limit (`5 TiB`).
pub const GOOGLE_DRIVE_MAX_UPLOAD_BYTES: u64 = 5 * 1024 * 1024 * 1024 * 1024;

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
            create_no_replace: false,
            list: true,
            stat: true,
            create_dir: true,
            delete: true,
            copy: true,
            rename: true,
            range_read: true,
            resumable_upload: true,
            multipart_upload: false,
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

    /// Initiates a Google Drive v3 resumable upload session and returns the session URI.
    async fn start_resumable_upload(
        &self,
        parent_id: &str,
        name: &str,
    ) -> DriveQuiltResult<String> {
        let url = format!(
            "{}/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,mimeType,size,modifiedTime,md5Checksum",
            self.cfg.upload_base_url.trim_end_matches('/')
        );
        let meta_json = serde_json::json!({ "name": name, "parents": [parent_id] });

        let resp = self
            .authed_request(false, |tok| {
                self.http
                    .post(&url)
                    .bearer_auth(tok)
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/json; charset=UTF-8",
                    )
                    .header("X-Upload-Content-Type", "application/octet-stream")
                    .json(&meta_json)
            })
            .await?;

        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DriveQuiltError::Io {
                context: format!("{}:resumable_init", self.cfg.id),
                message: "Google Drive resumable upload response missing Location header"
                    .to_owned(),
            })?;
        Ok(location.to_owned())
    }

    /// Uploads a single bounded chunk to an active resumable upload session.
    ///
    /// When `final_total` is `None`, the server is expected to respond with
    /// `308 Resume Incomplete` (and optionally a `Range: bytes=0-<last>` header).
    /// When `final_total` is `Some(total)`, the server must commit the file and
    /// respond with `200`/`201` containing the created file metadata JSON.
    async fn upload_resumable_chunk(
        &self,
        session_url: &str,
        start: u64,
        data: Bytes,
        final_total: Option<u64>,
        path: &ProviderPath,
    ) -> DriveQuiltResult<ResumableChunkOutcome> {
        let len = data.len() as u64;
        let content_range = match final_total {
            Some(total) if len == 0 => format!("bytes */{total}"),
            Some(total) => format!("bytes {start}-{}/{total}", start + len - 1),
            None => format!("bytes {start}-{}/*", start + len - 1),
        };
        let cancel = CancellationToken::new();
        let mut refreshed_once = false;
        let mut offset_in_chunk: u64 = 0;

        loop {
            let access = self
                .tokens
                .get_valid_access_token(&self.cfg.credential_id, &self.cfg.oauth_client)
                .await
                .map_err(|e| map_auth_error(self.cfg.id.as_str(), &e))?;

            let slice_start = usize::try_from(offset_in_chunk).unwrap_or(data.len());
            let chunk_slice = data.slice(slice_start..);
            let slice_start_byte = start.saturating_add(offset_in_chunk);
            let slice_len = chunk_slice.len() as u64;
            let range_hdr = if offset_in_chunk == 0 {
                content_range.clone()
            } else {
                match final_total {
                    Some(total) if slice_len == 0 => format!("bytes */{total}"),
                    Some(total) => {
                        format!(
                            "bytes {slice_start_byte}-{}/{total}",
                            slice_start_byte + slice_len - 1
                        )
                    }
                    None => format!(
                        "bytes {slice_start_byte}-{}/*",
                        slice_start_byte + slice_len - 1
                    ),
                }
            };

            let res = execute_with_retry(&self.cfg.network, &self.limiter, &cancel, true, || {
                let body = chunk_slice.clone();
                let req = self
                    .http
                    .put(session_url)
                    .bearer_auth(access.expose_secret())
                    .header(reqwest::header::CONTENT_LENGTH, slice_len)
                    .header(reqwest::header::CONTENT_RANGE, range_hdr.clone())
                    .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                    .body(body)
                    .timeout(self.cfg.network.request_timeout);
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
                    if status == reqwest::StatusCode::PERMANENT_REDIRECT || status.as_u16() == 308 {
                        let acked = parse_range_header_end(resp.headers());
                        return Ok(RawChunkReply::Incomplete { acked_end: acked });
                    }
                    if status.is_success() {
                        let raw: RawDriveFile = resp.json().await.map_err(|e| {
                            (
                                FailureClass::Permanent,
                                DriveQuiltError::Io {
                                    context: format!("{pid}:resumable_finish"),
                                    message: format!("invalid upload response JSON: {e}"),
                                },
                            )
                        })?;
                        return Ok(RawChunkReply::Complete(Box::new(raw)));
                    }
                    let class = classify_http_status(status, resp.headers());
                    let body = resp.text().await.unwrap_or_default();
                    let err = if status == reqwest::StatusCode::GONE {
                        DriveQuiltError::TransferInterrupted {
                            bytes_transferred: slice_start_byte,
                            reason: "Google Drive resumable upload session expired (HTTP 410)"
                                .to_owned(),
                        }
                    } else {
                        map_drive_http_error(pid.as_str(), status, &body)
                    };
                    Err((class, err))
                }
            })
            .await;

            match res {
                Ok(RawChunkReply::Incomplete { acked_end }) => {
                    if let Some(end_byte) = acked_end {
                        let next_byte = end_byte.saturating_add(1);
                        let target_end = start.saturating_add(len);
                        if final_total.is_none() && next_byte < target_end && next_byte >= start {
                            offset_in_chunk = next_byte - start;
                            continue;
                        }
                        return Ok(ResumableChunkOutcome::Incomplete(next_byte));
                    }
                    return Ok(ResumableChunkOutcome::Incomplete(start.saturating_add(len)));
                }
                Ok(RawChunkReply::Complete(raw)) => {
                    return Ok(ResumableChunkOutcome::Complete(Box::new(raw_to_metadata(
                        path, &raw,
                    ))));
                }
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

    async fn abort_resumable_upload(&self, session_url: &str) {
        let mut req = self.http.delete(session_url);
        if let Ok(tok) = self
            .tokens
            .get_valid_access_token(&self.cfg.credential_id, &self.cfg.oauth_client)
            .await
        {
            req = req.bearer_auth(tok.expose_secret());
        }
        if let Err(err) = req.timeout(self.cfg.network.request_timeout).send().await {
            tracing::warn!(
                provider = %self.cfg.id,
                error = %err,
                "failed to cancel Google Drive resumable upload session"
            );
        }
    }
}

enum RawChunkReply {
    Incomplete { acked_end: Option<u64> },
    Complete(Box<RawDriveFile>),
}

enum ResumableChunkOutcome {
    Incomplete(u64),
    Complete(Box<EntryMetadata>),
}

/// Parses `Range: bytes=0-<end>` from a `308 Resume Incomplete` response.
fn parse_range_header_end(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let val = headers.get(reqwest::header::RANGE)?.to_str().ok()?;
    let spec = val.strip_prefix("bytes=")?;
    let (_, end) = spec.split_once('-')?;
    end.trim().parse::<u64>().ok()
}

/// Bounded-memory streaming writer backed by Google Drive REST API v3 resumable uploads.
///
/// Buffers at most `GOOGLE_DRIVE_UPLOAD_CHUNK_SIZE` (4 MiB) plus the currently arriving
/// chunk before flushing aligned `256 KiB`-multiple slices via `PUT Content-Range`.
/// Holds back the trailing slice until `finish()` so the final request carries the
/// exact total length.
struct DriveResumableWriter {
    provider: Arc<GoogleDriveProvider>,
    parent_id: String,
    name: String,
    path: ProviderPath,
    session_url: Option<String>,
    buf: bytes::BytesMut,
    uploaded_bytes: u64,
    chunk_size: usize,
}

impl DriveResumableWriter {
    async fn ensure_session(&mut self) -> DriveQuiltResult<String> {
        if let Some(url) = &self.session_url {
            return Ok(url.clone());
        }
        let url = self
            .provider
            .start_resumable_upload(&self.parent_id, &self.name)
            .await?;
        self.session_url = Some(url.clone());
        Ok(url)
    }

    async fn flush_full_chunks(&mut self) -> DriveQuiltResult<()> {
        // Strictly `>` so at least 1 byte remains in `buf` for the final PUT carrying `/total`.
        while self.buf.len() > self.chunk_size {
            let session_url = self.ensure_session().await?;
            let chunk = self.buf.split_to(self.chunk_size).freeze();
            let start = self.uploaded_bytes;
            let expected_end = start.saturating_add(chunk.len() as u64);
            if expected_end > GOOGLE_DRIVE_MAX_UPLOAD_BYTES {
                return Err(DriveQuiltError::StorageExhausted {
                    provider: self.provider.cfg.id.to_string(),
                    reason: "file exceeds Google Drive 5 TiB per-file upload limit".to_owned(),
                });
            }
            match self
                .provider
                .upload_resumable_chunk(&session_url, start, chunk, None, &self.path)
                .await?
            {
                ResumableChunkOutcome::Incomplete(next_byte) => {
                    if next_byte != expected_end {
                        return Err(DriveQuiltError::TransferInterrupted {
                            bytes_transferred: next_byte,
                            reason: format!(
                                "resumable upload offset mismatch: expected {expected_end}, server acknowledged {next_byte}"
                            ),
                        });
                    }
                    self.uploaded_bytes = expected_end;
                }
                ResumableChunkOutcome::Complete(_) => {
                    return Err(DriveQuiltError::TransferInterrupted {
                        bytes_transferred: expected_end,
                        reason: "server finalized resumable upload unexpectedly before final chunk"
                            .to_owned(),
                    });
                }
            }
        }
        Ok(())
    }
}

#[async_trait]
impl StorageWriter for DriveResumableWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        if chunk.is_empty() {
            return Ok(());
        }
        let projected = self
            .uploaded_bytes
            .saturating_add(self.buf.len() as u64)
            .saturating_add(chunk.len() as u64);
        if projected > GOOGLE_DRIVE_MAX_UPLOAD_BYTES {
            return Err(DriveQuiltError::StorageExhausted {
                provider: self.provider.cfg.id.to_string(),
                reason: "file exceeds Google Drive 5 TiB per-file upload limit".to_owned(),
            });
        }
        self.buf.extend_from_slice(&chunk);
        self.flush_full_chunks().await
    }

    async fn finish(mut self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        self.flush_full_chunks().await?;
        let session_url = self.ensure_session().await?;
        let start = self.uploaded_bytes;
        let final_chunk = self.buf.freeze();
        let total = start.saturating_add(final_chunk.len() as u64);
        match self
            .provider
            .upload_resumable_chunk(&session_url, start, final_chunk, Some(total), &self.path)
            .await
        {
            Ok(ResumableChunkOutcome::Complete(meta)) => Ok(*meta),
            Ok(ResumableChunkOutcome::Incomplete(acked)) => {
                self.provider.abort_resumable_upload(&session_url).await;
                Err(DriveQuiltError::TransferInterrupted {
                    bytes_transferred: acked,
                    reason: "Google Drive did not finalize upload after final chunk".to_owned(),
                })
            }
            Err(err) => {
                self.provider.abort_resumable_upload(&session_url).await;
                Err(err)
            }
        }
    }

    async fn abort(self: Box<Self>) -> DriveQuiltResult<()> {
        if let Some(session_url) = self.session_url {
            self.provider.abort_resumable_upload(&session_url).await;
        }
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
        match self.resolve_unique(path).await {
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
            Err(DriveQuiltError::NotFound { .. }) => {}
            Err(err) => return Err(err),
        }

        Ok(Box::new(DriveResumableWriter {
            provider: Arc::new(Self::new(
                self.cfg.clone(),
                self.http.clone(),
                self.tokens.clone(),
            )),
            parent_id,
            name,
            path: path.clone(),
            session_url: None,
            buf: bytes::BytesMut::with_capacity(GOOGLE_DRIVE_UPLOAD_CHUNK_SIZE),
            uploaded_bytes: 0,
            chunk_size: GOOGLE_DRIVE_UPLOAD_CHUNK_SIZE,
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
