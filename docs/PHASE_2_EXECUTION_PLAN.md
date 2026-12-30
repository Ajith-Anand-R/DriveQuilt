# Phase 2 Execution Plan — Google Drive & Alpha Cloud Integration

> **Status:** Planned — **DO NOT START until project owner approves Phase 1 completion and confirms pre-Phase-2 inputs.**

## Objective
Add `drivequilt_auth` (OAuth 2.0 + PKCE loopback auth and OS credential vault storage via `keyring`), `drivequilt_config` expansion for secret-free account metadata, multi-account **Google Drive** support, and optional **Alpha Cloud** integration behind the existing `StorageProvider` and `StorageRegistry` abstractions.

## Decisions Required Before Starting Phase 2
1. **Google Drive OAuth Scope Strategy:** `drive.file` (sensitive, simpler verification) vs `drive` (restricted, full explorer) vs optional user-supplied BYO Google OAuth Client ID.
2. **Alpha Cloud Wire Protocol:** Confirm whether Alpha Cloud exposes WebDAV, S3-compatible API, or a custom REST API + auth flow.
3. **OAuth2 Dependency Cleanliness:** Disable `oauth2 5.1.0` default `reqwest` feature (or write a thin `reqwest 0.13.x` HTTP client adapter) to avoid pulling in duplicate `reqwest 0.12.28`.

## Ordered Implementation Steps
1. **Create `crates/drivequilt_auth`:**
   - `TokenStore` trait + `OsKeyringTokenStore` (`keyring 4.2.0` + `secrecy` + `zeroize`).
   - RFC 7636 PKCE (`S256`) loopback listener (`127.0.0.1:0`, strict `state` validation, timeout).
   - Single-flight per-account async token refresh lock preventing rotating refresh-token races.
   - Zero-plaintext config invariant + log redaction tests.
2. **Google Drive Adapter (`drivequilt_storage::gdrive`):**
   - Enable `opendal` `services-gdrive` behind a feature flag.
   - Control-plane extensions for shared quota (`about.get`, `quota_shared = true`), immutable `fileId`, duplicate filename disambiguation, and Google Docs virtual document classification.
   - `wiremock` integration tests simulating `429 Retry-After`, token expiry under concurrency, duplicate names, and quota reporting.
3. **Alpha Cloud Adapter (`drivequilt_storage::alpha_cloud`):**
   - Implement adapter matching confirmed Alpha Cloud API spec with TLS mandatory by default.
4. **CLI Extensions (`apps/cli`):**
   - `drivequilt provider add-gdrive <label>`, `drivequilt provider add-alpha-cloud <label>`, `drivequilt provider auth-status`, `drivequilt quota`.
5. **Verification:**
   - Pass shared `drivequilt_testkit` contract suite against mocked Google Drive + Alpha Cloud backends.
   - Verify zero secret leakage in config files, errors, and tracing output.

## Explicitly Excluded from Phase 2
- SQLite metadata indexing & FTS5 search (Phase 3)
- Durable persistent transfer queue (Phase 4)
- Native Iced desktop GUI (Phase 5)
- Production Google OAuth public verification submission (Phase 10)
