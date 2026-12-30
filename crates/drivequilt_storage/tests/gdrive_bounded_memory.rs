//! Controlled bounded-memory Google Drive resumable upload verification.
//!
//! Uses a streaming in-process mock Google Drive server that hashes incoming bytes
//! on the fly without retaining the payload in memory, so uploading 1 MiB, 100 MiB,
//! 500 MiB, and 1 GiB files measures only `DriveQuilt`'s upload memory footprint.
//!
//! Marked `#[ignore]` so routine `cargo test --workspace` stays fast; run explicitly with:
//! `cargo test -p drivequilt_storage --release --test gdrive_bounded_memory -- --ignored --nocapture`

#![allow(clippy::expect_used)]

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use axum::body::Body;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use drivequilt_auth::{
    AuthTokenSet, CredentialId, GoogleDriveScope, InMemoryCredentialStore, OAuthClientConfig,
    TokenManager,
};
use drivequilt_core::{AccountId, ProviderId, ProviderPath, TransferOptions, VirtualPath};
use drivequilt_storage::{
    GoogleDriveConfig, GoogleDriveProvider, NetworkPolicy, StorageProvider, TransferEndpoint,
    upload_local_file,
};
use futures::StreamExt;
use secrecy::SecretString;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct SinkSession {
    name: String,
    received: u64,
    hasher: Option<blake3::Hasher>,
}

#[derive(Clone)]
struct SinkState {
    base_url: Arc<Mutex<String>>,
    sessions: Arc<Mutex<HashMap<String, SinkSession>>>,
    next_id: Arc<AtomicUsize>,
    total_chunks: Arc<AtomicU64>,
    last_blake3: Arc<Mutex<Option<String>>>,
}

async fn sink_files(
    State(_st): State<SinkState>,
    method: Method,
    Query(_q): Query<HashMap<String, String>>,
) -> Response {
    if method == Method::GET {
        return Json(json!({ "files": [] })).into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

async fn sink_upload_init(State(st): State<SinkState>, body: axum::body::Bytes) -> Response {
    let val: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("payload.bin")
        .to_owned();
    let sid = format!("s_{}", st.next_id.fetch_add(1, Ordering::SeqCst));
    st.sessions.lock().await.insert(
        sid.clone(),
        SinkSession {
            name,
            received: 0,
            hasher: Some(blake3::Hasher::new()),
        },
    );
    let base = st.base_url.lock().await.clone();
    let loc = format!("{base}/upload/resumable/{sid}");
    (StatusCode::OK, [(header::LOCATION, loc)], "").into_response()
}

fn parse_range(hdr: &str) -> (Option<u64>, Option<u64>) {
    let Some(spec) = hdr.strip_prefix("bytes ") else {
        return (None, None);
    };
    let Some((range_part, total_part)) = spec.split_once('/') else {
        return (None, None);
    };
    let total = if total_part == "*" {
        None
    } else {
        total_part.parse::<u64>().ok()
    };
    if range_part == "*" {
        return (None, total);
    }
    let start = range_part.split_once('-').and_then(|(s, _)| s.parse().ok());
    (start, total)
}

async fn sink_upload_chunk(
    State(st): State<SinkState>,
    method: Method,
    headers: HeaderMap,
    AxPath(sid): AxPath<String>,
    body: Body,
) -> Response {
    if method == Method::DELETE {
        st.sessions.lock().await.remove(&sid);
        return StatusCode::NO_CONTENT.into_response();
    }
    let range_hdr = headers
        .get(header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let (start_opt, total_opt) = parse_range(range_hdr);

    // Stream incoming body directly into blake3 without retaining bytes in memory.
    let mut chunk_hasher = {
        let mut sessions = st.sessions.lock().await;
        let Some(sess) = sessions.get_mut(&sid) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if let Some(start) = start_opt
            && start != sess.received
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        sess.hasher.take().expect("hasher")
    };

    let mut received_delta: u64 = 0;
    let mut stream = body.into_data_stream();
    while let Some(item) = stream.next().await {
        let Ok(bytes) = item else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        chunk_hasher.update(&bytes);
        received_delta = received_delta.saturating_add(bytes.len() as u64);
    }
    st.total_chunks.fetch_add(1, Ordering::SeqCst);

    let mut sessions = st.sessions.lock().await;
    let Some(sess) = sessions.get_mut(&sid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    sess.received = sess.received.saturating_add(received_delta);
    if let Some(total) = total_opt
        && sess.received == total
    {
        let digest = chunk_hasher.finalize().to_hex().to_string();
        let name = sess.name.clone();
        sessions.remove(&sid);
        drop(sessions);
        *st.last_blake3.lock().await = Some(digest);
        return Json(json!({
            "id": sid,
            "name": name,
            "mimeType": "application/octet-stream",
            "size": total.to_string()
        }))
        .into_response();
    }
    let last_byte = sess.received.saturating_sub(1);
    sess.hasher = Some(chunk_hasher);
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::RANGE, format!("bytes=0-{last_byte}"))],
        "",
    )
        .into_response()
}

async fn run_size(label: &str, total_bytes: u64) {
    let st = SinkState {
        base_url: Arc::new(Mutex::new(String::new())),
        sessions: Arc::new(Mutex::new(HashMap::new())),
        next_id: Arc::new(AtomicUsize::new(1)),
        total_chunks: Arc::new(AtomicU64::new(0)),
        last_blake3: Arc::new(Mutex::new(None)),
    };
    let app = Router::new()
        .route("/drive/v3/files", get(sink_files))
        .route("/upload/drive/v3/files", post(sink_upload_init))
        .route(
            "/upload/resumable/{sid}",
            put(sink_upload_chunk).delete(sink_upload_chunk),
        )
        .with_state(st.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("addr").port()
    );
    *st.base_url.lock().await = base.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::TempDir::new().expect("tmp");
    let file_path = tmp.path().join(format!("{label}.bin"));
    let mut f = tokio::fs::File::create(&file_path).await.expect("create");
    let mut hasher = blake3::Hasher::new();
    let pattern = vec![0x5Au8; 1024 * 1024];
    let mut rem = total_bytes;
    while rem > 0 {
        let n = usize::try_from(rem.min(pattern.len() as u64)).expect("len");
        f.write_all(&pattern[..n]).await.expect("write");
        hasher.update(&pattern[..n]);
        rem -= n as u64;
    }
    f.flush().await.expect("flush");
    drop(f);
    let expected_hash = hasher.finalize().to_hex().to_string();

    let store = Arc::new(InMemoryCredentialStore::new());
    let cred_id = CredentialId::for_provider_account("bench", &AccountId::new().to_string());
    let oauth_client = OAuthClientConfig {
        client_id: "bench".to_owned(),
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
                access_token: SecretString::from("bench-tok"),
                refresh_token: None,
                expires_at: Some(time::OffsetDateTime::now_utc() + time::Duration::hours(1)),
                scope: Some(GoogleDriveScope::DriveFile.as_uri().to_owned()),
                token_type: Some("Bearer".to_owned()),
            },
        )
        .expect("tokens");
    let provider = GoogleDriveProvider::new(
        GoogleDriveConfig {
            id: ProviderId::new("bench").expect("pid"),
            display_name: "Bench".to_owned(),
            credential_id: cred_id,
            oauth_client,
            scope: GoogleDriveScope::DriveFile,
            drive_id: None,
            root_folder_id: "root".to_owned(),
            api_base_url: format!("{base}/drive/v3"),
            upload_base_url: format!("{base}/upload/drive/v3"),
            network: NetworkPolicy::default(),
            trash_on_delete: true,
        },
        http,
        tokens,
    );

    let remote = ProviderPath::parse(format!("{label}.bin")).expect("path");
    let vpath = VirtualPath::from_parts(&provider.descriptor().id, &remote);
    let opts = TransferOptions {
        verify_blake3: false, // Streaming sink does not store payload for readback.
        ..TransferOptions::default()
    };
    let start = std::time::Instant::now();
    let summary = upload_local_file(
        &file_path,
        TransferEndpoint {
            provider: &provider,
            path: &remote,
            label: &vpath,
        },
        &opts,
        &CancellationToken::new(),
        None,
    )
    .await
    .expect("upload");
    let elapsed = start.elapsed();
    assert_eq!(summary.bytes_transferred, total_bytes);
    let got_hash = st.last_blake3.lock().await.clone().expect("server digest");
    assert_eq!(
        got_hash, expected_hash,
        "streaming blake3 mismatch for {label}"
    );
    let chunks = st.total_chunks.load(Ordering::SeqCst);
    let _ = writeln!(
        std::io::stderr(),
        "UPLOAD_OK size={label} bytes={total_bytes} chunks={chunks} elapsed_ms={}",
        elapsed.as_millis()
    );
}

#[tokio::test]
#[ignore = "large file benchmark; run explicitly in release mode"]
async fn upload_1mib() {
    run_size("1mib", 1024 * 1024).await;
}

#[tokio::test]
#[ignore = "large file benchmark; run explicitly in release mode"]
async fn upload_100mib() {
    run_size("100mib", 100 * 1024 * 1024).await;
}

#[tokio::test]
#[ignore = "large file benchmark; run explicitly in release mode"]
async fn upload_500mib() {
    run_size("500mib", 500 * 1024 * 1024).await;
}

#[tokio::test]
#[ignore = "large file benchmark; run explicitly in release mode"]
async fn upload_1gib() {
    run_size("1gib", 1024 * 1024 * 1024).await;
}
