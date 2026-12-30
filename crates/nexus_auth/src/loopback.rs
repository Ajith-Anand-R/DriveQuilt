//! Ephemeral loopback-only (`127.0.0.1:0`) `OAuth2` authorization callback listener.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Url;
use zeroize::Zeroizing;

use crate::pkce::PkceSession;
use crate::types::AuthError;

/// Default authorization callback timeout (3 minutes).
pub const DEFAULT_CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);

/// Bound single-use loopback listener ready to receive an `OAuth2` redirect.
pub struct LoopbackListener {
    listener: TcpListener,
    redirect_uri: String,
}

impl LoopbackListener {
    /// Binds strictly to `127.0.0.1:0` (ephemeral OS-assigned loopback port).
    pub async fn bind() -> Result<Self, AuthError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| AuthError::TransientNetwork(format!("bind loopback listener: {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| AuthError::TransientNetwork(format!("read loopback address: {e}")))?;
        let redirect_uri = format!("http://127.0.0.1:{}/callback", addr.port());
        Ok(Self {
            listener,
            redirect_uri,
        })
    }

    /// Returns the exact loopback redirect URI to register in the authorization request.
    #[must_use]
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Waits for a single valid callback request, validates `state`, writes a safe HTML
    /// confirmation page (zero tokens/codes echoed), and immediately drops the listener.
    pub async fn wait_for_code(
        self,
        pkce: &PkceSession,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<Zeroizing<String>, AuthError> {
        let accept_fut = async {
            loop {
                let (mut socket, _peer) =
                    self.listener.accept().await.map_err(|e| {
                        AuthError::TransientNetwork(format!("accept callback: {e}"))
                    })?;

                let mut buf = vec![0u8; 8192];
                let n = socket
                    .read(&mut buf)
                    .await
                    .map_err(|e| AuthError::TransientNetwork(format!("read callback: {e}")))?;
                if n == 0 {
                    continue;
                }
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let Some(first_line) = req_str.lines().next() else {
                    continue;
                };
                let mut parts = first_line.split_whitespace();
                let _method = parts.next();
                let Some(target) = parts.next() else {
                    continue;
                };

                // Ignore browser favicon/preflight requests so the real callback still succeeds.
                if !target.starts_with("/callback") {
                    let _ = send_html(
                        &mut socket,
                        "404 Not Found",
                        "<h1>Not Found</h1><p>Waiting for Alpha Nexus sign-in callback.</p>",
                    )
                    .await;
                    continue;
                }

                let parsed = Url::parse(&format!("http://127.0.0.1{target}")).map_err(|_| {
                    AuthError::TokenExchangeFailed("malformed callback URL".to_owned())
                })?;

                let mut code: Option<String> = None;
                let mut state: Option<String> = None;
                let mut error: Option<String> = None;
                let mut error_desc: Option<String> = None;

                for (k, v) in parsed.query_pairs() {
                    match k.as_ref() {
                        "code" => code = Some(v.into_owned()),
                        "state" => state = Some(v.into_owned()),
                        "error" => error = Some(v.into_owned()),
                        "error_description" => error_desc = Some(v.into_owned()),
                        _ => {}
                    }
                }

                if let Some(err_code) = error {
                    let _ = send_html(
                        &mut socket,
                        "400 Bad Request",
                        "<h1>Authorization Cancelled</h1><p>You may close this tab and return to Alpha Nexus.</p>",
                    )
                    .await;
                    let msg = error_desc.unwrap_or_else(|| err_code.clone());
                    return if err_code == "access_denied" {
                        Err(AuthError::ConsentDenied(msg))
                    } else {
                        Err(AuthError::TokenExchangeFailed(format!("{err_code}: {msg}")))
                    };
                }

                let Some(returned_state) = state else {
                    let _ = send_html(
                        &mut socket,
                        "400 Bad Request",
                        "<h1>Invalid Callback</h1><p>Missing state parameter.</p>",
                    )
                    .await;
                    return Err(AuthError::StateMismatch);
                };

                if let Err(err) = pkce.verify_state(&returned_state) {
                    let _ = send_html(
                        &mut socket,
                        "400 Bad Request",
                        "<h1>Invalid Callback</h1><p>Security state verification failed.</p>",
                    )
                    .await;
                    return Err(err);
                }

                let Some(auth_code) = code.filter(|c| !c.is_empty()) else {
                    let _ = send_html(
                        &mut socket,
                        "400 Bad Request",
                        "<h1>Invalid Callback</h1><p>Missing authorization code.</p>",
                    )
                    .await;
                    return Err(AuthError::TokenExchangeFailed(
                        "missing authorization code in callback".to_owned(),
                    ));
                };

                let _ = send_html(
                    &mut socket,
                    "200 OK",
                    "<h1>Sign-In Complete</h1><p>Alpha Nexus received authorization. You may safely close this browser tab.</p>",
                )
                .await;
                return Ok(Zeroizing::new(auth_code));
            }
        };

        tokio::select! {
            () = cancel.cancelled() => Err(AuthError::Cancelled),
            res = tokio::time::timeout(timeout, accept_fut) => {
                match res {
                    Ok(inner) => inner,
                    Err(_) => Err(AuthError::Timeout(timeout.as_secs())),
                }
            }
        }
    }
}

/// Opens the authorization URL using the operating system's default browser.
pub fn open_system_browser(url: &Url) -> Result<(), AuthError> {
    open::that_detached(url.as_str()).map_err(|e| AuthError::BrowserLaunchFailed(e.to_string()))
}

async fn send_html(
    socket: &mut tokio::net::TcpStream,
    status: &str,
    body_html: &str,
) -> std::io::Result<()> {
    let page = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Alpha Nexus</title></head><body>{body_html}</body></html>"
    );
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    socket.write_all(resp.as_bytes()).await?;
    socket.flush().await
}
