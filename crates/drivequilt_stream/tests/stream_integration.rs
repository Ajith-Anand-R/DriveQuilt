//! Integration tests for the loopback byte-range media streaming server.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::Range;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltResult, EntryMetadata, OverwritePolicy, ProviderCapabilities, ProviderDescriptor,
    ProviderHealth, ProviderId, ProviderPath, QuotaInfo, VirtualPath,
};
use drivequilt_storage::{
    BoxByteStream, MemoryProvider, StorageProvider, StorageRegistry, StorageWriter,
};
use drivequilt_stream::{
    StreamError, StreamServer, StreamServerConfig, StreamServerHandle, validate_loopback,
};
use reqwest::StatusCode;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Decorator provider that counts `read_stream` invocations and optionally hides `range_read`.
struct SpyProvider {
    inner: Arc<dyn StorageProvider>,
    range_read_override: Option<bool>,
    read_stream_calls: Arc<AtomicUsize>,
}

impl SpyProvider {
    fn new(
        inner: Arc<dyn StorageProvider>,
        range_read_override: Option<bool>,
        read_stream_calls: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            inner,
            range_read_override,
            read_stream_calls,
        }
    }
}

impl StorageProvider for SpyProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut desc = self.inner.descriptor();
        if let Some(flag) = self.range_read_override {
            desc.capabilities.range_read = flag;
        }
        desc
    }

    fn capabilities(&self) -> ProviderCapabilities {
        let mut cap = self.inner.capabilities();
        if let Some(flag) = self.range_read_override {
            cap.range_read = flag;
        }
        cap
    }

    fn health<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = ProviderHealth> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.health()
    }

    fn quota<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<QuotaInfo>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.quota()
    }

    fn list<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<Vec<EntryMetadata>>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.list(path)
    }

    fn stat<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<EntryMetadata>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.stat(path)
    }

    fn exists<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<bool>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.exists(path)
    }

    fn create_dir<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<()>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.create_dir(path)
    }

    fn read_stream<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
        range: Option<Range<u64>>,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<BoxByteStream>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.read_stream_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read_stream(path, range)
    }

    fn read_range<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
        range: Range<u64>,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<Bytes>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.read_range(path, range)
    }

    fn open_writer<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
        overwrite: OverwritePolicy,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<Box<dyn StorageWriter>>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.open_writer(path, overwrite)
    }

    fn delete_file<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<()>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.delete_file(path)
    }

    fn delete_empty_dir<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<()>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.delete_empty_dir(path)
    }

    fn copy<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        from: &'life1 ProviderPath,
        to: &'life2 ProviderPath,
        overwrite: OverwritePolicy,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<EntryMetadata>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.copy(from, to, overwrite)
    }

    fn rename<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        from: &'life1 ProviderPath,
        to: &'life2 ProviderPath,
        overwrite: OverwritePolicy,
    ) -> Pin<Box<dyn Future<Output = DriveQuiltResult<()>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.rename(from, to, overwrite)
    }
}

async fn write_bytes(provider: &dyn StorageProvider, rel: &str, data: &[u8]) -> TestResult {
    let path = ProviderPath::parse(rel)?;
    let mut writer = provider
        .open_writer(&path, OverwritePolicy::Overwrite)
        .await?;
    writer.write_chunk(Bytes::copy_from_slice(data)).await?;
    let _meta = writer.finish().await?;
    Ok(())
}

async fn setup_server(
    range_read_override: Option<bool>,
) -> TestResult<(StreamServerHandle, Arc<MemoryProvider>, Arc<AtomicUsize>)> {
    let id = ProviderId::new("media")?;
    let mem = Arc::new(MemoryProvider::new(id, "Memory Media")?);
    let read_calls = Arc::new(AtomicUsize::new(0));
    let spy: Arc<dyn StorageProvider> = Arc::new(SpyProvider::new(
        Arc::clone(&mem) as Arc<dyn StorageProvider>,
        range_read_override,
        Arc::clone(&read_calls),
    ));

    let registry = Arc::new(StorageRegistry::new());
    registry.register(spy)?;
    let handle = StreamServer::start_loopback(registry).await?;
    Ok((handle, mem, read_calls))
}

async fn send_raw_request(addr: SocketAddr, raw_req: &str) -> TestResult<String> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.write_all(raw_req.as_bytes()).await?;
    stream.flush().await?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn parse_status_code(raw_http: &str) -> TestResult<u16> {
    let line = raw_http.lines().next().ok_or("empty HTTP response")?;
    let code_str = line
        .split_whitespace()
        .nth(1)
        .ok_or("missing HTTP status code")?;
    Ok(code_str.parse::<u16>()?)
}

#[tokio::test]
async fn refuses_non_loopback_bind_addresses() -> TestResult {
    let registry = Arc::new(StorageRegistry::new());
    let forbidden = [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)), 8080),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8080),
    ];

    // Confirm IPv4 and IPv6 loopback addresses are accepted.
    let v4_loop = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let v6_loop = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0);
    assert!(validate_loopback(v4_loop).is_ok());
    assert!(validate_loopback(v6_loop).is_ok());
    assert!(StreamServerConfig::new(v4_loop).is_ok());
    assert!(StreamServerConfig::new(v6_loop).is_ok());

    for addr in forbidden {
        assert!(matches!(
            validate_loopback(addr),
            Err(StreamError::NonLoopbackAddress { .. })
        ));
        assert!(matches!(
            StreamServerConfig::new(addr),
            Err(StreamError::NonLoopbackAddress { .. })
        ));
    }

    let handle = StreamServer::start(Arc::clone(&registry), StreamServerConfig::loopback()).await?;
    assert!(handle.addr().ip().is_loopback());
    handle.shutdown().await?;

    Ok(())
}

#[tokio::test]
async fn token_and_handle_debug_redact_secrets() -> TestResult {
    let (handle, _mem, _calls) = setup_server(None).await?;
    let secret = handle.token().expose_secret().to_owned();
    assert_eq!(secret.len(), 64);

    let tok_debug = format!("{:?}", handle.token());
    let tok_display = format!("{}", handle.token());
    let handle_debug = format!("{handle:?}");

    assert!(!tok_debug.contains(&secret));
    assert!(!tok_display.contains(&secret));
    assert!(!handle_debug.contains(&secret));
    assert!(tok_debug.contains("[REDACTED]"));
    assert!(handle_debug.contains("[REDACTED]"));

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn rejects_missing_wrong_spoofed_and_duplicate_tokens() -> TestResult {
    let (handle, mem, _calls) = setup_server(None).await?;
    write_bytes(mem.as_ref(), "clip.mp4", b"0123456789").await?;
    let vpath = VirtualPath::parse("/media/clip.mp4")?;
    let url = handle.stream_url(&vpath);
    let client = reqwest::Client::new();

    // Missing token
    let resp = client.get(&url).send().await?;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(resp.headers().get("www-authenticate").is_some());

    // Wrong Bearer token
    let resp = client
        .get(&url)
        .header("Authorization", "Bearer wrongtoken")
        .send()
        .await?;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Wrong query token
    let resp = client.get(format!("{url}?token=wrongtoken")).send().await?;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Spoofed Authorization header must NOT fall back to valid query token
    let resp = client
        .get(handle.stream_url_with_token(&vpath).as_str())
        .header("Authorization", "Bearer wrongtoken")
        .send()
        .await?;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Duplicate token query parameters rejected
    let secret = handle.token().expose_secret();
    let resp = client
        .get(format!("{url}?token={secret}&token={secret}"))
        .send()
        .await?;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn rejects_non_loopback_host_header() -> TestResult {
    let (handle, mem, _calls) = setup_server(None).await?;
    write_bytes(mem.as_ref(), "clip.mp4", b"hello").await?;
    let token = handle.token().expose_secret();

    let raw = format!(
        "GET /stream/media/clip.mp4 HTTP/1.1\r\nHost: evil.example:8080\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    let resp = send_raw_request(handle.addr(), &raw).await?;
    assert_eq!(parse_status_code(&resp)?, 403);

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn full_get_and_head_headers_and_zero_stream_on_head() -> TestResult {
    let (handle, mem, read_calls) = setup_server(None).await?;
    let payload: Vec<u8> = (0..1024)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    write_bytes(mem.as_ref(), "movies/sample.mp4", &payload).await?;

    let vpath = VirtualPath::parse("/media/movies/sample.mp4")?;
    let url = handle.stream_url(&vpath);
    let client = reqwest::Client::new();

    // HEAD returns headers without opening provider stream
    let head = client
        .head(&url)
        .bearer_auth(handle.token().expose_secret())
        .send()
        .await?;
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(
        head.headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );
    assert_eq!(
        head.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some("1024")
    );
    assert_eq!(
        head.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("video/mp4")
    );
    assert_eq!(
        head.headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        head.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        head.headers()
            .get("referrer-policy")
            .and_then(|v| v.to_str().ok()),
        Some("no-referrer")
    );
    assert!(head.bytes().await?.is_empty());
    assert_eq!(read_calls.load(Ordering::SeqCst), 0);

    // GET via Authorization header
    let resp = client
        .get(&url)
        .bearer_auth(handle.token().expose_secret())
        .send()
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.bytes().await?.as_ref(), payload.as_slice());
    assert_eq!(read_calls.load(Ordering::SeqCst), 1);

    // GET via ?token= query param
    let resp = client
        .get(handle.stream_url_with_token(&vpath).as_str())
        .send()
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.bytes().await?.as_ref(), payload.as_slice());

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn byte_ranges_partial_open_and_clamped() -> TestResult {
    let (handle, mem, _read_calls) = setup_server(None).await?;
    let payload: Vec<u8> = b"abcdefghijklmnopqrstuvwxyz0123456789".to_vec();
    let total = payload.len();
    write_bytes(mem.as_ref(), "alpha.bin", &payload).await?;

    let vpath = VirtualPath::parse("/media/alpha.bin")?;
    let url = handle.stream_url(&vpath);
    let client = reqwest::Client::new();
    let token = handle.token().expose_secret();

    // Explicit range bytes=5-14
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=5-14")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 5-14/36")
    );
    assert_eq!(
        r.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some("10")
    );
    assert_eq!(
        r.headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );
    assert_eq!(r.bytes().await?.as_ref(), &payload[5..=14]);

    // Single byte bytes=0-0
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=0-0")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 0-0/36")
    );
    assert_eq!(r.bytes().await?.as_ref(), &payload[0..1]);

    // Open-ended bytes=26-
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=26-")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 26-35/36")
    );
    assert_eq!(r.bytes().await?.as_ref(), &payload[26..total]);

    // Clamped end bytes=30-9999
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=30-9999")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 30-35/36")
    );
    assert_eq!(r.bytes().await?.as_ref(), &payload[30..total]);

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn byte_ranges_suffix_head_and_416() -> TestResult {
    let (handle, mem, read_calls) = setup_server(None).await?;
    let payload: Vec<u8> = b"abcdefghijklmnopqrstuvwxyz0123456789".to_vec();
    let total = payload.len();
    write_bytes(mem.as_ref(), "alpha.bin", &payload).await?;

    let vpath = VirtualPath::parse("/media/alpha.bin")?;
    let url = handle.stream_url(&vpath);
    let client = reqwest::Client::new();
    let token = handle.token().expose_secret();

    // Suffix bytes=-10
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=-10")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 26-35/36")
    );
    assert_eq!(r.bytes().await?.as_ref(), &payload[26..total]);

    // Oversized suffix bytes=-9999
    let r = client
        .get(&url)
        .bearer_auth(token)
        .header("Range", "bytes=-9999")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 0-35/36")
    );
    assert_eq!(r.bytes().await?.as_ref(), payload.as_slice());

    // HEAD with Range does not invoke read_stream
    let calls_before = read_calls.load(Ordering::SeqCst);
    let r = client
        .head(&url)
        .bearer_auth(token)
        .header("Range", "bytes=2-5")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 2-5/36")
    );
    assert_eq!(
        r.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some("4")
    );
    assert!(r.bytes().await?.is_empty());
    assert_eq!(read_calls.load(Ordering::SeqCst), calls_before);

    // Invalid/unsatisfiable ranges -> 416
    for bad in [
        "bytes=36-40",
        "bytes=20-10",
        "bytes=-0",
        "bytes=-",
        "bytes=abc",
        "bytes=0-1, 4-5",
    ] {
        let r = client
            .get(&url)
            .bearer_auth(token)
            .header("Range", bad)
            .send()
            .await?;
        assert_eq!(
            r.status(),
            StatusCode::RANGE_NOT_SATISFIABLE,
            "range: {bad}"
        );
        assert_eq!(
            r.headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok()),
            Some("bytes */36")
        );
    }

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn not_found_directory_root_and_path_traversal_rejected() -> TestResult {
    let (handle, mem, _calls) = setup_server(None).await?;
    mem.create_dir(&ProviderPath::parse("folder")?).await?;
    write_bytes(mem.as_ref(), "folder/file.txt", b"secret").await?;

    let client = reqwest::Client::new();
    let token = handle.token().expose_secret();

    // Missing file -> 404
    let r = client
        .get(format!("{}/stream/media/missing.mp4", handle.base_url()))
        .bearer_auth(token)
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    // Unknown provider -> 404
    let r = client
        .get(format!("{}/stream/unknown/file.mp4", handle.base_url()))
        .bearer_auth(token)
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    // Directory -> 400
    let r = client
        .get(format!("{}/stream/media/folder", handle.base_url()))
        .bearer_auth(token)
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);

    // Raw TCP requests (no client-side URL normalization)
    let bad_paths = [
        "/stream",
        "/stream/",
        "/stream/media",
        "/stream/media/../secret.txt",
        "/stream/media/%2e%2e/secret.txt",
        "/stream/media/%2E%2E%2Fsecret.txt",
        "/stream/media/a%5cb",
        "/stream/media/a%00b",
    ];
    for path in bad_paths {
        let raw = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n",
            handle.addr()
        );
        let resp = send_raw_request(handle.addr(), &raw).await?;
        let code = parse_status_code(&resp)?;
        assert_eq!(code, 400, "expected 400 for {path}, got {code}");
    }

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn provider_without_range_read_surfaces_sequential_only() -> TestResult {
    let (handle, mem, _calls) = setup_server(Some(false)).await?;
    let payload = b"sequential stream payload";
    write_bytes(mem.as_ref(), "audio.ogg", payload).await?;

    let vpath = VirtualPath::parse("/media/audio.ogg")?;
    let client = reqwest::Client::new();
    let resp = client
        .get(handle.stream_url(&vpath))
        .bearer_auth(handle.token().expose_secret())
        .header("Range", "bytes=0-4")
        .send()
        .await?;

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("none")
    );
    assert_eq!(
        resp.headers()
            .get("x-drivequilt-seek")
            .and_then(|v| v.to_str().ok()),
        Some("unavailable; sequential stream only")
    );
    assert_eq!(resp.bytes().await?.as_ref(), payload.as_slice());

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn streams_large_chunked_empty_and_unicode_files() -> TestResult {
    let (handle, mem, _calls) = setup_server(None).await?;

    // Empty file
    write_bytes(mem.as_ref(), "empty.bin", &[]).await?;
    // Large file spanning multiple 256 KiB slices
    let large: Vec<u8> = (0..(700 * 1024))
        .map(|i| u8::try_from((i * 31) % 256).unwrap_or(0))
        .collect();
    write_bytes(mem.as_ref(), "big/movie.webm", &large).await?;
    // Unicode & spaces
    let unicode_payload = b"hello unicode media";
    write_bytes(
        mem.as_ref(),
        "caf\u{00e9}/my video clip.mp4",
        unicode_payload,
    )
    .await?;

    let client = reqwest::Client::new();
    let token = handle.token().expose_secret();

    // Empty GET -> 200, Range -> 416
    let empty_url = handle.stream_url(&VirtualPath::parse("/media/empty.bin")?);
    let r = client.get(&empty_url).bearer_auth(token).send().await?;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(
        r.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some("0")
    );
    assert!(r.bytes().await?.is_empty());

    let r = client
        .get(&empty_url)
        .bearer_auth(token)
        .header("Range", "bytes=0-0")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    // Large file full stream + cross-chunk slice
    let big_url = handle.stream_url(&VirtualPath::parse("/media/big/movie.webm")?);
    let r = client.get(&big_url).bearer_auth(token).send().await?;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.bytes().await?.as_ref(), large.as_slice());

    let r = client
        .get(&big_url)
        .bearer_auth(token)
        .header("Range", "bytes=262140-262150")
        .send()
        .await?;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.bytes().await?.as_ref(), &large[262_140..=262_150]);

    // Unicode + spaces
    let unicode_url =
        handle.stream_url(&VirtualPath::parse("/media/caf\u{00e9}/my video clip.mp4")?);
    let r = client.get(&unicode_url).bearer_auth(token).send().await?;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.bytes().await?.as_ref(), unicode_payload.as_slice());

    handle.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn graceful_shutdown_closes_listener() -> TestResult {
    let (handle, _mem, _calls) = setup_server(None).await?;
    let addr = handle.addr();
    handle.shutdown().await?;
    assert!(TcpStream::connect(addr).await.is_err());
    Ok(())
}
