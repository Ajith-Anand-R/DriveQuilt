# Authentication Design (Phase 2)

## OAuth2 Flow for Desktop Clients
Alpha Nexus uses **OAuth 2.0 Authorization Code Grant with PKCE (`S256`)** via `oauth2` (`5.1.0`):

1. Generate cryptographically random `state` (CSRF protection) and PKCE `code_verifier` / `code_challenge`.
2. Start a temporary loopback listener on `127.0.0.1:0` (ephemeral port, auto-closed after 120 s timeout or single callback).
3. Open the user's **system default browser** (never an embedded WebView that could snoop passwords!).
4. Validate returned `state` using constant-time comparison; reject mismatched or missing `state`.
5. Exchange authorization `code` + `code_verifier` over HTTPS (`rustls`) for tokens.
6. Store refresh/access tokens immediately inside the OS credential vault keyed by `(service, account_id)`.
7. Return a clean local HTML confirmation page closing the loop with no secrets embedded in the page or URL fragment.

## Multi-Account Isolation
- Every connected account gets a unique immutable `AccountId` (UUIDv7).
- Concurrent token refreshes serialize behind a per-account async mutex so rotating refresh tokens (e.g., Dropbox/OneDrive) never invalidate each other.

## Non-OAuth Providers
- **S3 / R2 / B2:** Access key + secret key stored in OS vault; never written to config TOML.
- **WebDAV / SMB / FTP:** Credentials stored in OS vault; enforce HTTPS/SMB3 encryption warnings.
- **SFTP:** Prefer SSH key authentication with strict `known_hosts` host-key verification (never auto-accept changed host keys!).
