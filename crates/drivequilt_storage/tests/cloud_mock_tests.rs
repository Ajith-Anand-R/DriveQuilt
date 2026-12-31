//! Comprehensive Phase 2 integration tests using real in-process `axum` mock servers
//! for OAuth token refresh, Google Drive v3, `WebDAV`, and cloud-to-cloud transfers.

// Integration test harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Form, Json, Router};
use drivequilt_auth::{
    AuthTokenSet, CredentialId, GoogleDriveScope, InMemoryCredentialStore, OAuthClientConfig,
    TokenManager,
};
use drivequilt_core::{
    AccountId, DriveQuiltError, EntryKind, OverwritePolicy, ProviderHealth, ProviderId,
    ProviderPath, QuotaStatus, TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    DriveQuiltConfig, GdriveAccountConfig, GoogleDriveConfig, GoogleDriveProvider, LocalFsProvider,
    NetworkPolicy, StorageProvider, TransferEndpoint, WebDavConfig, WebDavProvider,
    copy_between_providers, download_to_local_file, upload_local_file,
};
use drivequilt_testkit::{read_all_bytes, temp_workspace};
use secrecy::SecretString;
use serde_json::json;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct MockFile {
    id: String,
    name: String,
    mime_type: String,
    parent: String,
    data: Vec<u8>,
    trashed: bool,
}

#[derive(Clone)]
struct ResumableSession {
    name: String,
    parent: String,
    data: Vec<u8>,
}

#[derive(Clone)]
struct MockDriveState {
    valid_token: Arc<Mutex<String>>,
    email: String,
    perm_id: String,
    quota_limit: Option<u64>,
    quota_used: u64,
    files: Arc<Mutex<HashMap<String, MockFile>>>,
    sessions: Arc<Mutex<HashMap<String, ResumableSession>>>,
    base_url: Arc<Mutex<String>>,
    next_id: Arc<AtomicUsize>,
    refresh_hits: Arc<AtomicUsize>,
    rate_limit_once: Arc<AtomicUsize>,
    revoke_refresh: Arc<std::sync::atomic::AtomicBool>,
    resumable_chunks_seen: Arc<AtomicUsize>,
    aborted_sessions: Arc<AtomicUsize>,
}

impl MockDriveState {
    fn new(token: &str, email: &str, perm_id: &str, limit: Option<u64>, used: u64) -> Self {
        Self {
            valid_token: Arc::new(Mutex::new(token.to_owned())),
            email: email.to_owned(),
            perm_id: perm_id.to_owned(),
            quota_limit: limit,
            quota_used: used,
            files: Arc::new(Mutex::new(HashMap::new())),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            base_url: Arc::new(Mutex::new(String::new())),
            next_id: Arc::new(AtomicUsize::new(1)),
            refresh_hits: Arc::new(AtomicUsize::new(0)),
            rate_limit_once: Arc::new(AtomicUsize::new(0)),
            revoke_refresh: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            resumable_chunks_seen: Arc::new(AtomicUsize::new(0)),
            aborted_sessions: Arc::new(AtomicUsize::new(0)),
        }
    }

    async fn insert(&self, name: &str, mime: &str, parent: &str, data: Vec<u8>) -> String {
        let id = format!("fid_{}", self.next_id.fetch_add(1, Ordering::SeqCst));
        self.files.lock().await.insert(
            id.clone(),
            MockFile {
                id: id.clone(),
                name: name.to_owned(),
                mime_type: mime.to_owned(),
                parent: parent.to_owned(),
                data,
                trashed: false,
            },
        );
        id
    }
}

async fn check_bearer(st: &MockDriveState, headers: &HeaderMap) -> Result<(), Response> {
    let expected = format!("Bearer {}", *st.valid_token.lock().await);
    let actual = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if actual != expected {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response());
    }
    Ok(())
}

async fn drive_about(State(st): State<MockDriveState>, headers: HeaderMap) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    if st.rate_limit_once.load(Ordering::SeqCst) > 0 {
        st.rate_limit_once.fetch_sub(1, Ordering::SeqCst);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "0")],
            Json(json!({ "error": "rate_limit" })),
        )
            .into_response();
    }
    let mut quota = json!({ "usage": st.quota_used.to_string() });
    if let Some(lim) = st.quota_limit {
        quota["limit"] = json!(lim.to_string());
    }
    Json(json!({
        "user": {
            "emailAddress": st.email,
            "displayName": "Test User",
            "permissionId": st.perm_id
        },
        "storageQuota": quota
    }))
    .into_response()
}

async fn drive_list_or_create(
    State(st): State<MockDriveState>,
    method: Method,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    if method == Method::POST {
        let val: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("untitled");
        let mime = val
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or("application/octet-stream");
        let parent = val
            .get("parents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("root");
        let id = st.insert(name, mime, parent, Vec::new()).await;
        return Json(json!({ "id": id, "name": name, "mimeType": mime })).into_response();
    }

    let query_str = q.get("q").map_or("", String::as_str);
    let parent_id = query_str.split('\'').nth(1).unwrap_or("root");
    let mut items: Vec<MockFile> = st
        .files
        .lock()
        .await
        .values()
        .filter(|f| f.parent == parent_id && !f.trashed)
        .cloned()
        .collect();
    items.sort_by(|a, b| a.id.cmp(&b.id));

    // Paginate at 2 items per page when > 2 items exist to verify pageToken handling!
    let start: usize = q.get("pageToken").and_then(|t| t.parse().ok()).unwrap_or(0);
    let page_len = 2;
    let slice: Vec<&MockFile> = items.iter().skip(start).take(page_len).collect();
    let next_token = if start + page_len < items.len() {
        Some((start + page_len).to_string())
    } else {
        None
    };

    let files_json: Vec<serde_json::Value> = slice
        .into_iter()
        .map(|f| {
            json!({
                "id": f.id,
                "name": f.name,
                "mimeType": f.mime_type,
                "size": f.data.len().to_string(),
                "trashed": f.trashed
            })
        })
        .collect();

    let mut out = json!({ "files": files_json });
    if let Some(nt) = next_token {
        out["nextPageToken"] = json!(nt);
    }
    Json(out).into_response()
}

async fn drive_file_op(
    State(st): State<MockDriveState>,
    method: Method,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    let mut files = st.files.lock().await;
    let Some(f) = files.get_mut(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match method {
        Method::GET if q.get("alt").map(String::as_str) == Some("media") => {
            if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
                && let Some(spec) = range_hdr.strip_prefix("bytes=")
                && let Some((s, e)) = spec.split_once('-')
            {
                let start: usize = s.parse().unwrap_or(0);
                let end: usize = e.parse().unwrap_or(f.data.len().saturating_sub(1));
                let bounded_end = end.min(f.data.len().saturating_sub(1));
                if start <= bounded_end && start < f.data.len() {
                    return (
                        StatusCode::PARTIAL_CONTENT,
                        Bytes::copy_from_slice(&f.data[start..=bounded_end]),
                    )
                        .into_response();
                }
            }
            (StatusCode::OK, Bytes::copy_from_slice(&f.data)).into_response()
        }
        Method::PATCH => {
            let val: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
                n.clone_into(&mut f.name);
            }
            if let Some(t) = val.get("trashed").and_then(serde_json::Value::as_bool) {
                f.trashed = t;
            }
            Json(json!({ "id": f.id, "name": f.name, "mimeType": f.mime_type })).into_response()
        }
        Method::DELETE => {
            files.remove(&id);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn drive_file_copy(
    State(st): State<MockDriveState>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(val): Json<serde_json::Value>,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    let Some(src) = st.files.lock().await.get(&id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&src.name);
    let parent = val
        .get("parents")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or(&src.parent);
    let new_id = st
        .insert(name, &src.mime_type, parent, src.data.clone())
        .await;
    Json(json!({
        "id": new_id,
        "name": name,
        "mimeType": src.mime_type,
        "size": src.data.len().to_string()
    }))
    .into_response()
}

fn parse_multipart_payload(body: &[u8]) -> (String, String, Vec<u8>) {
    // Simple extractor for tests: locate JSON metadata object and raw file part bytes.
    let s = String::from_utf8_lossy(body);
    let boundary = s.lines().next().unwrap_or("").trim().to_owned();
    let mut name = "uploaded.bin".to_owned();
    let mut parent = "root".to_owned();
    let mut file_bytes = Vec::new();
    let sep = boundary.as_bytes();
    if sep.is_empty() {
        return (name, parent, file_bytes);
    }
    let mut parts = Vec::new();
    let mut start = 0;
    while let Some(pos) = body[start..].windows(sep.len()).position(|w| w == sep) {
        if start > 0 {
            let chunk = &body[start..start + pos];
            let trimmed = chunk.strip_suffix(b"\r\n").unwrap_or(chunk);
            parts.push(trimmed);
        }
        start += pos + sep.len();
    }
    for part in parts {
        if part.starts_with(b"--") {
            continue;
        }
        if let Some(split) = part.windows(4).position(|w| w == b"\r\n\r\n") {
            let hdr = String::from_utf8_lossy(&part[..split]);
            let data = &part[split + 4..];
            if hdr.contains("name=\"metadata\"") {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(data) {
                    if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                        n.clone_into(&mut name);
                    }
                    if let Some(p) = v
                        .get("parents")
                        .and_then(|x| x.as_array())
                        .and_then(|a| a.first())
                        .and_then(|x| x.as_str())
                    {
                        p.clone_into(&mut parent);
                    }
                }
            } else if hdr.contains("name=\"file\"") {
                file_bytes = data.to_vec();
            }
        }
    }
    (name, parent, file_bytes)
}

async fn drive_upload_new(
    State(st): State<MockDriveState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    if q.get("uploadType").map(String::as_str) == Some("resumable") {
        let val: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("uploaded.bin")
            .to_owned();
        let parent = val
            .get("parents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("root")
            .to_owned();
        let sid = format!("sess_{}", st.next_id.fetch_add(1, Ordering::SeqCst));
        st.sessions.lock().await.insert(
            sid.clone(),
            ResumableSession {
                name,
                parent,
                data: Vec::new(),
            },
        );
        let base = st.base_url.lock().await.clone();
        let location = format!("{base}/upload/resumable/{sid}");
        return (StatusCode::OK, [(header::LOCATION, location)], "").into_response();
    }
    let (name, parent, data) = parse_multipart_payload(&body);
    let len = data.len();
    let id = st
        .insert(&name, "application/octet-stream", &parent, data)
        .await;
    Json(json!({
        "id": id,
        "name": name,
        "mimeType": "application/octet-stream",
        "size": len.to_string()
    }))
    .into_response()
}

fn parse_content_range(hdr: &str) -> (Option<usize>, Option<usize>, Option<usize>) {
    // Supports "bytes 0-99/*", "bytes 0-99/100", "bytes */0"
    let Some(spec) = hdr.strip_prefix("bytes ") else {
        return (None, None, None);
    };
    let Some((range_part, total_part)) = spec.split_once('/') else {
        return (None, None, None);
    };
    let total = if total_part == "*" {
        None
    } else {
        total_part.parse::<usize>().ok()
    };
    if range_part == "*" {
        return (None, None, total);
    }
    let Some((s, e)) = range_part.split_once('-') else {
        return (None, None, total);
    };
    (s.parse().ok(), e.parse().ok(), total)
}

async fn drive_resumable_session_op(
    State(st): State<MockDriveState>,
    method: Method,
    headers: HeaderMap,
    AxPath(sid): AxPath<String>,
    body: Bytes,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    if method == Method::DELETE {
        if st.sessions.lock().await.remove(&sid).is_some() {
            st.aborted_sessions.fetch_add(1, Ordering::SeqCst);
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    let range_hdr = headers
        .get(header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let (start_opt, _end_opt, total_opt) = parse_content_range(range_hdr);

    st.resumable_chunks_seen.fetch_add(1, Ordering::SeqCst);
    let mut sessions = st.sessions.lock().await;
    let Some(sess) = sessions.get_mut(&sid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(start) = start_opt {
        if start != sess.data.len() {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "offset_mismatch", "expected": sess.data.len(), "got": start })),
            )
                .into_response();
        }
        sess.data.extend_from_slice(&body);
    }
    if let Some(total) = total_opt
        && sess.data.len() == total
    {
        let finished = sessions.remove(&sid).expect("session");
        drop(sessions);
        let len = finished.data.len();
        let id = st
            .insert(
                &finished.name,
                "application/octet-stream",
                &finished.parent,
                finished.data,
            )
            .await;
        return Json(json!({
            "id": id,
            "name": finished.name,
            "mimeType": "application/octet-stream",
            "size": len.to_string()
        }))
        .into_response();
    }
    let last_byte = sess.data.len().saturating_sub(1);
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::RANGE, format!("bytes=0-{last_byte}"))],
        "",
    )
        .into_response()
}

async fn drive_upload_patch(
    State(st): State<MockDriveState>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    body: Bytes,
) -> Response {
    if let Err(r) = check_bearer(&st, &headers).await {
        return r;
    }
    let (_name, _parent, data) = parse_multipart_payload(&body);
    let mut files = st.files.lock().await;
    let Some(f) = files.get_mut(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    f.data = data;
    Json(json!({
        "id": f.id,
        "name": f.name,
        "mimeType": f.mime_type,
        "size": f.data.len().to_string()
    }))
    .into_response()
}

async fn oauth_token_endpoint(
    State(st): State<MockDriveState>,
    Form(_form): Form<HashMap<String, String>>,
) -> Response {
    st.refresh_hits.fetch_add(1, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    if st.revoke_refresh.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "error": "invalid_grant", "error_description": "Token has been revoked" }),
            ),
        )
            .into_response();
    }
    "refreshed-tok".clone_into(&mut *st.valid_token.lock().await);
    Json(json!({
        "access_token": "refreshed-tok",
        "expires_in": 3600,
        "token_type": "Bearer"
    }))
    .into_response()
}

async fn spawn_mock_drive(state: MockDriveState) -> String {
    let base_holder = Arc::clone(&state.base_url);
    let app = Router::new()
        .route("/drive/v3/about", get(drive_about))
        .route(
            "/drive/v3/files",
            get(drive_list_or_create).post(drive_list_or_create),
        )
        .route(
            "/drive/v3/files/{id}",
            get(drive_file_op)
                .patch(drive_file_op)
                .delete(drive_file_op),
        )
        .route("/drive/v3/files/{id}/copy", post(drive_file_copy))
        .route("/upload/drive/v3/files", post(drive_upload_new))
        .route("/upload/drive/v3/files/{id}", patch(drive_upload_patch))
        .route(
            "/upload/resumable/{sid}",
            axum::routing::put(drive_resumable_session_op).delete(drive_resumable_session_op),
        )
        .route("/oauth/token", post(oauth_token_endpoint))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind mock drive");
    let addr = listener.local_addr().expect("addr");
    let base = format!("http://127.0.0.1:{}", addr.port());
    *base_holder.lock().await = base.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

fn make_drive_provider(
    id: &str,
    base: &str,
    store: Arc<InMemoryCredentialStore>,
    initial_token: &str,
    expires_in_secs: i64,
    scope: GoogleDriveScope,
) -> (Arc<GoogleDriveProvider>, CredentialId, OAuthClientConfig) {
    let pid = ProviderId::new(id).expect("pid");
    let cred_id = CredentialId::for_provider_account(id, &AccountId::new().to_string());
    let oauth_client = OAuthClientConfig {
        client_id: "test-client-id".to_owned(),
        client_secret: None,
        auth_url: format!("{base}/oauth/auth"),
        token_url: format!("{base}/oauth/token"),
        revoke_url: None,
    };
    let http = NetworkPolicy::default().build_http_client().expect("http");
    let tokens = TokenManager::new(store, http.clone());
    tokens
        .save_tokens(
            &cred_id,
            &AuthTokenSet {
                access_token: SecretString::from(initial_token.to_owned()),
                refresh_token: Some(SecretString::from("refresh-tok-1")),
                expires_at: Some(
                    time::OffsetDateTime::now_utc() + time::Duration::seconds(expires_in_secs),
                ),
                scope: Some(scope.as_uri().to_owned()),
                token_type: Some("Bearer".to_owned()),
            },
        )
        .expect("save tokens");

    let cfg = GoogleDriveConfig {
        id: pid,
        display_name: format!("Mock {id}"),
        credential_id: cred_id.clone(),
        oauth_client: oauth_client.clone(),
        scope,
        drive_id: None,
        root_folder_id: "root".to_owned(),
        api_base_url: format!("{base}/drive/v3"),
        upload_base_url: format!("{base}/upload/drive/v3"),
        network: NetworkPolicy {
            max_retries: 2,
            base_backoff: std::time::Duration::from_millis(5),
            ..NetworkPolicy::default()
        },
        trash_on_delete: true,
    };
    (
        Arc::new(GoogleDriveProvider::new(cfg, http, tokens)),
        cred_id,
        oauth_client,
    )
}

#[tokio::test]
async fn gdrive_unsafe_overwrite_and_cross_folder_rename_preserve_files() {
    let state = MockDriveState::new("tok-safe", "safe@example.com", "perm-safe", None, 0);
    let source_id = state
        .insert("source.txt", "text/plain", "root", b"source".to_vec())
        .await;
    let destination_id = state
        .insert(
            "existing.txt",
            "text/plain",
            "root",
            b"destination".to_vec(),
        )
        .await;
    let base = spawn_mock_drive(state.clone()).await;
    let (drive, _, _) = make_drive_provider(
        "safe",
        &base,
        Arc::new(InMemoryCredentialStore::new()),
        "tok-safe",
        3600,
        GoogleDriveScope::DriveFile,
    );
    let source = ProviderPath::parse("source.txt").expect("source");
    let destination = ProviderPath::parse("existing.txt").expect("destination");
    assert!(matches!(
        drive
            .copy(&source, &destination, OverwritePolicy::Overwrite)
            .await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        drive
            .open_writer(&destination, OverwritePolicy::Overwrite)
            .await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        drive
            .rename(&source, &destination, OverwritePolicy::Overwrite)
            .await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        drive
            .rename(
                &source,
                &ProviderPath::parse("other-folder/source.txt").expect("other folder"),
                OverwritePolicy::Fail,
            )
            .await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    let files = state.files.lock().await;
    assert_eq!(files.len(), 2);
    assert_eq!(
        files.get(&source_id).expect("source remains").data,
        b"source"
    );
    assert_eq!(
        files
            .get(&destination_id)
            .expect("destination remains")
            .data,
        b"destination"
    );
}

#[tokio::test]
async fn gdrive_pagination_duplicates_vdocs_quota_and_rate_limit() {
    let st = MockDriveState::new("tok-1", "alice@example.com", "perm-alice", Some(1000), 250);
    st.insert("a.txt", "text/plain", "root", b"DriveQuilt!".to_vec())
        .await;
    st.insert("b.txt", "text/plain", "root", b"page2-b".to_vec())
        .await;
    st.insert(
        "My Doc",
        "application/vnd.google-apps.document",
        "root",
        Vec::new(),
    )
    .await;
    st.insert("dup.txt", "text/plain", "root", b"one".to_vec())
        .await;
    st.insert("dup.txt", "text/plain", "root", b"two".to_vec())
        .await;
    st.rate_limit_once.store(1, Ordering::SeqCst);

    let base = spawn_mock_drive(st.clone()).await;
    let store = Arc::new(InMemoryCredentialStore::new());
    let (drive, _, _) = make_drive_provider(
        "personal",
        &base,
        store,
        "tok-1",
        3600,
        GoogleDriveScope::DriveFile,
    );

    // 429 Retry-After recovers automatically on quota fetch.
    let (ident, quota) = drive.fetch_about().await.expect("about");
    assert_eq!(ident.email.as_deref(), Some("alice@example.com"));
    assert_eq!(quota.status, QuotaStatus::Available);
    assert_eq!(quota.total_bytes, Some(1000));
    assert_eq!(quota.available_bytes, Some(750));
    assert!(quota.is_shared);

    // Pagination returns all 5 items across 3 pages!
    let list = drive.list(&ProviderPath::root()).await.expect("list");
    assert_eq!(list.len(), 5);
    assert!(
        list.iter()
            .any(|e| e.name == "a.txt" && e.file_id.is_some())
    );

    // Google Docs mapped to VirtualDocument & refuses raw read.
    let vdoc = ProviderPath::parse("My Doc").expect("vdoc");
    assert_eq!(
        drive.stat(&vdoc).await.expect("stat").kind,
        EntryKind::VirtualDocument
    );
    assert!(matches!(
        drive.read_stream(&vdoc, None).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));

    // Duplicate filenames refuse ambiguous stat/delete!
    let dup = ProviderPath::parse("dup.txt").expect("dup");
    assert!(matches!(
        drive.delete_file(&dup).await,
        Err(DriveQuiltError::InvalidProviderPath { .. })
    ));

    // Range read works.
    let slice = drive
        .read_range(&ProviderPath::parse("a.txt").expect("p"), 5..10)
        .await
        .expect("range");
    assert_eq!(slice.as_ref(), b"Quilt");
}

#[tokio::test]
async fn concurrent_token_refresh_hits_endpoint_once_and_revoked_fails_cleanly() {
    let st = MockDriveState::new("old-tok", "bob@example.com", "perm-bob", None, 100);
    let base = spawn_mock_drive(st.clone()).await;
    let store = Arc::new(InMemoryCredentialStore::new());
    let (drive, cred_id, oauth_client) = make_drive_provider(
        "work",
        &base,
        Arc::clone(&store),
        "old-tok",
        -10, // Already expired!
        GoogleDriveScope::DriveFile,
    );

    // Unlimited quota (no `limit` field).
    let quota = drive.quota().await.expect("quota");
    assert_eq!(quota.status, QuotaStatus::Unlimited);

    // 8 concurrent callers trigger only 1 refresh HTTP call!
    let st2 = MockDriveState::new("old-tok", "carol@example.com", "perm-carol", Some(500), 10);
    let base2 = spawn_mock_drive(st2.clone()).await;
    let store2 = Arc::new(InMemoryCredentialStore::new());
    let http = NetworkPolicy::default().build_http_client().expect("http");
    let mgr = TokenManager::new(store2, http);
    let cid = CredentialId::for_provider_account("carol", "acc-c");
    let ocfg = OAuthClientConfig {
        client_id: "c".to_owned(),
        client_secret: None,
        auth_url: format!("{base2}/oauth/auth"),
        token_url: format!("{base2}/oauth/token"),
        revoke_url: None,
    };
    mgr.save_tokens(
        &cid,
        &AuthTokenSet {
            access_token: SecretString::from("exp"),
            refresh_token: Some(SecretString::from("ref")),
            expires_at: Some(time::OffsetDateTime::now_utc() - time::Duration::seconds(30)),
            scope: None,
            token_type: Some("Bearer".to_owned()),
        },
    )
    .expect("save");
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let m = mgr.clone();
        let c = cid.clone();
        let o = ocfg.clone();
        tasks.push(tokio::spawn(async move {
            m.get_valid_access_token(&c, &o).await
        }));
    }
    for t in tasks {
        assert!(t.await.expect("join").is_ok());
    }
    assert_eq!(st2.refresh_hits.load(Ordering::SeqCst), 1);

    // Revoked refresh token fails cleanly as NeedsReauth without looping.
    st.revoke_refresh.store(true, Ordering::SeqCst);
    let _ = cred_id;
    let err_mgr = TokenManager::new(
        store,
        NetworkPolicy::default().build_http_client().expect("http"),
    );
    let bad_cred = CredentialId::for_provider_account("work", "revoked");
    err_mgr
        .save_tokens(
            &bad_cred,
            &AuthTokenSet {
                access_token: SecretString::from("exp"),
                refresh_token: Some(SecretString::from("bad-ref")),
                expires_at: Some(time::OffsetDateTime::now_utc() - time::Duration::seconds(60)),
                scope: None,
                token_type: None,
            },
        )
        .expect("save");
    assert!(matches!(
        err_mgr
            .get_valid_access_token(&bad_cred, &oauth_client)
            .await,
        Err(drivequilt_auth::AuthError::NeedsReauth(_))
    ));
}

#[tokio::test]
async fn cloud_to_cloud_and_local_transfers_verify_blake3() {
    let st_a = MockDriveState::new("tok-a", "a@example.com", "perm-a", Some(10_000), 0);
    let st_b = MockDriveState::new("tok-b", "b@example.com", "perm-b", Some(10_000), 0);
    let base_a = spawn_mock_drive(st_a).await;
    let base_b = spawn_mock_drive(st_b).await;
    let store = Arc::new(InMemoryCredentialStore::new());
    let (acc_a, _, _) = make_drive_provider(
        "personal",
        &base_a,
        Arc::clone(&store),
        "tok-a",
        3600,
        GoogleDriveScope::DriveFile,
    );
    let (acc_b, _, _) = make_drive_provider(
        "college",
        &base_b,
        store,
        "tok-b",
        3600,
        GoogleDriveScope::DriveFile,
    );

    let tmp = temp_workspace().expect("tmp");
    let local_in = tmp.path().join("report.bin");
    let local_out = tmp.path().join("downloaded.bin");
    let payload = b"DriveQuilt multi-account Google Drive verified transfer payload!";
    std::fs::write(&local_in, payload).expect("write");

    let p_rel = ProviderPath::parse("report.bin").expect("rel");
    let vp_a = VirtualPath::from_parts(&acc_a.descriptor().id, &p_rel);
    let vp_b = VirtualPath::from_parts(&acc_b.descriptor().id, &p_rel);
    let opts = TransferOptions::default();
    let cancel = CancellationToken::new();

    // Local -> Google Account 1
    let up = upload_local_file(
        &local_in,
        TransferEndpoint {
            provider: acc_a.as_ref(),
            path: &p_rel,
            label: &vp_a,
        },
        &opts,
        &cancel,
        None,
    )
    .await
    .expect("upload");
    assert_eq!(up.bytes_transferred, payload.len() as u64);

    // Google Account 1 -> Google Account 2
    let c2c = copy_between_providers(
        TransferEndpoint {
            provider: acc_a.as_ref(),
            path: &p_rel,
            label: &vp_a,
        },
        TransferEndpoint {
            provider: acc_b.as_ref(),
            path: &p_rel,
            label: &vp_b,
        },
        &opts,
        &cancel,
        None,
    )
    .await
    .expect("cloud to cloud");
    assert_eq!(c2c.checksum, up.checksum);

    // Google Account 2 -> Local
    download_to_local_file(
        TransferEndpoint {
            provider: acc_b.as_ref(),
            path: &p_rel,
            label: &vp_b,
        },
        &local_out,
        &opts,
        &cancel,
        None,
    )
    .await
    .expect("download");
    assert_eq!(std::fs::read(&local_out).expect("read"), payload);
    assert_eq!(
        read_all_bytes(acc_b.as_ref(), &p_rel).await.expect("bytes"),
        payload
    );
}

async fn spawn_mock_webdav() -> String {
    let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
    let f_state = Arc::clone(&files);
    let app = Router::new().fallback(
        move |method: Method, headers: HeaderMap, uri: axum::http::Uri, body: Bytes| {
            let store = Arc::clone(&f_state);
            async move {
                let auth = headers
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth != "Basic dXNlcjpzZWNyZXQ=" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        [(header::WWW_AUTHENTICATE, "Basic realm=\"Test\"")],
                        "unauth",
                    )
                        .into_response();
                }
                let path = uri.path().trim_matches('/').to_owned();
                match method.as_str() {
                    "OPTIONS" => (StatusCode::OK, [("DAV", "1, 2")], "").into_response(),
                    "MKCOL" => StatusCode::CREATED.into_response(),
                    "PUT" => {
                        store.lock().await.insert(path, body.to_vec());
                        StatusCode::CREATED.into_response()
                    }
                    "GET" | "HEAD" => {
                        if let Some(data) = store.lock().await.get(&path).cloned() {
                            if method == Method::HEAD {
                                return (
                                    StatusCode::OK,
                                    [(header::CONTENT_LENGTH, data.len().to_string())],
                                    "",
                                )
                                    .into_response();
                            }
                            return (StatusCode::OK, Bytes::from(data)).into_response();
                        }
                        StatusCode::NOT_FOUND.into_response()
                    }
                    "DELETE" => {
                        store.lock().await.remove(&path);
                        StatusCode::NO_CONTENT.into_response()
                    }
                    "PROPFIND" => propfind_response(&store, &path).await,
                    _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
                }
            }
        },
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind dav");
    let endpoint = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("addr").port()
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    endpoint
}

async fn propfind_response(store: &Mutex<HashMap<String, Vec<u8>>>, path: &str) -> Response {
    use std::fmt::Write as _;
    let map = store.lock().await;
    if path.is_empty() {
        let mut xml = String::from(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"#,
        );
        for (k, v) in map.iter() {
            let _ = write!(
                xml,
                r"<d:response><d:href>/{k}</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                v.len()
            );
        }
        xml.push_str("</d:multistatus>");
        (
            StatusCode::MULTI_STATUS,
            [(header::CONTENT_TYPE, "application/xml")],
            xml,
        )
            .into_response()
    } else if let Some(v) = map.get(path) {
        let xml = format!(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/{path}</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#,
            v.len()
        );
        (
            StatusCode::MULTI_STATUS,
            [(header::CONTENT_TYPE, "application/xml")],
            xml,
        )
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

#[tokio::test]
async fn webdav_enforces_https_and_works_with_mock_server() {
    // Reject plain http:// without explicit opt-in.
    let rejected = WebDavProvider::new(WebDavConfig {
        id: ProviderId::new("nas").expect("id"),
        display_name: "NAS".to_owned(),
        endpoint: "http://example.com/dav".to_owned(),
        root: "/".to_owned(),
        username: "u".to_owned(),
        password: SecretString::from("pw"),
        allow_insecure_http: false,
        disable_depth_infinity: true,
        is_alpha_cloud: false,
        network: NetworkPolicy::default(),
    });
    assert!(matches!(
        rejected,
        Err(DriveQuiltError::InvalidConfig { .. })
    ));

    let endpoint = spawn_mock_webdav().await;

    // Valid creds ("user:secret" -> base64 "dXNlcjpzZWNyZXQ=")
    let dav = WebDavProvider::new(WebDavConfig {
        id: ProviderId::new("alpha-cloud").expect("id"),
        display_name: "Alpha Cloud Mock".to_owned(),
        endpoint: endpoint.clone(),
        root: "/".to_owned(),
        username: "user".to_owned(),
        password: SecretString::from("secret"),
        allow_insecure_http: true,
        disable_depth_infinity: true,
        is_alpha_cloud: true,
        network: NetworkPolicy::default(),
    })
    .expect("dav");
    assert_eq!(dav.health().await, ProviderHealth::Online);

    // Local -> WebDAV (Alpha Cloud) -> Local round trip
    let tmp = temp_workspace().expect("tmp");
    let local = LocalFsProvider::new(ProviderId::new("local").expect("id"), "Local", tmp.path())
        .expect("local");
    let src_in = tmp.path().join("hello.txt");
    std::fs::write(&src_in, b"alpha-cloud-webdav-ok").expect("write");
    let rel = ProviderPath::parse("hello.txt").expect("rel");
    let vp_dav = VirtualPath::from_parts(&dav.descriptor().id, &rel);
    upload_local_file(
        &src_in,
        TransferEndpoint {
            provider: &dav,
            path: &rel,
            label: &vp_dav,
        },
        &TransferOptions::default(),
        &CancellationToken::new(),
        None,
    )
    .await
    .expect("upload to dav");

    let list = dav.list(&ProviderPath::root()).await.expect("list dav");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "hello.txt");

    let vp_local = VirtualPath::from_parts(
        &local.descriptor().id,
        &ProviderPath::parse("copy.txt").expect("p"),
    );
    copy_between_providers(
        TransferEndpoint {
            provider: &dav,
            path: &rel,
            label: &vp_dav,
        },
        TransferEndpoint {
            provider: &local,
            path: &ProviderPath::parse("copy.txt").expect("p"),
            label: &vp_local,
        },
        &TransferOptions::default(),
        &CancellationToken::new(),
        None,
    )
    .await
    .expect("dav -> local");
    assert_eq!(
        std::fs::read(tmp.path().join("copy.txt")).expect("read"),
        b"alpha-cloud-webdav-ok"
    );

    // Wrong password yields NeedsReauth on health probe.
    let bad = WebDavProvider::new(WebDavConfig {
        id: ProviderId::new("bad-dav").expect("id"),
        display_name: "Bad".to_owned(),
        endpoint,
        root: "/".to_owned(),
        username: "user".to_owned(),
        password: SecretString::from("wrong"),
        allow_insecure_http: true,
        disable_depth_infinity: true,
        is_alpha_cloud: false,
        network: NetworkPolicy::default(),
    })
    .expect("bad dav");
    assert_eq!(bad.health().await, ProviderHealth::NeedsReauth);
}

#[test]
fn config_v1_backward_compat_and_zero_secrets_in_toml() {
    let tmp = temp_workspace().expect("tmp");
    let p = tmp.path().join("v1.toml");
    std::fs::write(
        &p,
        format!(
            "schema_version = 1\n\n[[local_providers]]\nid = \"docs\"\nname = \"Docs\"\nroot_path = \"{}\"\n",
            tmp.path().display().to_string().replace('\\', "\\\\")
        ),
    )
    .expect("write v1");
    let mut cfg = DriveQuiltConfig::load_from(&p).expect("load v1");
    assert_eq!(cfg.local_providers.len(), 1);

    cfg.add_gdrive(GdriveAccountConfig {
        id: ProviderId::new("personal").expect("id"),
        name: "Personal".to_owned(),
        account_id: AccountId::new(),
        credential_ref: CredentialId::for_provider_account("personal", "a1"),
        oauth_client_ref: CredentialId::for_oauth_client("default"),
        scope: GoogleDriveScope::DriveFile,
        drive_id: None,
        remote_email: Some("me@example.com".to_owned()),
        remote_permission_id: Some("perm1".to_owned()),
    })
    .expect("add gdrive");
    cfg.save_to(&p).expect("save v4");
    let raw = std::fs::read_to_string(&p).expect("read");
    assert!(raw.contains("schema_version = 4"));
    assert!(!raw.contains("access_token"));
    assert!(!raw.contains("refresh_token"));
    assert!(!raw.contains("client_secret"));
    assert!(!raw.contains("password"));
}

#[tokio::test]
async fn gdrive_resumable_upload_handles_zero_exact_multichunk_and_abort() {
    let st = MockDriveState::new("tok-r", "res@example.com", "perm-r", Some(100_000_000), 0);
    let base = spawn_mock_drive(st.clone()).await;
    let store = Arc::new(InMemoryCredentialStore::new());
    let (drive, _, _) = make_drive_provider(
        "resumable",
        &base,
        store,
        "tok-r",
        3600,
        GoogleDriveScope::DriveFile,
    );
    assert!(drive.capabilities().resumable_upload);
    assert!(!drive.capabilities().multipart_upload);

    // 1. Zero-byte file.
    let zero_path = ProviderPath::parse("empty.bin").expect("zero");
    let w0 = drive
        .open_writer(&zero_path, OverwritePolicy::Fail)
        .await
        .expect("open zero");
    let meta0 = w0.finish().await.expect("finish zero");
    assert_eq!(meta0.size_bytes, Some(0));

    // 2. Exact 4 MiB multiple (1 chunk sent on finish with /total).
    let exact_len: usize = 4 * 1024 * 1024;
    let exact_payload: Vec<u8> = (0..exact_len)
        .map(|i| u8::try_from(i % 251).expect("u8"))
        .collect();
    let exact_path = ProviderPath::parse("exact4m.bin").expect("exact");
    let mut w_exact = drive
        .open_writer(&exact_path, OverwritePolicy::Fail)
        .await
        .expect("open exact");
    w_exact
        .write_chunk(Bytes::copy_from_slice(&exact_payload))
        .await
        .expect("write exact");
    let meta_exact = w_exact.finish().await.expect("finish exact");
    assert_eq!(meta_exact.size_bytes, Some(exact_len as u64));
    assert_eq!(
        read_all_bytes(drive.as_ref(), &exact_path)
            .await
            .expect("read exact"),
        exact_payload
    );

    // 3. Multi-chunk 9.5 MiB upload via upload_local_file with progress + BLAKE3 verify.
    let tmp = temp_workspace().expect("tmp");
    let big_file = tmp.path().join("multi.bin");
    let big_len: usize = 9 * 1024 * 1024 + 512 * 1024;
    let big_payload: Vec<u8> = (0..big_len)
        .map(|i| u8::try_from((i * 7 + 13) % 256).expect("u8"))
        .collect();
    std::fs::write(&big_file, &big_payload).expect("write big");
    let before_chunks = st.resumable_chunks_seen.load(Ordering::SeqCst);
    let progress_calls = Arc::new(AtomicUsize::new(0));
    let pc = Arc::clone(&progress_calls);
    let cb: drivequilt_storage::ProgressCallback = Arc::new(move |_p| {
        pc.fetch_add(1, Ordering::SeqCst);
    });
    let big_path = ProviderPath::parse("multi.bin").expect("multi");
    let big_vp = VirtualPath::from_parts(&drive.descriptor().id, &big_path);
    let summary = upload_local_file(
        &big_file,
        TransferEndpoint {
            provider: drive.as_ref(),
            path: &big_path,
            label: &big_vp,
        },
        &TransferOptions::default(),
        &CancellationToken::new(),
        Some(&cb),
    )
    .await
    .expect("upload multi");
    assert_eq!(summary.bytes_transferred, big_len as u64);
    assert!(summary.checksum.is_some());
    assert!(progress_calls.load(Ordering::SeqCst) >= 3);
    assert!(st.resumable_chunks_seen.load(Ordering::SeqCst) - before_chunks >= 3);

    // 4. Aborted multi-chunk upload cleans up remote resumable session and never commits file.
    let cancel_path = ProviderPath::parse("aborted.bin").expect("aborted");
    let mut w_abort = drive
        .open_writer(&cancel_path, OverwritePolicy::Fail)
        .await
        .expect("open abort");
    w_abort
        .write_chunk(Bytes::from(vec![0xABu8; 5 * 1024 * 1024]))
        .await
        .expect("write abort chunk");
    w_abort.abort().await.expect("abort");
    assert_eq!(st.aborted_sessions.load(Ordering::SeqCst), 1);
    assert!(st.sessions.lock().await.is_empty());
    assert!(!drive.exists(&cancel_path).await.expect("exists"));
}
