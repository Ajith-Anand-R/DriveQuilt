//! Loopback `WebDAV` wire contracts for conditional create/copy/move;
//! these do not certify live `WebDAV` or Alpha Cloud servers.

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use drivequilt_core::{DriveQuiltError, OverwritePolicy, ProviderId, ProviderPath};
use drivequilt_storage::{NetworkPolicy, StorageProvider, WebDavConfig, WebDavProvider};
use secrecy::SecretString;
use tokio::sync::Mutex;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Default)]
struct Store {
    files: HashMap<String, Vec<u8>>,
    /// Recorded `(method, path, header_value)` for conditional checks.
    requests: Vec<(String, String, Option<String>)>,
    /// When set, inject this path with `race_bytes` right before handling PUT/COPY/MOVE.
    race_target: Option<(String, Vec<u8>)>,
    /// When true, return HTTP 401 on COPY.
    unauthorized_copy: bool,
}

type Shared = Arc<Mutex<Store>>;

fn normalize_path(uri_or_url: &str) -> String {
    let raw =
        url::Url::parse(uri_or_url).map_or_else(|_| uri_or_url.to_owned(), |u| u.path().to_owned());
    let trimmed = raw.trim_matches('/');
    percent_decode(trimmed)
}

fn percent_decode(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

async fn handler(
    State(shared): State<Shared>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let path = normalize_path(uri.path());
    let mut store = shared.lock().await;

    match method.as_str() {
        "OPTIONS" => (StatusCode::OK, [("DAV", "1, 2")], "").into_response(),
        "MKCOL" => StatusCode::CREATED.into_response(),
        "HEAD" => store.files.get(&path).map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |data| {
                (
                    StatusCode::OK,
                    [
                        (header::CONTENT_LENGTH, data.len().to_string()),
                        (header::ETAG, "\"fixture\"".to_owned()),
                    ],
                )
                    .into_response()
            },
        ),
        "GET" => store.files.get(&path).map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |data| (StatusCode::OK, Bytes::from(data.clone())).into_response(),
        ),
        "PUT" => {
            let cond = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            store
                .requests
                .push(("PUT".to_owned(), path.clone(), cond.clone()));
            if let Some((race_path, race_bytes)) = store.race_target.take() {
                store.files.insert(race_path, race_bytes);
            }
            if cond.as_deref() == Some("*") && store.files.contains_key(&path) {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            store.files.insert(path, body.to_vec());
            StatusCode::CREATED.into_response()
        }
        "COPY" => {
            if store.unauthorized_copy {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let overwrite = headers
                .get("Overwrite")
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let Some(dest_hdr) = headers.get("Destination").and_then(|v| v.to_str().ok()) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let dest = normalize_path(dest_hdr);
            store
                .requests
                .push(("COPY".to_owned(), dest.clone(), overwrite.clone()));
            if let Some((race_path, race_bytes)) = store.race_target.take() {
                store.files.insert(race_path, race_bytes);
            }
            let Some(src_bytes) = store.files.get(&path).cloned() else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if overwrite.as_deref() == Some("F") && store.files.contains_key(&dest) {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            let existed = store.files.insert(dest, src_bytes).is_some();
            if existed {
                StatusCode::NO_CONTENT.into_response()
            } else {
                StatusCode::CREATED.into_response()
            }
        }
        "MOVE" => {
            let overwrite = headers
                .get("Overwrite")
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let Some(dest_hdr) = headers.get("Destination").and_then(|v| v.to_str().ok()) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let dest = normalize_path(dest_hdr);
            store
                .requests
                .push(("MOVE".to_owned(), dest.clone(), overwrite.clone()));
            if let Some((race_path, race_bytes)) = store.race_target.take() {
                store.files.insert(race_path, race_bytes);
            }
            let Some(src_bytes) = store.files.get(&path).cloned() else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if overwrite.as_deref() == Some("F") && store.files.contains_key(&dest) {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            store.files.remove(&path);
            store.files.insert(dest, src_bytes);
            StatusCode::CREATED.into_response()
        }
        "PROPFIND" => {
            let Some(data) = store.files.get(&path) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let xml = format!(
                r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/{path}</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getetag>"fixture"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#,
                data.len()
            );
            (
                StatusCode::MULTI_STATUS,
                [(header::CONTENT_TYPE, "application/xml")],
                xml,
            )
                .into_response()
        }
        "DELETE" => {
            store.files.remove(&path);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn spawn(root: &str) -> Result<(WebDavProvider, Shared), Box<dyn std::error::Error>> {
    let store = Arc::new(Mutex::new(Store::default()));
    let app = Router::new()
        .fallback(handler)
        .with_state(Arc::clone(&store));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let endpoint = format!("http://127.0.0.1:{}/dav", listener.local_addr()?.port());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let provider = WebDavProvider::new(WebDavConfig {
        id: ProviderId::new("dav-cond")?,
        display_name: "WebDAV Conditional Fixture".to_owned(),
        endpoint,
        root: root.to_owned(),
        username: "user".to_owned(),
        password: SecretString::from("secret"),
        allow_insecure_http: true,
        disable_depth_infinity: true,
        is_alpha_cloud: false,
        network: NetworkPolicy::default(),
    })?;
    Ok((provider, store))
}

#[tokio::test]
async fn webdav_writer_sends_if_none_match_and_preserves_racing_target() -> TestResult {
    let (provider, store) = spawn("/workspace").await?;
    assert!(!provider.capabilities().create_no_replace);

    for (policy, expected_header) in [
        (OverwritePolicy::Fail, Some("*".to_owned())),
        (OverwritePolicy::Skip, Some("*".to_owned())),
        (OverwritePolicy::Overwrite, None),
    ] {
        let name = format!("put-{policy:?}.txt");
        let path = ProviderPath::parse(&name)?;
        let key = format!("dav/workspace/{name}");
        let mut writer = provider.open_writer(&path, policy).await?;
        writer.write_chunk(Bytes::from_static(b"incoming")).await?;
        store.lock().await.requests.clear();
        if policy != OverwritePolicy::Overwrite {
            store.lock().await.race_target = Some((key.clone(), b"existing".to_vec()));
        }
        let outcome = writer.finish().await;
        let seen = store.lock().await.requests.clone();
        assert_eq!(seen, vec![("PUT".to_owned(), key.clone(), expected_header)]);
        if policy == OverwritePolicy::Overwrite {
            assert!(outcome.is_ok(), "overwrite should succeed: {outcome:?}");
            assert_eq!(
                store.lock().await.files.get(&key).map(Vec::as_slice),
                Some(b"incoming".as_slice())
            );
        } else {
            assert!(
                matches!(outcome, Err(DriveQuiltError::AlreadyExists { .. })),
                "racing target must yield AlreadyExists: {outcome:?}"
            );
            assert_eq!(
                store.lock().await.files.get(&key).map(Vec::as_slice),
                Some(b"existing".as_slice())
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn webdav_copy_sends_overwrite_false_and_preserves_racing_target() -> TestResult {
    let (provider, store) = spawn("/sub root").await?;
    let src = ProviderPath::parse("café source.txt")?;
    let src_key = "dav/sub root/café source.txt".to_owned();
    store
        .lock()
        .await
        .files
        .insert(src_key, b"source-bytes".to_vec());

    // Fail policy against a racing target preserves target and returns AlreadyExists.
    let fail_dst = ProviderPath::parse("fail target.txt")?;
    let fail_key = "dav/sub root/fail target.txt".to_owned();
    store.lock().await.race_target = Some((fail_key.clone(), b"winner".to_vec()));
    let fail_err = provider.copy(&src, &fail_dst, OverwritePolicy::Fail).await;
    assert!(matches!(
        fail_err,
        Err(DriveQuiltError::AlreadyExists { .. })
    ));
    assert_eq!(
        store.lock().await.files.get(&fail_key).map(Vec::as_slice),
        Some(b"winner".as_slice())
    );
    assert_eq!(
        store.lock().await.requests.last(),
        Some(&("COPY".to_owned(), fail_key, Some("F".to_owned())))
    );

    // Skip policy against a racing target preserves target and returns existing metadata.
    let skip_dst = ProviderPath::parse("skip target.txt")?;
    let skip_key = "dav/sub root/skip target.txt".to_owned();
    store.lock().await.race_target = Some((skip_key.clone(), b"keep-me".to_vec()));
    let skip_meta = provider
        .copy(&src, &skip_dst, OverwritePolicy::Skip)
        .await?;
    assert_eq!(skip_meta.size_bytes, Some(b"keep-me".len() as u64));
    assert_eq!(
        store.lock().await.files.get(&skip_key).map(Vec::as_slice),
        Some(b"keep-me".as_slice())
    );

    // Uncontested conditional copy succeeds and writes exact source bytes.
    let ok_dst = ProviderPath::parse("fresh.txt")?;
    let ok_key = "dav/sub root/fresh.txt".to_owned();
    let ok_meta = provider.copy(&src, &ok_dst, OverwritePolicy::Fail).await?;
    assert_eq!(ok_meta.size_bytes, Some(b"source-bytes".len() as u64));
    assert_eq!(
        store.lock().await.files.get(&ok_key).map(Vec::as_slice),
        Some(b"source-bytes".as_slice())
    );

    // Unauthorized response surfaces NeedsReauth-style ProviderUnavailable error.
    store.lock().await.unauthorized_copy = true;
    let auth_err = provider
        .copy(
            &src,
            &ProviderPath::parse("auth.txt")?,
            OverwritePolicy::Fail,
        )
        .await;
    assert!(matches!(
        auth_err,
        Err(DriveQuiltError::ProviderUnavailable { ref reason, .. })
            if reason.contains("re-authentication")
    ));
    Ok(())
}

#[tokio::test]
async fn webdav_rename_sends_overwrite_false_and_preserves_racing_target() -> TestResult {
    let (provider, store) = spawn("/").await?;

    // Fail policy race preserves both source and racing target.
    let src_fail = ProviderPath::parse("src-fail.txt")?;
    let dst_fail = ProviderPath::parse("dst-fail.txt")?;
    store
        .lock()
        .await
        .files
        .insert("dav/src-fail.txt".to_owned(), b"src".to_vec());
    store.lock().await.race_target = Some(("dav/dst-fail.txt".to_owned(), b"race-winner".to_vec()));
    let err = provider
        .rename(&src_fail, &dst_fail, OverwritePolicy::Fail)
        .await;
    assert!(matches!(err, Err(DriveQuiltError::AlreadyExists { .. })));
    assert_eq!(
        store
            .lock()
            .await
            .files
            .get("dav/src-fail.txt")
            .map(Vec::as_slice),
        Some(b"src".as_slice())
    );
    assert_eq!(
        store
            .lock()
            .await
            .files
            .get("dav/dst-fail.txt")
            .map(Vec::as_slice),
        Some(b"race-winner".as_slice())
    );
    assert_eq!(
        store.lock().await.requests.last(),
        Some(&(
            "MOVE".to_owned(),
            "dav/dst-fail.txt".to_owned(),
            Some("F".to_owned()),
        ))
    );

    // Skip policy race returns Ok(()) and preserves both source and racing target.
    let src_skip = ProviderPath::parse("src-skip.txt")?;
    let dst_skip = ProviderPath::parse("dst-skip.txt")?;
    store
        .lock()
        .await
        .files
        .insert("dav/src-skip.txt".to_owned(), b"src2".to_vec());
    store.lock().await.race_target = Some(("dav/dst-skip.txt".to_owned(), b"existing2".to_vec()));
    provider
        .rename(&src_skip, &dst_skip, OverwritePolicy::Skip)
        .await?;
    assert_eq!(
        store
            .lock()
            .await
            .files
            .get("dav/src-skip.txt")
            .map(Vec::as_slice),
        Some(b"src2".as_slice())
    );
    assert_eq!(
        store
            .lock()
            .await
            .files
            .get("dav/dst-skip.txt")
            .map(Vec::as_slice),
        Some(b"existing2".as_slice())
    );

    Ok(())
}
