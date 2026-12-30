//! Core authentication types, errors, scopes, and redacted token representations.

use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use time::OffsetDateTime;

/// Default Google `OAuth2` authorization endpoint.
pub const GOOGLE_AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Default Google `OAuth2` token exchange/refresh endpoint.
pub const GOOGLE_TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
/// Default Google `OAuth2` revocation endpoint.
pub const GOOGLE_REVOKE_ENDPOINT: &str = "https://oauth2.googleapis.com/revoke";

/// Keyring service namespace used for all Alpha Nexus credentials.
pub const KEYRING_SERVICE_NAME: &str = "alpha-nexus";

/// Stable reference identifying a secret entry inside a [`crate::CredentialStore`].
///
/// Only this identifier is stored in TOML configuration files — never secret material.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CredentialId(String);

impl CredentialId {
    /// Creates a credential identifier from a non-empty key string.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, AuthError> {
        let s = raw.as_ref().trim();
        if s.is_empty() || s.len() > 200 || s.contains('\0') {
            return Err(AuthError::InvalidConfig(
                "credential id must be 1..=200 chars with no NUL bytes".to_owned(),
            ));
        }
        Ok(Self(s.to_owned()))
    }

    /// Standard isolated credential key for a provider account OAuth token bundle.
    #[must_use]
    pub fn for_provider_account(provider_id: &str, account_id: &str) -> Self {
        Self(format!(
            "provider:{provider_id}:account:{account_id}:tokens"
        ))
    }

    /// Standard credential key for a `WebDAV` account password.
    #[must_use]
    pub fn for_webdav_password(provider_id: &str, account_id: &str) -> Self {
        Self(format!(
            "provider:{provider_id}:account:{account_id}:webdav"
        ))
    }

    /// Standard credential key for a Bring-Your-Own OAuth client configuration.
    #[must_use]
    pub fn for_oauth_client(client_name: &str) -> Self {
        Self(format!("oauth_client:{client_name}"))
    }

    /// Returns the string key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CredentialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Supported Google Drive permission modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GoogleDriveScope {
    /// Default restricted mode: `https://www.googleapis.com/auth/drive.file`.
    ///
    /// Grants access only to files/folders created or explicitly selected with Alpha Nexus.
    /// Does NOT grant access to every pre-existing file in the user's Google Drive.
    #[default]
    DriveFile,
    /// Explicit full access mode: `https://www.googleapis.com/auth/drive`.
    ///
    /// Grants full read/write access across Google Drive. Requires explicit opt-in and
    /// full Google restricted-scope verification for public production distribution.
    DriveFull,
}

impl GoogleDriveScope {
    /// Returns the exact Google `OAuth2` scope URI.
    #[must_use]
    pub const fn as_uri(&self) -> &'static str {
        match self {
            Self::DriveFile => "https://www.googleapis.com/auth/drive.file",
            Self::DriveFull => "https://www.googleapis.com/auth/drive",
        }
    }

    /// Returns `true` when this scope is classified by Google as a restricted scope.
    #[must_use]
    pub const fn is_restricted(&self) -> bool {
        matches!(self, Self::DriveFull)
    }

    /// Returns a human-readable summary of permissions granted.
    #[must_use]
    pub const fn summary(&self) -> &'static str {
        match self {
            Self::DriveFile => "Restricted (drive.file): files created/opened by Alpha Nexus only",
            Self::DriveFull => "Full Access (drive): full read/write access to all Drive files",
        }
    }
}

impl fmt::Display for GoogleDriveScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_uri())
    }
}

/// Stored `OAuth2` desktop client credentials (BYO Client ID mode or verified app identity).
#[derive(Clone, Serialize, Deserialize)]
pub struct OAuthClientConfig {
    /// OAuth client ID issued by the provider (e.g., Google Cloud Console Desktop app).
    pub client_id: String,
    /// Optional client secret (Google Desktop clients sometimes issue one alongside PKCE).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_secret_serde"
    )]
    pub client_secret: Option<SecretString>,
    /// Authorization endpoint URI.
    pub auth_url: String,
    /// Token exchange & refresh endpoint URI.
    pub token_url: String,
    /// Optional revocation endpoint URI.
    #[serde(default)]
    pub revoke_url: Option<String>,
}

impl OAuthClientConfig {
    /// Builds a standard Google Desktop `OAuth2` configuration.
    #[must_use]
    pub fn google_desktop(client_id: String, client_secret: Option<SecretString>) -> Self {
        Self {
            client_id,
            client_secret,
            auth_url: GOOGLE_AUTH_ENDPOINT.to_owned(),
            token_url: GOOGLE_TOKEN_ENDPOINT.to_owned(),
            revoke_url: Some(GOOGLE_REVOKE_ENDPOINT.to_owned()),
        }
    }

    /// Validates client configuration URLs and non-empty client ID.
    pub fn validate(&self) -> Result<(), AuthError> {
        if self.client_id.trim().is_empty() {
            return Err(AuthError::InvalidConfig(
                "oauth client_id cannot be empty".to_owned(),
            ));
        }
        let _ = url::Url::parse(&self.auth_url)
            .map_err(|e| AuthError::InvalidConfig(format!("invalid auth_url: {e}")))?;
        let _ = url::Url::parse(&self.token_url)
            .map_err(|e| AuthError::InvalidConfig(format!("invalid token_url: {e}")))?;
        Ok(())
    }
}

impl fmt::Debug for OAuthClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthClientConfig")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("auth_url", &self.auth_url)
            .field("token_url", &self.token_url)
            .field("revoke_url", &self.revoke_url)
            .finish()
    }
}

/// Redacted `OAuth2` token bundle persisted strictly inside a native [`crate::CredentialStore`].
#[derive(Clone, Serialize, Deserialize)]
pub struct AuthTokenSet {
    /// Short-lived bearer access token.
    #[serde(with = "secret_serde")]
    pub access_token: SecretString,
    /// Optional long-lived refresh token.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_secret_serde"
    )]
    pub refresh_token: Option<SecretString>,
    /// UTC expiration timestamp of `access_token` when known.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// Space-delimited scopes granted by the authorization server.
    #[serde(default)]
    pub scope: Option<String>,
    /// Optional token type (typically `Bearer`).
    #[serde(default)]
    pub token_type: Option<String>,
}

impl AuthTokenSet {
    /// Returns `true` if `access_token` is expired or will expire within `buffer_secs`.
    #[must_use]
    pub fn is_expiring_within(&self, now: OffsetDateTime, buffer_secs: i64) -> bool {
        let Some(exp) = self.expires_at else {
            return false;
        };
        exp <= now + time::Duration::seconds(buffer_secs)
    }

    /// Exposes the access token solely for constructing an outbound Authorization header.
    #[must_use]
    pub fn expose_access_token(&self) -> &str {
        self.access_token.expose_secret()
    }

    /// Exposes the refresh token solely for token exchange/revocation requests.
    #[must_use]
    pub fn expose_refresh_token(&self) -> Option<&str> {
        self.refresh_token.as_ref().map(ExposeSecret::expose_secret)
    }
}

impl fmt::Debug for AuthTokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthTokenSet")
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .field("token_type", &self.token_type)
            .finish()
    }
}

/// Live authentication lifecycle state for a connected account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AuthState {
    /// Valid credentials exist and are ready to authorize requests.
    Authenticated {
        /// Token expiry if known.
        #[serde(default, with = "time::serde::rfc3339::option")]
        expires_at: Option<OffsetDateTime>,
    },
    /// No credentials are stored for this account.
    Unauthenticated,
    /// Access token expired and no refresh token is available.
    Expired,
    /// Refresh token was revoked or invalidated; user must re-authenticate.
    NeedsReauth {
        /// Sanitized explanation.
        reason: String,
    },
    /// User denied consent during authorization.
    Denied,
}

/// Structured, secret-safe authentication errors.
#[derive(Debug, Error)]
pub enum AuthError {
    /// Invalid client config or credential identifier.
    #[error("invalid authentication configuration: {0}")]
    InvalidConfig(String),

    /// Native OS credential vault is unavailable on this environment.
    #[error("credential vault unavailable: {0}")]
    VaultUnavailable(String),

    /// Credential entry was not found in the vault.
    #[error("credential not found for '{0}'")]
    CredentialNotFound(String),

    /// Vault read/write/delete failed.
    #[error("credential vault error: {0}")]
    VaultError(String),

    /// User denied authorization consent in the browser.
    #[error("authorization denied by user: {0}")]
    ConsentDenied(String),

    /// Authorization state parameter did not match (possible CSRF).
    #[error("authorization state mismatch; callback rejected")]
    StateMismatch,

    /// Authorization callback timed out before browser completed sign-in.
    #[error("authorization callback timed out after {0} seconds")]
    Timeout(u64),

    /// Authorization or refresh was cancelled by the caller.
    #[error("authentication cancelled")]
    Cancelled,

    /// Permanent auth failure requiring interactive re-authentication (e.g., `invalid_grant`).
    #[error("re-authentication required: {0}")]
    NeedsReauth(String),

    /// Temporary network or provider outage during token exchange/refresh.
    #[error("temporary authentication network failure: {0}")]
    TransientNetwork(String),

    /// Failed to exchange authorization code or refresh token.
    #[error("token exchange failed: {0}")]
    TokenExchangeFailed(String),

    /// Failed to launch system browser.
    #[error("failed to open system browser: {0}")]
    BrowserLaunchFailed(String),

    /// Serialization error for vault payloads.
    #[error("credential serialization error: {0}")]
    Serialization(String),
}

impl AuthError {
    /// Returns `true` if retrying automatically may succeed.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::TransientNetwork(_))
    }
}

mod secret_serde {
    use secrecy::{ExposeSecret, SecretString};
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(val: &SecretString, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(val.expose_secret())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SecretString, D::Error> {
        let raw = String::deserialize(d)?;
        Ok(SecretString::from(raw))
    }
}

mod opt_secret_serde {
    use secrecy::{ExposeSecret, SecretString};
    use serde::{Deserialize, Deserializer, Serializer};

    // Required signature for serde's `with = "..."` field attribute.
    #[allow(clippy::ref_option)]
    pub(crate) fn serialize<S: Serializer>(
        val: &Option<SecretString>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match val {
            Some(secret) => s.serialize_some(secret.expose_secret()),
            None => s.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<SecretString>, D::Error> {
        let opt = Option::<String>::deserialize(d)?;
        Ok(opt.map(SecretString::from))
    }
}
