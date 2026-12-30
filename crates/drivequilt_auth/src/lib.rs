//! Authentication, `OAuth2` PKCE loopback flow, single-flight token refresh,
//! and native OS credential vault storage for `DriveQuilt`.

pub mod loopback;
pub mod manager;
pub mod pkce;
pub mod secret_prompt;
pub mod types;
pub mod vault;

pub use loopback::{DEFAULT_CALLBACK_TIMEOUT, LoopbackListener, open_system_browser};
pub use manager::{DEFAULT_REFRESH_BUFFER_SECS, TokenManager};
pub use pkce::{
    PkceSession, build_authorization_url, exchange_authorization_code, refresh_access_token,
    revoke_token,
};
pub use secret_prompt::{prompt_optional_secret, prompt_secret};
pub use types::{
    AuthError, AuthState, AuthTokenSet, CredentialId, GOOGLE_AUTH_ENDPOINT, GOOGLE_REVOKE_ENDPOINT,
    GOOGLE_TOKEN_ENDPOINT, GoogleDriveScope, KEYRING_SERVICE_NAME, OAuthClientConfig,
};
pub use vault::{CredentialStore, InMemoryCredentialStore, OsKeyringStore};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use secrecy::SecretString;
    use time::OffsetDateTime;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio_util::sync::CancellationToken;

    use super::*;

    #[test]
    fn pkce_session_validates_state_and_redacts_tokens() {
        let pkce = PkceSession::generate();
        assert!(pkce.verify_state(&pkce.state).is_ok());
        assert!(matches!(
            pkce.verify_state("wrong-state"),
            Err(AuthError::StateMismatch)
        ));

        let tokens = AuthTokenSet {
            access_token: SecretString::from("super-secret-access-token"),
            refresh_token: Some(SecretString::from("super-secret-refresh-token")),
            expires_at: Some(OffsetDateTime::now_utc() + time::Duration::hours(1)),
            scope: Some(GoogleDriveScope::DriveFile.as_uri().to_owned()),
            token_type: Some("Bearer".to_owned()),
        };
        let dbg = format!("{tokens:?}");
        assert!(!dbg.contains("super-secret-access-token"));
        assert!(!dbg.contains("super-secret-refresh-token"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn google_drive_scope_defaults_to_restricted_drive_file() {
        let default_scope = GoogleDriveScope::default();
        assert_eq!(default_scope, GoogleDriveScope::DriveFile);
        assert_eq!(
            default_scope.as_uri(),
            "https://www.googleapis.com/auth/drive.file"
        );
        assert!(!default_scope.is_restricted());
        assert!(GoogleDriveScope::DriveFull.is_restricted());
    }

    #[test]
    fn in_memory_vault_isolates_accounts_and_simulates_unavailable() {
        let store = InMemoryCredentialStore::new();
        let a = CredentialId::for_provider_account("personal", "acc-1");
        let b = CredentialId::for_provider_account("college", "acc-2");

        store
            .save(&a, &SecretString::from("tok-a"))
            .expect("save a");
        store
            .save(&b, &SecretString::from("tok-b"))
            .expect("save b");

        assert_eq!(
            secrecy::ExposeSecret::expose_secret(&store.load(&a).expect("load a")),
            "tok-a"
        );
        assert_eq!(
            secrecy::ExposeSecret::expose_secret(&store.load(&b).expect("load b")),
            "tok-b"
        );

        store.delete(&a).expect("delete a");
        assert!(matches!(
            store.load(&a),
            Err(AuthError::CredentialNotFound(_))
        ));
        assert!(store.load(&b).is_ok());

        store.set_unavailable(true);
        assert!(matches!(
            store.is_available(),
            Err(AuthError::VaultUnavailable(_))
        ));
        assert!(matches!(
            store.save(&a, &SecretString::from("x")),
            Err(AuthError::VaultUnavailable(_))
        ));
    }

    #[tokio::test]
    async fn loopback_callback_accepts_valid_code_and_rejects_bad_state_and_denied() {
        // 1. Valid callback
        let listener = LoopbackListener::bind().await.expect("bind");
        let redirect = listener.redirect_uri().to_owned();
        let pkce = PkceSession::generate();
        let state = pkce.state.to_string();
        let cancel = CancellationToken::new();

        let wait_task = tokio::spawn(async move {
            listener
                .wait_for_code(&pkce, Duration::from_secs(5), &cancel)
                .await
        });

        let port = url::Url::parse(&redirect)
            .expect("url")
            .port()
            .expect("port");
        let mut client = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        let req = format!(
            "GET /callback?code=auth-code-123&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        client.write_all(req.as_bytes()).await.expect("write");
        let mut buf = vec![0u8; 1024];
        let _ = client.read(&mut buf).await.expect("read");

        let code = wait_task.await.expect("join").expect("valid code");
        assert_eq!(code.as_str(), "auth-code-123");

        // 2. Denied consent
        let listener = LoopbackListener::bind().await.expect("bind");
        let port = url::Url::parse(listener.redirect_uri())
            .expect("url")
            .port()
            .expect("port");
        let pkce = PkceSession::generate();
        let cancel = CancellationToken::new();
        let wait_task = tokio::spawn(async move {
            listener
                .wait_for_code(&pkce, Duration::from_secs(5), &cancel)
                .await
        });
        let mut client = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        client
            .write_all(b"GET /callback?error=access_denied HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .expect("write");
        assert!(matches!(
            wait_task.await.expect("join"),
            Err(AuthError::ConsentDenied(_))
        ));

        // 3. State mismatch
        let listener = LoopbackListener::bind().await.expect("bind");
        let port = url::Url::parse(listener.redirect_uri())
            .expect("url")
            .port()
            .expect("port");
        let pkce = PkceSession::generate();
        let cancel = CancellationToken::new();
        let wait_task = tokio::spawn(async move {
            listener
                .wait_for_code(&pkce, Duration::from_secs(5), &cancel)
                .await
        });
        let mut client = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        client
            .write_all(b"GET /callback?code=abc&state=tampered HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .expect("write");
        assert!(matches!(
            wait_task.await.expect("join"),
            Err(AuthError::StateMismatch)
        ));
    }

    #[tokio::test]
    async fn loopback_callback_handles_timeout_and_cancellation() {
        let listener = LoopbackListener::bind().await.expect("bind");
        let pkce = PkceSession::generate();
        let cancel = CancellationToken::new();
        assert!(matches!(
            listener
                .wait_for_code(&pkce, Duration::from_millis(80), &cancel)
                .await,
            Err(AuthError::Timeout(_))
        ));

        let listener = LoopbackListener::bind().await.expect("bind");
        let pkce = PkceSession::generate();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            listener
                .wait_for_code(&pkce, Duration::from_secs(5), &cancel)
                .await,
            Err(AuthError::Cancelled)
        ));
    }

    #[test]
    fn authorization_url_uses_s256_and_never_requests_gmail() {
        let cfg = OAuthClientConfig::google_desktop("demo-client-id".to_owned(), None);
        let pkce = PkceSession::generate();
        let url = build_authorization_url(
            &cfg,
            "http://127.0.0.1:43210/callback",
            &[GoogleDriveScope::DriveFile.as_uri()],
            &pkce,
        )
        .expect("url");
        let s = url.as_str();
        assert!(s.contains("code_challenge_method=S256"));
        assert!(s.contains("drive.file"));
        assert!(!s.to_lowercase().contains("gmail"));
        assert!(!s.to_lowercase().contains("mail.google.com"));

        // Ensure store Arc works with TokenManager
        let _mgr = TokenManager::new(
            Arc::new(InMemoryCredentialStore::new()),
            reqwest::Client::new(),
        );
    }
}
