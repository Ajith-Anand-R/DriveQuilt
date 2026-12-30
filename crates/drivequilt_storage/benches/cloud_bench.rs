//! Criterion benchmarks for `DriveQuilt` Phase 2 cloud/network primitives
//! using in-process `axum` mock HTTP servers (loopback only; zero internet traffic).

// Benchmark harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use drivequilt_auth::{
    AuthTokenSet, CredentialId, CredentialStore, GoogleDriveScope, InMemoryCredentialStore,
    OAuthClientConfig, TokenManager,
};
use drivequilt_core::{OverwritePolicy, ProviderId, ProviderPath, TransferOptions, VirtualPath};
use drivequilt_storage::{
    GoogleDriveConfig, GoogleDriveProvider, MemoryProvider, NetworkPolicy, StorageProvider,
    StorageRegistry, TransferEndpoint, copy_between_providers,
};
use secrecy::SecretString;
use serde_json::json;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct BenchFile {
    id: String,
    name: String,
    data: Vec<u8>,
}

#[derive(Clone)]
struct BenchState {
    files: Arc<Vec<BenchFile>>,
    payload: Arc<HashMap<String, Vec<u8>>>,
    refresh_hits: Arc<AtomicUsize>,
    next_id: Arc<AtomicUsize>,
}

async fn mock_list(
    State(st): State<BenchState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let page_size: usize = q
        .get("pageSize")
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let start: usize = q.get("pageToken").and_then(|s| s.parse().ok()).unwrap_or(0);
    let end = (start + page_size).min(st.files.len());
    let slice = &st.files[start..end];
    let next = (end < st.files.len()).then(|| end.to_string());
    let items: Vec<_> = slice
        .iter()
        .map(|f| {
            json!({
                "id": f.id,
                "name": f.name,
                "mimeType": "application/octet-stream",
                "size": st.payload.get(&f.id).map_or(f.data.len(), Vec::len).to_string(),
                "parents": ["root"],
                "trashed": false
            })
        })
        .collect();
    Json(json!({ "files": items, "nextPageToken": next })).into_response()
}

async fn mock_get(
    State(st): State<BenchState>,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if q.get("alt").map(String::as_str) == Some("media") {
        let Some(bytes) = st.payload.get(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Bytes::from_static(b"").slice(0..0),
        )
            .into_response_with_bytes(bytes.clone());
    }
    Json(json!({
        "id": id,
        "name": id,
        "mimeType": "application/octet-stream",
        "size": st.payload.get(&id).map_or(0, Vec::len).to_string(),
        "parents": ["root"],
        "trashed": false
    }))
    .into_response()
}

trait WithBytes {
    fn into_response_with_bytes(self, body: Vec<u8>) -> Response;
}

impl<T: IntoResponse> WithBytes for T {
    fn into_response_with_bytes(self, body: Vec<u8>) -> Response {
        let (mut parts, _) = self.into_response().into_parts();
        parts.headers.remove(header::CONTENT_LENGTH);
        Response::from_parts(parts, axum::body::Body::from(body))
    }
}

async fn mock_upload(State(st): State<BenchState>, _headers: HeaderMap, _body: Bytes) -> Response {
    let id = format!("up_{}", st.next_id.fetch_add(1, Ordering::Relaxed));
    (
        StatusCode::OK,
        Json(json!({
            "id": id,
            "name": "uploaded.bin",
            "mimeType": "application/octet-stream",
            "parents": ["root"],
            "trashed": false
        })),
    )
        .into_response()
}

async fn mock_token(State(st): State<BenchState>) -> Response {
    st.refresh_hits.fetch_add(1, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(2)).await;
    Json(json!({
        "access_token": "fresh_tok",
        "refresh_token": "rt_bench",
        "expires_in": 3600,
        "token_type": "Bearer"
    }))
    .into_response()
}

async fn start_server(state: BenchState) -> String {
    let app = Router::new()
        .route("/drive/v3/files", get(mock_list))
        .route("/drive/v3/files/{id}", get(mock_get))
        .route("/upload/drive/v3/files", post(mock_upload))
        .route("/token", post(mock_token))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

fn make_provider(
    id: &str,
    base: &str,
    store: Arc<dyn CredentialStore>,
    http: reqwest::Client,
) -> GoogleDriveProvider {
    let cred = CredentialId::new(format!("bench:{id}")).expect("cred");
    let tokens = TokenManager::new(store, http.clone());
    let mut cfg = GoogleDriveConfig::production(
        ProviderId::new(id).expect("pid"),
        id,
        cred,
        OAuthClientConfig {
            client_id: "bench-client".to_owned(),
            client_secret: None,
            auth_url: format!("{base}/auth"),
            token_url: format!("{base}/token"),
            revoke_url: None,
        },
        GoogleDriveScope::DriveFile,
    );
    cfg.api_base_url = format!("{base}/drive/v3");
    cfg.upload_base_url = format!("{base}/upload/drive/v3");
    GoogleDriveProvider::new(cfg, http, tokens)
}

fn bench_registry_scale(c: &mut Criterion) {
    // 1. Account registry scalability (200 accounts).
    c.bench_function("registry_register_200_and_resolve", |b| {
        let providers: Vec<Arc<dyn StorageProvider>> = (0..200)
            .map(|i| {
                let p: Arc<dyn StorageProvider> = Arc::new(
                    MemoryProvider::new(
                        ProviderId::new(format!("acct-{i:03}")).expect("pid"),
                        "Account",
                    )
                    .expect("mem"),
                );
                p
            })
            .collect();
        let target = VirtualPath::parse("/acct-199/folder/report.pdf").expect("vp");
        b.iter(|| {
            let reg = StorageRegistry::new();
            for p in &providers {
                reg.register(Arc::clone(p)).expect("reg");
            }
            let _ = reg.resolve(&target).expect("resolve");
        });
    });
}

fn bench_cloud(c: &mut Criterion) {
    let rt = Runtime::new().expect("rt");

    // Seed mock Google Drive server with 250 directory entries (including 3 payload blobs).
    let mut files: Vec<BenchFile> = Vec::with_capacity(250);
    let mut payload = HashMap::new();
    for size in [1024usize, 1024 * 1024, 16 * 1024 * 1024] {
        let name = format!("blob_{size}");
        files.push(BenchFile {
            id: name.clone(),
            name: name.clone(),
            data: Vec::new(),
        });
        payload.insert(name, vec![0xA5u8; size]);
    }
    for i in 0..247 {
        files.push(BenchFile {
            id: format!("f_{i:03}"),
            name: format!("item_{i:03}.bin"),
            data: Vec::new(),
        });
    }
    let state = BenchState {
        files: Arc::new(files),
        payload: Arc::new(payload),
        refresh_hits: Arc::new(AtomicUsize::new(0)),
        next_id: Arc::new(AtomicUsize::new(1)),
    };
    let base = rt.block_on(start_server(state.clone()));
    let store: Arc<dyn CredentialStore> = Arc::new(InMemoryCredentialStore::new());
    let http = NetworkPolicy::default().build_http_client().expect("http");

    let gdrive = make_provider("gdrive-bench", &base, Arc::clone(&store), http.clone());
    let cred = CredentialId::new("bench:gdrive-bench").expect("cred");
    let valid = AuthTokenSet {
        access_token: SecretString::from("valid_tok"),
        refresh_token: Some(SecretString::from("rt_bench")),
        expires_at: Some(time::OffsetDateTime::now_utc() + time::Duration::hours(1)),
        scope: Some(GoogleDriveScope::DriveFile.as_uri().to_owned()),
        token_type: Some("Bearer".to_owned()),
    };
    TokenManager::new(Arc::clone(&store), http.clone())
        .save_tokens(&cred, &valid)
        .expect("save tok");

    // 2. Paginated directory listing (250 entries across 3 pages).
    let root_path = ProviderPath::root();
    c.bench_function("gdrive_mock_list_250_paginated", |b| {
        b.iter(|| rt.block_on(gdrive.list(&root_path)).expect("list"));
    });

    // 3. 8-way concurrent single-flight token refresh coordination.
    c.bench_function("oauth_concurrent_refresh_8_way", |b| {
        let tm = TokenManager::new(Arc::clone(&store), http.clone());
        let rc = CredentialId::new("bench:refresh-8way").expect("cred");
        let oauth_cfg = OAuthClientConfig {
            client_id: "bench-client".to_owned(),
            client_secret: None,
            auth_url: format!("{base}/auth"),
            token_url: format!("{base}/token"),
            revoke_url: None,
        };
        let expired = AuthTokenSet {
            access_token: SecretString::from("old"),
            refresh_token: Some(SecretString::from("rt_bench")),
            expires_at: Some(time::OffsetDateTime::now_utc() - time::Duration::minutes(5)),
            scope: Some(GoogleDriveScope::DriveFile.as_uri().to_owned()),
            token_type: Some("Bearer".to_owned()),
        };
        b.iter(|| {
            tm.save_tokens(&rc, &expired).expect("seed expired");
            state.refresh_hits.store(0, Ordering::Relaxed);
            rt.block_on(async {
                let mut handles = Vec::new();
                for _ in 0..8 {
                    let tm_c = tm.clone();
                    let rc_c = rc.clone();
                    let oc_c = oauth_cfg.clone();
                    handles.push(tokio::spawn(async move {
                        tm_c.get_valid_access_token(&rc_c, &oc_c)
                            .await
                            .expect("refresh")
                    }));
                }
                for h in handles {
                    let _ = h.await.expect("join");
                }
            });
            assert_eq!(state.refresh_hits.load(Ordering::Relaxed), 1);
        });
    });

    // 4. Mock cloud transfer throughput (1 KiB, 1 MiB, 16 MiB) to MemoryProvider.
    let mem = MemoryProvider::new(ProviderId::new("mem-dst").expect("pid"), "Mem").expect("mem");
    let mut group = c.benchmark_group("cloud_mock_download_to_mem");
    group.sample_size(20);
    for size in [1024usize, 1024 * 1024, 16 * 1024 * 1024] {
        let source_path = ProviderPath::parse(format!("blob_{size}")).expect("p");
        let target_path = ProviderPath::parse(format!("out_{size}.bin")).expect("p");
        let source_virtual = VirtualPath::from_parts(&gdrive.descriptor().id, &source_path);
        let target_virtual = VirtualPath::from_parts(&mem.descriptor().id, &target_path);
        let opts = TransferOptions {
            buffer_size: 1024 * 1024,
            overwrite: OverwritePolicy::Overwrite,
            verify_blake3: true,
        };
        let cancel = CancellationToken::new();
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |b, _| {
            b.iter(|| {
                rt.block_on(copy_between_providers(
                    TransferEndpoint {
                        provider: &gdrive,
                        path: &source_path,
                        label: &source_virtual,
                    },
                    TransferEndpoint {
                        provider: &mem,
                        path: &target_path,
                        label: &target_virtual,
                    },
                    &opts,
                    &cancel,
                    None,
                ))
                .expect("copy")
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_registry_scale, bench_cloud);
criterion_main!(benches);
