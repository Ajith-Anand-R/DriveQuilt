//! Loopback-only, token-authenticated Axum HTTP byte-range streaming server.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::header::{
    ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
    HOST, RANGE, REFERRER_POLICY, WWW_AUTHENTICATE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use drivequilt_core::{DriveQuiltError, EntryKind, VirtualPath};
use drivequilt_storage::StorageRegistry;
use futures::{StreamExt, stream};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use crate::error::StreamError;
use crate::mime::resolve_content_type;
use crate::range::{
    RangeOutcome, format_content_range, format_unsatisfiable_content_range, parse_range_header,
};
use crate::token::{SessionToken, extract_bearer_token, extract_query_token};

/// Maximum outbound chunk size sliced zero-copy from provider byte streams (256 KiB).
const MAX_STREAM_CHUNK_BYTES: usize = 256 * 1024;

/// Header surfaced when a backend lacks random-access `range_read` support.
const SEEK_STATUS_HEADER: &str = "x-drivequilt-seek";
const SEEK_UNAVAILABLE_VALUE: &str = "unavailable; sequential stream only";

/// Configuration for [`StreamServer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamServerConfig {
    bind_addr: SocketAddr,
}

impl StreamServerConfig {
    /// Default configuration binding strictly to `127.0.0.1:0` (ephemeral loopback port).
    #[must_use]
    pub const fn loopback() -> Self {
        Self {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        }
    }

    /// Creates a configuration bound to an explicit loopback socket address.
    ///
    /// Rejects `0.0.0.0`, `::`, LAN addresses, and any other non-loopback IP.
    pub fn new(bind_addr: SocketAddr) -> Result<Self, StreamError> {
        validate_loopback(bind_addr)?;
        Ok(Self { bind_addr })
    }

    /// Returns the configured loopback bind address.
    #[must_use]
    pub const fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }
}

impl Default for StreamServerConfig {
    fn default() -> Self {
        Self::loopback()
    }
}

/// Verifies that `addr` is strictly a loopback IPv4 (`127.0.0.0/8`) or IPv6 (`::1`) address.
pub fn validate_loopback(addr: SocketAddr) -> Result<(), StreamError> {
    if !addr.ip().is_loopback() {
        return Err(StreamError::NonLoopbackAddress { addr });
    }
    Ok(())
}

/// Shared immutable server state (zero secret logging in `Debug`).
#[derive(Clone)]
struct AppState {
    registry: Arc<StorageRegistry>,
    token: Arc<SessionToken>,
}

/// Running loopback media streaming server handle.
///
/// Dropping this handle triggers best-effort graceful shutdown of the background task.
/// Call [`Self::shutdown`] to await clean termination and observe task errors.
pub struct StreamServerHandle {
    addr: SocketAddr,
    token: Arc<SessionToken>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<(), std::io::Error>>>,
}

impl StreamServerHandle {
    /// Returns the actual bound loopback [`SocketAddr`].
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns the ephemeral per-session token (redacted in `Debug` / `Display`).
    #[must_use]
    pub fn token(&self) -> &SessionToken {
        self.token.as_ref()
    }

    /// Returns the loopback base URL (e.g., `http://127.0.0.1:49152`).
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns the token-free streaming URL for `virtual_path`.
    ///
    /// Pair with `Authorization: Bearer <token>` header when the client supports headers.
    #[must_use]
    pub fn stream_url(&self, virtual_path: &VirtualPath) -> String {
        format!(
            "{}/stream{}",
            self.base_url(),
            encode_virtual_path(virtual_path)
        )
    }

    /// Returns the streaming URL carrying `?token=<token>` for external players
    /// that cannot attach custom `Authorization` headers.
    ///
    /// Wrapped in [`Zeroizing`] — never log or persist this URL.
    #[must_use]
    pub fn stream_url_with_token(&self, virtual_path: &VirtualPath) -> Zeroizing<String> {
        Zeroizing::new(format!(
            "{}/stream{}?token={}",
            self.base_url(),
            encode_virtual_path(virtual_path),
            self.token.expose_secret()
        ))
    }

    /// Signals graceful shutdown and awaits completion of the server task.
    pub async fn shutdown(mut self) -> Result<(), StreamError> {
        if let Some(tx) = self.shutdown_tx.take() {
            // Receiver is only dropped if the server task already exited.
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.await
                .map_err(|err| StreamError::ServerTaskFailed(err.to_string()))?
                .map_err(|err| StreamError::ServerTaskFailed(err.to_string()))?;
        }
        Ok(())
    }
}

impl fmt::Debug for StreamServerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamServerHandle")
            .field("addr", &self.addr)
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

impl Drop for StreamServerHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            // Best-effort shutdown signal when the handle is dropped without calling `.shutdown()`.
            let _ = tx.send(());
        }
    }
}

/// Loopback-only, token-authenticated HTTP byte-range streaming server.
pub struct StreamServer;

impl StreamServer {
    /// Starts the streaming server bound strictly to `127.0.0.1:0`.
    pub async fn start_loopback(
        registry: Arc<StorageRegistry>,
    ) -> Result<StreamServerHandle, StreamError> {
        Self::start(registry, StreamServerConfig::loopback()).await
    }

    /// Starts the streaming server using `config` after enforcing loopback-only binding.
    pub async fn start(
        registry: Arc<StorageRegistry>,
        config: StreamServerConfig,
    ) -> Result<StreamServerHandle, StreamError> {
        validate_loopback(config.bind_addr)?;

        let listener =
            TcpListener::bind(config.bind_addr)
                .await
                .map_err(|err| StreamError::BindFailed {
                    addr: config.bind_addr,
                    reason: err.to_string(),
                })?;

        let local_addr = listener
            .local_addr()
            .map_err(|err| StreamError::LocalAddrFailed(err.to_string()))?;
        // Defense in depth: verify the OS-assigned address is still strictly loopback.
        validate_loopback(local_addr)?;

        let token = Arc::new(SessionToken::generate());
        let state = AppState {
            registry,
            token: Arc::clone(&token),
        };

        let router = Router::new()
            .route("/stream/{*path}", get(handle_stream).head(handle_stream))
            .route(
                "/stream",
                get(handle_root_rejected).head(handle_root_rejected),
            )
            .route(
                "/stream/",
                get(handle_root_rejected).head(handle_root_rejected),
            )
            .with_state(state);

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    drop(shutdown_rx.await);
                })
                .await
        });

        tracing::info!(addr = %local_addr, "loopback media streaming server started");

        Ok(StreamServerHandle {
            addr: local_addr,
            token,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }
}

async fn handle_root_rejected(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if let Err(resp) = authorize_request(&state, &headers, &uri) {
        return resp;
    }
    error_response(StatusCode::BAD_REQUEST, "cannot stream namespace root '/'")
}

async fn handle_stream(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if let Err(resp) = authorize_request(&state, &headers, &uri) {
        return resp;
    }

    let raw_suffix = match uri.path().strip_prefix("/stream/") {
        Some(s) if !s.is_empty() => s,
        _ => {
            return error_response(StatusCode::BAD_REQUEST, "cannot stream namespace root '/'");
        }
    };

    let virtual_path = match parse_virtual_path_from_uri(raw_suffix) {
        Ok(vp) => vp,
        Err(msg) => return error_response(StatusCode::BAD_REQUEST, msg),
    };

    let (provider, rel_path) = match state.registry.resolve(&virtual_path) {
        Ok(pair) => pair,
        Err(err) => return map_drivequilt_error(&err),
    };

    if rel_path.is_root() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "cannot stream a provider root directory",
        );
    }

    let meta = match provider.stat(&rel_path).await {
        Ok(m) => m,
        Err(err) => return map_drivequilt_error(&err),
    };

    match meta.kind {
        EntryKind::File => {}
        EntryKind::Directory => {
            return error_response(StatusCode::BAD_REQUEST, "cannot stream a directory");
        }
        EntryKind::VirtualDocument => {
            return error_response(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "virtual document cannot be byte-streamed directly",
            );
        }
        EntryKind::Symlink => {
            return error_response(
                StatusCode::FORBIDDEN,
                "symbolic links cannot be streamed directly",
            );
        }
    }

    let is_head = method == Method::HEAD;
    let capabilities = provider.capabilities();
    let content_type = resolve_content_type(&rel_path, meta.content_type.as_deref());
    let etag = meta.etag.as_deref();

    let Some(total_len) = meta.size_bytes else {
        return build_sequential_unknown_len_response(
            provider,
            &rel_path,
            is_head,
            &content_type,
            etag,
            capabilities.range_read,
        )
        .await;
    };

    if !capabilities.range_read {
        return build_full_response(
            provider,
            &rel_path,
            total_len,
            is_head,
            &content_type,
            etag,
            false,
        )
        .await;
    }

    let range_header = match headers.get(RANGE) {
        Some(value) => match value.to_str() {
            Ok(s) => Some(s),
            Err(_) => return range_not_satisfiable_response(total_len),
        },
        None => None,
    };

    match range_header.map(|h| parse_range_header(h, total_len)) {
        None | Some(RangeOutcome::None) => {
            build_full_response(
                provider,
                &rel_path,
                total_len,
                is_head,
                &content_type,
                etag,
                true,
            )
            .await
        }
        Some(RangeOutcome::Unsatisfiable) => range_not_satisfiable_response(total_len),
        Some(RangeOutcome::Partial(range)) => {
            build_partial_response(
                provider,
                &rel_path,
                range,
                total_len,
                is_head,
                &content_type,
                etag,
            )
            .await
        }
    }
}

/// Validates `Host` (DNS-rebinding defense) followed by constant-time session token auth.
fn authorize_request(state: &AppState, headers: &HeaderMap, uri: &Uri) -> Result<(), Response> {
    let Some(host_val) = headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        return Err(error_response(StatusCode::FORBIDDEN, "missing Host header"));
    };
    if !is_allowed_loopback_host(host_val) {
        tracing::warn!("rejected streaming request with non-loopback Host header");
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "Host header must be loopback (127.0.0.1, localhost, or [::1])",
        ));
    }

    let authorized = if let Some(auth_val) = headers.get(AUTHORIZATION) {
        auth_val
            .to_str()
            .ok()
            .and_then(extract_bearer_token)
            .is_some_and(|candidate| state.token.verify(candidate))
    } else if let Some(query) = uri.query() {
        extract_query_token(query).is_some_and(|candidate| state.token.verify(candidate))
    } else {
        false
    };

    if !authorized {
        let mut resp = error_response(StatusCode::UNAUTHORIZED, "missing or invalid stream token");
        resp.headers_mut().insert(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"drivequilt-stream\""),
        );
        return Err(resp);
    }

    Ok(())
}

/// Enforces `Host` is strictly `127.0.0.1`, `localhost`, or `[::1]` with an optional valid port.
fn is_allowed_loopback_host(raw: &str) -> bool {
    let host = raw.trim();
    if let Some(after_bracket) = host.strip_prefix('[') {
        let Some((ipv6, rest)) = after_bracket.split_once(']') else {
            return false;
        };
        if ipv6 != "::1" {
            return false;
        }
        return match rest {
            "" => true,
            r => r.strip_prefix(':').is_some_and(is_valid_port),
        };
    }

    let (name, port) = match host.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (host, None),
    };
    if let Some(p) = port
        && !is_valid_port(p)
    {
        return false;
    }
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn is_valid_port(raw: &str) -> bool {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    raw.parse::<u16>().is_ok_and(|p| p > 0)
}

async fn build_full_response(
    provider: Arc<dyn drivequilt_storage::StorageProvider>,
    rel_path: &drivequilt_core::ProviderPath,
    total_len: u64,
    is_head: bool,
    content_type: &str,
    etag: Option<&str>,
    supports_range: bool,
) -> Response {
    let body = if is_head || total_len == 0 {
        Body::empty()
    } else {
        match provider.read_stream(rel_path, None).await {
            Ok(byte_stream) => body_from_provider_stream(byte_stream),
            Err(err) => return map_drivequilt_error(&err),
        }
    };

    let mut resp = Response::builder().status(StatusCode::OK);
    resp = apply_common_headers(resp, content_type, etag, supports_range);
    resp = resp.header(CONTENT_LENGTH, total_len.to_string());
    resp.body(body).unwrap_or_else(|_| {
        error_response(StatusCode::INTERNAL_SERVER_ERROR, "response build error")
    })
}

async fn build_partial_response(
    provider: Arc<dyn drivequilt_storage::StorageProvider>,
    rel_path: &drivequilt_core::ProviderPath,
    range: std::ops::Range<u64>,
    total_len: u64,
    is_head: bool,
    content_type: &str,
    etag: Option<&str>,
) -> Response {
    let range_len = range.end.saturating_sub(range.start);
    let content_range = format_content_range(&range, total_len);

    let body = if is_head || range_len == 0 {
        Body::empty()
    } else {
        match provider.read_stream(rel_path, Some(range)).await {
            Ok(byte_stream) => body_from_provider_stream(byte_stream),
            Err(err) => return map_drivequilt_error(&err),
        }
    };

    let mut resp = Response::builder().status(StatusCode::PARTIAL_CONTENT);
    resp = apply_common_headers(resp, content_type, etag, true);
    resp = resp
        .header(CONTENT_RANGE, content_range)
        .header(CONTENT_LENGTH, range_len.to_string());
    resp.body(body).unwrap_or_else(|_| {
        error_response(StatusCode::INTERNAL_SERVER_ERROR, "response build error")
    })
}

async fn build_sequential_unknown_len_response(
    provider: Arc<dyn drivequilt_storage::StorageProvider>,
    rel_path: &drivequilt_core::ProviderPath,
    is_head: bool,
    content_type: &str,
    etag: Option<&str>,
    _range_cap: bool,
) -> Response {
    let body = if is_head {
        Body::empty()
    } else {
        match provider.read_stream(rel_path, None).await {
            Ok(byte_stream) => body_from_provider_stream(byte_stream),
            Err(err) => return map_drivequilt_error(&err),
        }
    };

    let mut resp = Response::builder().status(StatusCode::OK);
    // Without a known total length we cannot safely emit Content-Range.
    resp = apply_common_headers(resp, content_type, etag, false);
    resp.body(body).unwrap_or_else(|_| {
        error_response(StatusCode::INTERNAL_SERVER_ERROR, "response build error")
    })
}

fn apply_common_headers(
    mut builder: axum::http::response::Builder,
    content_type: &str,
    etag: Option<&str>,
    supports_range: bool,
) -> axum::http::response::Builder {
    builder = builder
        .header(CONTENT_TYPE, content_type)
        .header(CACHE_CONTROL, "no-store")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(REFERRER_POLICY, "no-referrer");

    if supports_range {
        builder = builder.header(ACCEPT_RANGES, "bytes");
    } else {
        builder = builder
            .header(ACCEPT_RANGES, "none")
            .header(SEEK_STATUS_HEADER, SEEK_UNAVAILABLE_VALUE);
    }

    if let Some(tag) = etag.filter(|t| !t.is_empty())
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        builder = builder.header(ETAG, val);
    }
    builder
}

fn range_not_satisfiable_response(total_len: u64) -> Response {
    let mut resp = Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(CONTENT_RANGE, format_unsatisfiable_content_range(total_len))
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, "no-store")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(REFERRER_POLICY, "no-referrer")
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::RANGE_NOT_SATISFIABLE.into_response());
    if resp.status() != StatusCode::RANGE_NOT_SATISFIABLE {
        *resp.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
    }
    resp
}

/// Converts a provider [`drivequilt_storage::BoxByteStream`] into an Axum [`Body`],
/// slicing oversized chunks zero-copy so outbound buffers remain bounded.
fn body_from_provider_stream(byte_stream: drivequilt_storage::BoxByteStream) -> Body {
    let chunked = byte_stream.flat_map(|item| {
        let out: Vec<Result<Bytes, std::io::Error>> = match item {
            Ok(bytes) => slice_bounded(bytes, MAX_STREAM_CHUNK_BYTES)
                .into_iter()
                .map(Ok)
                .collect(),
            Err(err) => {
                tracing::warn!(error = %err, "stream chunk read failed");
                vec![Err(std::io::Error::other("stream read failed"))]
            }
        };
        stream::iter(out)
    });
    Body::from_stream(chunked)
}

fn slice_bounded(chunk: Bytes, max_len: usize) -> Vec<Bytes> {
    if chunk.len() <= max_len {
        return vec![chunk];
    }
    let mut parts = Vec::with_capacity(chunk.len().div_ceil(max_len));
    let mut offset = 0;
    while offset < chunk.len() {
        let end = (offset + max_len).min(chunk.len());
        parts.push(chunk.slice(offset..end));
        offset = end;
    }
    parts
}

fn parse_virtual_path_from_uri(raw_suffix: &str) -> Result<VirtualPath, &'static str> {
    let decoded = percent_decode_strict(raw_suffix)?;
    if decoded.is_empty() {
        return Err("cannot stream namespace root '/'");
    }
    let candidate = format!("/{decoded}");
    VirtualPath::parse(&candidate).map_err(|_| "invalid or unsafe stream path")
}

fn percent_decode_strict(input: &str) -> Result<String, &'static str> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            if i + 2 >= bytes.len() {
                return Err("malformed percent-encoding in stream path");
            }
            let hi = hex_nibble(bytes[i + 1]).ok_or("malformed percent-encoding in stream path")?;
            let lo = hex_nibble(bytes[i + 2]).ok_or("malformed percent-encoding in stream path")?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return Err("NUL byte is not allowed in stream path");
            }
            out.push(decoded);
            i += 3;
        } else {
            if b == 0 {
                return Err("NUL byte is not allowed in stream path");
            }
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "stream path is not valid UTF-8")
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_virtual_path(path: &VirtualPath) -> String {
    let mut out = String::new();
    for seg in path.as_str().trim_start_matches('/').split('/') {
        if seg.is_empty() {
            continue;
        }
        out.push('/');
        for &b in seg.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(char::from(b));
            } else {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(char::from(HEX[usize::from(b >> 4)]));
                out.push(char::from(HEX[usize::from(b & 0x0f)]));
            }
        }
    }
    out
}

fn map_drivequilt_error(err: &DriveQuiltError) -> Response {
    let (status, msg) = match err {
        DriveQuiltError::InvalidVirtualPath { .. }
        | DriveQuiltError::InvalidProviderPath { .. }
        | DriveQuiltError::InvalidProviderId { .. }
        | DriveQuiltError::PathEscape { .. }
        | DriveQuiltError::IsADirectory { .. } => (StatusCode::BAD_REQUEST, "invalid stream path"),
        DriveQuiltError::UnknownProvider { .. } | DriveQuiltError::NotFound { .. } => {
            (StatusCode::NOT_FOUND, "file or provider not found")
        }
        DriveQuiltError::PermissionDenied { .. } => (StatusCode::FORBIDDEN, "access denied"),
        DriveQuiltError::UnsupportedOperation { .. } => (
            StatusCode::NOT_IMPLEMENTED,
            "streaming not supported by provider",
        ),
        DriveQuiltError::ProviderUnavailable { .. } => (
            StatusCode::SERVICE_UNAVAILABLE,
            "storage provider unavailable",
        ),
        DriveQuiltError::InvalidRange { .. } => {
            (StatusCode::RANGE_NOT_SATISFIABLE, "range not satisfiable")
        }
        _ => {
            tracing::warn!(error = %err, "streaming request failed");
            (StatusCode::INTERNAL_SERVER_ERROR, "streaming error")
        }
    };
    error_response(status, msg)
}

fn error_response(status: StatusCode, message: &'static str) -> Response {
    let mut resp = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(REFERRER_POLICY, "no-referrer")
        .body(Body::from(message))
        .unwrap_or_else(|_| status.into_response());
    if resp.status() != status {
        *resp.status_mut() = status;
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_validation_accepts_loopback_and_rejects_public() {
        use std::net::Ipv6Addr;

        let v4_loop = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let v4_loop_alt = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 42)), 8080);
        let v6_loop = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0);
        let v4_any = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080);
        let v6_any = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8080);
        let v4_lan = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)), 8080);

        assert!(validate_loopback(v4_loop).is_ok());
        assert!(validate_loopback(v4_loop_alt).is_ok());
        assert!(validate_loopback(v6_loop).is_ok());
        assert!(validate_loopback(v4_any).is_err());
        assert!(validate_loopback(v6_any).is_err());
        assert!(validate_loopback(v4_lan).is_err());
    }

    #[test]
    fn host_header_validation() {
        assert!(is_allowed_loopback_host("127.0.0.1"));
        assert!(is_allowed_loopback_host("127.0.0.1:12345"));
        assert!(is_allowed_loopback_host("localhost:8080"));
        assert!(is_allowed_loopback_host("LOCALHOST"));
        assert!(is_allowed_loopback_host("[::1]"));
        assert!(is_allowed_loopback_host("[::1]:9000"));

        assert!(!is_allowed_loopback_host("evil.com"));
        assert!(!is_allowed_loopback_host("evil.com:8080"));
        assert!(!is_allowed_loopback_host("127.0.0.1.evil.com"));
        assert!(!is_allowed_loopback_host("localhost.evil.com"));
        assert!(!is_allowed_loopback_host("0.0.0.0:8080"));
        assert!(!is_allowed_loopback_host("[::]:8080"));
        assert!(!is_allowed_loopback_host("127.0.0.1:0"));
        assert!(!is_allowed_loopback_host("127.0.0.1:abc"));
        assert!(!is_allowed_loopback_host("[::1]junk"));
    }

    #[test]
    fn strict_path_decoding_blocks_traversal_and_nul() {
        assert!(parse_virtual_path_from_uri("mem/video%20file.mp4").is_ok());
        assert!(parse_virtual_path_from_uri("mem/../secret").is_err());
        assert!(parse_virtual_path_from_uri("mem/%2e%2e/secret").is_err());
        assert!(parse_virtual_path_from_uri("mem/%2E%2E%2Fsecret").is_err());
        assert!(parse_virtual_path_from_uri("mem/a%5cb").is_err());
        assert!(parse_virtual_path_from_uri("mem/a%00b").is_err());
        assert!(parse_virtual_path_from_uri("mem/%ZZ").is_err());
        assert!(parse_virtual_path_from_uri("").is_err());
    }
}
