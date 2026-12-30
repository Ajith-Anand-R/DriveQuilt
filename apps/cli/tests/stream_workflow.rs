//! End-to-end loopback media streaming & range-seek verification tests.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use drivequilt_core::{ProviderId, VirtualPath};
use drivequilt_storage::{LocalFsProvider, StorageRegistry};
use drivequilt_stream::StreamServer;
use tempfile::TempDir;

#[tokio::test]
async fn loopback_stream_enforces_token_serves_byte_ranges_and_cleans_up() {
    let tmp = TempDir::new().expect("temp");
    let media_bytes: Vec<u8> = (0..16_384)
        .map(|i| u8::try_from(i % 251).expect("u8"))
        .collect();
    std::fs::write(tmp.path().join("sample.mp4"), &media_bytes).expect("write media");

    let provider =
        LocalFsProvider::new(ProviderId::new("media").expect("pid"), "Media", tmp.path())
            .expect("local");
    let registry = StorageRegistry::new();
    registry.register(Arc::new(provider)).expect("register");

    let handle = StreamServer::start_loopback(Arc::new(registry))
        .await
        .expect("start loopback");
    assert!(handle.addr().ip().is_loopback());

    let vp = VirtualPath::parse("/media/sample.mp4").expect("vp");
    let url = handle.stream_url(&vp);
    let url_tok = handle.stream_url_with_token(&vp);
    let client = reqwest::Client::new();

    // 1. Unauthenticated request must be rejected with 401.
    let unauth = client.get(&url).send().await.expect("unauth req");
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Range read returns exact 206 slice without full download.
    let part = client
        .get(url_tok.as_str())
        .header(reqwest::header::RANGE, "bytes=100-199")
        .send()
        .await
        .expect("range req");
    assert_eq!(part.status(), reqwest::StatusCode::PARTIAL_CONTENT);
    let slice = part.bytes().await.expect("slice bytes");
    assert_eq!(slice.as_ref(), &media_bytes[100..200]);

    // 3. Seeking near EOF works.
    let tail = client
        .get(url_tok.as_str())
        .header(reqwest::header::RANGE, "bytes=16374-16383")
        .send()
        .await
        .expect("tail req");
    assert_eq!(tail.status(), reqwest::StatusCode::PARTIAL_CONTENT);
    let tail_bytes = tail.bytes().await.expect("tail bytes");
    assert_eq!(tail_bytes.as_ref(), &media_bytes[16_374..16_384]);

    // 4. Out-of-bounds range returns 416.
    let bad = client
        .get(url_tok.as_str())
        .header(reqwest::header::RANGE, "bytes=999999-1000000")
        .send()
        .await
        .expect("bad range");
    assert_eq!(bad.status(), reqwest::StatusCode::RANGE_NOT_SATISFIABLE);

    // 5. Graceful shutdown releases port cleanly.
    handle.shutdown().await.expect("shutdown");
    assert!(
        client.get(&url).send().await.is_err(),
        "server should refuse connections after shutdown"
    );
}
