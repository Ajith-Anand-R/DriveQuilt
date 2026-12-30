//! Per-account token lifecycle manager with single-flight concurrent refresh protection.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use secrecy::SecretString;
use time::OffsetDateTime;
use tokio::sync::Mutex;
use tracing::debug;

use crate::pkce::{refresh_access_token, revoke_token};
use crate::types::{AuthError, AuthState, AuthTokenSet, CredentialId, OAuthClientConfig};
use crate::vault::CredentialStore;

/// Default buffer before expiry when tokens are proactively refreshed (5 minutes).
pub const DEFAULT_REFRESH_BUFFER_SECS: i64 = 300;

/// Thread-safe token manager isolating credentials and refresh locks per account.
#[derive(Clone)]
pub struct TokenManager {
    store: Arc<dyn CredentialStore>,
    http: reqwest::Client,
    refresh_locks: Arc<RwLock<HashMap<CredentialId, Arc<Mutex<()>>>>>,
    refresh_buffer_secs: i64,
}

impl TokenManager {
    /// Creates a new token manager backed by `store` and a shared HTTP client.
    #[must_use]
    pub fn new(store: Arc<dyn CredentialStore>, http: reqwest::Client) -> Self {
        Self {
            store,
            http,
            refresh_locks: Arc::new(RwLock::new(HashMap::new())),
            refresh_buffer_secs: DEFAULT_REFRESH_BUFFER_SECS,
        }
    }

    /// Overrides the proactive refresh lead window in seconds.
    #[must_use]
    pub const fn with_refresh_buffer_secs(mut self, secs: i64) -> Self {
        self.refresh_buffer_secs = secs;
        self
    }

    /// Saves an [`AuthTokenSet`] securely into the credential vault.
    pub fn save_tokens(&self, id: &CredentialId, tokens: &AuthTokenSet) -> Result<(), AuthError> {
        let json =
            serde_json::to_string(tokens).map_err(|e| AuthError::Serialization(e.to_string()))?;
        self.store.save(id, &SecretString::from(json))
    }

    /// Loads an [`AuthTokenSet`] from the credential vault.
    pub fn load_tokens(&self, id: &CredentialId) -> Result<AuthTokenSet, AuthError> {
        let raw = self.store.load(id)?;
        let json = secrecy::ExposeSecret::expose_secret(&raw);
        serde_json::from_str(json).map_err(|e| AuthError::Serialization(e.to_string()))
    }

    /// Saves a BYO [`OAuthClientConfig`] securely into the credential vault.
    pub fn save_client_config(
        &self,
        id: &CredentialId,
        cfg: &OAuthClientConfig,
    ) -> Result<(), AuthError> {
        cfg.validate()?;
        let json =
            serde_json::to_string(cfg).map_err(|e| AuthError::Serialization(e.to_string()))?;
        self.store.save(id, &SecretString::from(json))
    }

    /// Loads an [`OAuthClientConfig`] from the credential vault.
    pub fn load_client_config(&self, id: &CredentialId) -> Result<OAuthClientConfig, AuthError> {
        let raw = self.store.load(id)?;
        let json = secrecy::ExposeSecret::expose_secret(&raw);
        let cfg: OAuthClientConfig =
            serde_json::from_str(json).map_err(|e| AuthError::Serialization(e.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Returns the non-secret authentication state for `id`.
    #[must_use]
    pub fn auth_state(&self, id: &CredentialId) -> AuthState {
        match self.load_tokens(id) {
            Ok(tokens) => {
                if tokens.is_expiring_within(OffsetDateTime::now_utc(), 0) {
                    if tokens.refresh_token.is_some() {
                        AuthState::Authenticated {
                            expires_at: tokens.expires_at,
                        }
                    } else {
                        AuthState::Expired
                    }
                } else {
                    AuthState::Authenticated {
                        expires_at: tokens.expires_at,
                    }
                }
            }
            Err(AuthError::CredentialNotFound(_)) => AuthState::Unauthenticated,
            Err(err) => AuthState::NeedsReauth {
                reason: err.to_string(),
            },
        }
    }

    /// Returns a valid access token, coordinating concurrent refreshes with a single-flight lock.
    pub async fn get_valid_access_token(
        &self,
        credential_id: &CredentialId,
        client_config: &OAuthClientConfig,
    ) -> Result<SecretString, AuthError> {
        let now = OffsetDateTime::now_utc();
        let current = self.load_tokens(credential_id)?;
        if !current.is_expiring_within(now, self.refresh_buffer_secs) {
            return Ok(current.access_token);
        }

        // Single-flight refresh lock per account credential id.
        let lock = self.account_lock(credential_id)?;
        let _guard = lock.lock().await;

        // Re-check vault after acquiring lock — another task may have already refreshed.
        let latest = self.load_tokens(credential_id)?;
        if !latest.is_expiring_within(OffsetDateTime::now_utc(), self.refresh_buffer_secs) {
            return Ok(latest.access_token);
        }

        let Some(refresh_tok) = latest.expose_refresh_token() else {
            return Err(AuthError::NeedsReauth(
                "access token expired and no refresh token is stored".to_owned(),
            ));
        };

        debug!(credential = %credential_id, "refreshing oauth access token");
        let refreshed = refresh_access_token(&self.http, client_config, refresh_tok).await?;
        self.save_tokens(credential_id, &refreshed)?;
        Ok(refreshed.access_token)
    }

    /// Forces a single-flight token refresh (e.g., immediately after an unexpected `401`).
    pub async fn force_refresh(
        &self,
        credential_id: &CredentialId,
        client_config: &OAuthClientConfig,
    ) -> Result<SecretString, AuthError> {
        let lock = self.account_lock(credential_id)?;
        let _guard = lock.lock().await;

        let latest = self.load_tokens(credential_id)?;
        let Some(refresh_tok) = latest.expose_refresh_token() else {
            return Err(AuthError::NeedsReauth(
                "no refresh token available; re-authentication required".to_owned(),
            ));
        };
        let refreshed = refresh_access_token(&self.http, client_config, refresh_tok).await?;
        self.save_tokens(credential_id, &refreshed)?;
        Ok(refreshed.access_token)
    }

    /// Revokes credentials remotely (best-effort) and deletes them from the local vault.
    pub async fn logout(
        &self,
        credential_id: &CredentialId,
        revoke_url: Option<&str>,
    ) -> Result<(), AuthError> {
        if let (Some(url), Ok(tokens)) = (revoke_url, self.load_tokens(credential_id)) {
            let token_to_revoke = tokens
                .expose_refresh_token()
                .unwrap_or_else(|| tokens.expose_access_token());
            let _ = revoke_token(&self.http, url, token_to_revoke).await;
        }
        self.store.delete(credential_id)
    }

    fn account_lock(&self, id: &CredentialId) -> Result<Arc<Mutex<()>>, AuthError> {
        let mut locks = self
            .refresh_locks
            .write()
            .map_err(|_| AuthError::VaultError("refresh lock map poisoned".to_owned()))?;
        Ok(locks
            .entry(id.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone())
    }
}
