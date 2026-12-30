//! RFC 7636 PKCE (`S256`), CSPRNG `state`, constant-time validation, and `OAuth2` HTTP exchanges.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngExt;
use secrecy::ExposeSecret;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use url::Url;
use zeroize::Zeroizing;

use crate::types::{AuthError, AuthTokenSet, OAuthClientConfig};

/// Generated PKCE verifier + challenge + CSRF `state` for a single login attempt.
#[derive(Clone)]
pub struct PkceSession {
    /// Secret verifier kept strictly in memory (zeroized on drop).
    pub verifier: Zeroizing<String>,
    /// Public `S256` code challenge sent in the authorization URL.
    pub challenge: String,
    /// Random CSRF `state` token validated on loopback callback.
    pub state: Zeroizing<String>,
}

impl PkceSession {
    /// Generates a fresh cryptographically random PKCE (`S256`) session.
    #[must_use]
    pub fn generate() -> Self {
        let mut verifier_bytes = [0u8; 32];
        let mut state_bytes = [0u8; 24];
        rand::rng().fill(&mut verifier_bytes);
        rand::rng().fill(&mut state_bytes);

        let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
        let challenge_digest = Sha256::digest(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(challenge_digest);
        let state = URL_SAFE_NO_PAD.encode(state_bytes);

        Self {
            verifier: Zeroizing::new(verifier),
            challenge,
            state: Zeroizing::new(state),
        }
    }

    /// Constant-time validation of the returned `state` query parameter.
    pub fn verify_state(&self, returned: &str) -> Result<(), AuthError> {
        let expected = self.state.as_bytes();
        let actual = returned.as_bytes();
        if expected.len() == actual.len() && bool::from(expected.ct_eq(actual)) {
            Ok(())
        } else {
            Err(AuthError::StateMismatch)
        }
    }
}

/// Builds the official provider authorization URL for a desktop PKCE flow.
pub fn build_authorization_url(
    client: &OAuthClientConfig,
    redirect_uri: &str,
    scopes: &[&str],
    pkce: &PkceSession,
) -> Result<Url, AuthError> {
    client.validate()?;
    let mut url = Url::parse(&client.auth_url)
        .map_err(|e| AuthError::InvalidConfig(format!("invalid auth_url: {e}")))?;

    let scope_joined = scopes.join(" ");
    url.query_pairs_mut()
        .append_pair("client_id", &client.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &scope_joined)
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", pkce.state.as_str())
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");

    Ok(url)
}

#[derive(Deserialize)]
struct RawTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
}

#[derive(Deserialize)]
struct RawOAuthError {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

/// Exchanges an authorization code + PKCE verifier for an [`AuthTokenSet`].
pub async fn exchange_authorization_code(
    http: &reqwest::Client,
    client: &OAuthClientConfig,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<AuthTokenSet, AuthError> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", client.client_id.as_str()),
        ("redirect_uri", redirect_uri),
        ("code_verifier", code_verifier),
    ];
    let secret_str = client
        .client_secret
        .as_ref()
        .map(ExposeSecret::expose_secret);
    if let Some(s) = secret_str {
        form.push(("client_secret", s));
    }

    post_token_form(http, &client.token_url, &form, None).await
}

/// Refreshes an expired access token using the stored refresh token.
pub async fn refresh_access_token(
    http: &reqwest::Client,
    client: &OAuthClientConfig,
    refresh_token: &str,
) -> Result<AuthTokenSet, AuthError> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", client.client_id.as_str()),
    ];
    let secret_str = client
        .client_secret
        .as_ref()
        .map(ExposeSecret::expose_secret);
    if let Some(s) = secret_str {
        form.push(("client_secret", s));
    }

    post_token_form(http, &client.token_url, &form, Some(refresh_token)).await
}

/// Best-effort revocation of an access or refresh token with the authorization server.
pub async fn revoke_token(
    http: &reqwest::Client,
    revoke_url: &str,
    token: &str,
) -> Result<(), AuthError> {
    let resp = http
        .post(revoke_url)
        .form(&[("token", token)])
        .send()
        .await
        .map_err(|e| AuthError::TransientNetwork(e.to_string()))?;

    if resp.status().is_success() || resp.status() == reqwest::StatusCode::BAD_REQUEST {
        // 400 on revoke indicates the token was already invalid/revoked.
        Ok(())
    } else if resp.status().is_server_error()
        || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        Err(AuthError::TransientNetwork(format!(
            "revoke endpoint returned {}",
            resp.status()
        )))
    } else {
        Err(AuthError::TokenExchangeFailed(format!(
            "revoke endpoint returned {}",
            resp.status()
        )))
    }
}

async fn post_token_form(
    http: &reqwest::Client,
    token_url: &str,
    form: &[(&str, &str)],
    fallback_refresh_token: Option<&str>,
) -> Result<AuthTokenSet, AuthError> {
    let resp = http
        .post(token_url)
        .form(form)
        .send()
        .await
        .map_err(|e| AuthError::TransientNetwork(e.to_string()))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| AuthError::TransientNetwork(e.to_string()))?;

    if !status.is_success() {
        return Err(classify_token_error(status, &body));
    }

    let raw: RawTokenResponse = serde_json::from_str(&body)
        .map_err(|e| AuthError::TokenExchangeFailed(format!("invalid token response JSON: {e}")))?;
    let expires_at = raw
        .expires_in
        .map(|secs| OffsetDateTime::now_utc() + Duration::seconds(secs));
    let refresh_token = raw
        .refresh_token
        .or_else(|| fallback_refresh_token.map(ToOwned::to_owned))
        .map(secrecy::SecretString::from);

    Ok(AuthTokenSet {
        access_token: secrecy::SecretString::from(raw.access_token),
        refresh_token,
        expires_at,
        scope: raw.scope,
        token_type: raw.token_type,
    })
}

fn classify_token_error(status: reqwest::StatusCode, body: &str) -> AuthError {
    if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return AuthError::TransientNetwork(format!("token endpoint HTTP {status}"));
    }
    if let Ok(err) = serde_json::from_str::<RawOAuthError>(body) {
        let code = err.error.as_str();
        let detail = if err.error_description.is_empty() {
            code.to_owned()
        } else {
            format!("{code}: {}", err.error_description)
        };
        return match code {
            "invalid_grant" | "unauthorized_client" | "invalid_token" => {
                AuthError::NeedsReauth(detail)
            }
            "access_denied" => AuthError::ConsentDenied(detail),
            _ => AuthError::TokenExchangeFailed(detail),
        };
    }
    AuthError::TokenExchangeFailed(format!("token endpoint HTTP {status}"))
}
