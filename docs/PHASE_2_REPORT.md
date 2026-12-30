# Phase 2 Report — Real Cloud Storage Integration

**Project:** DriveQuilt (`One App. All Your Storage.`)
**Version:** `0.1.0-alpha.2`
**Date:** 2026-12-30
**Status:** **Complete (mock-verified)** — awaiting owner approval for Phase 3 and manual live-account verification.

---

## 1. Implemented Features
- **New crate `crates/drivequilt_auth/`:**
  - Typed `CredentialId`, `GoogleDriveScope` (`DriveFile` default / `DriveFull` opt-in), `OAuthClientConfig`, redacted `AuthTokenSet` (custom `Debug` + `secrecy::SecretString`), `AuthState`, and `AuthError`.
  - `CredentialStore` trait with native `OsKeyringStore` (`keyring 4.2.0`: Windows Credential Manager, macOS Keychain, Linux Secret Service — **no plaintext fallback**) and injectable `InMemoryCredentialStore`.
  - `PkceSession` (`S256` + CSPRNG `state` + constant-time `subtle` comparison), `build_authorization_url`, `exchange_authorization_code`, `refresh_access_token`, `revoke_token`.
  - `LoopbackListener` (`127.0.0.1:0` loopback-only, one-time callback, timeout, cancellation, denied-consent, state mismatch, safe HTML, auto-shutdown) and `open_system_browser`.
  - `TokenManager` with per-account single-flight `tokio::sync::Mutex` refresh lock, 5-minute proactive refresh buffer, `force_refresh`, and best-effort `logout`.
  - Secret prompting via `rpassword 8.0.0` (`prompt_secret`, `prompt_optional_secret`).
- **Extended `crates/drivequilt_core/`:**
  - Added `QuotaStatus` (`Available | Unlimited | Unknown`) and `QuotaInfo.{status, retrieved_at}` (`#[serde(default)]`).
- **Extended `crates/drivequilt_storage/`:**
  - `network.rs`: `FailureClass`, `NetworkPolicy`, `parse_retry_after`, `classify_http_status`, `execute_with_retry` (idempotent-guarded, jittered exponential backoff, `Retry-After`, semaphore limiter, cancellation).
  - `gdrive.rs`: Multi-account `GoogleDriveProvider` over Drive REST API v3 + `TokenManager` (configurable `api_base_url`/`upload_base_url`, `about.get` identity + shared quota, `pageToken` pagination, duplicate-filename ambiguity refusal, Google Workspace `VirtualDocument` classification, `trashed = false`, soft-delete trash default, HTTP range read, multipart upload, copy, rename, single `401` refresh retry, `429` backoff).
  - `webdav.rs`: `WebDavProvider` over Apache `OpenDAL 0.60.0` (`services-webdav` + explicit `opendal::install_default()` with `http-transport-reqwest-rustls`), mandatory HTTPS unless `allow_insecure_http = true`, TLS certificate validation never disabled, `disable_depth_infinity = true`, `OPTIONS` health probe, and `is_alpha_cloud` support.
  - `config.rs`: `schema_version = 2` (reads `v1` seamlessly), non-secret `GdriveAccountConfig` and `WebdavAccountConfig`, `remove_any`, global unique provider ID validation.
- **Extended `apps/cli/`:**
  - Preserved all Phase 1 commands and added `auth configure`, `auth status`, `provider add-gdrive`, `provider add-webdav`, `provider login`, `provider reconnect`, `provider logout`, `provider quota`, `provider health`, and `storage summary`.
  - Zero CLI-arg passwords/tokens; zero secrets in JSON output or `config.toml`.
- **Expanded Tests & Benchmarks:**
  - Added `crates/drivequilt_storage/tests/regression.rs` (5 Phase 1 regression tests).
  - Added `crates/drivequilt_storage/tests/cloud_mock_tests.rs` (5 `axum` mock-server integration tests).
  - Added `crates/drivequilt_storage/benches/cloud_bench.rs` (Criterion mock-cloud & multi-account benchmarks).

## 2. Verified Provider Capabilities

| Provider | Backend | Read/Write | Server Copy | Range Read | Multipart | Resumable | Quota | Stable IDs | Verification |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Memory | OpenDAL `services-memory` | Yes | No | Yes | N/A | N/A | Unknown | No | Contract suite |
| Local FS | OpenDAL `services-fs` | Yes | No | Yes | N/A | Atomic `.drivequilt-part-*` | Unknown | No | Contract + CLI E2E |
| Google Drive | Drive REST API v3 + `drivequilt_auth` | Yes | Yes | Yes | Yes | **Deferred** | Yes (shared) | Yes (`fileId`) | **Mock server only** |
| WebDAV / Alpha Cloud | OpenDAL `services-webdav` | Yes | Server-dep. | Server-dep. | No | No | Unknown | No | **Mock server only** |

## 3. Authentication Architecture
- **BYO Desktop OAuth Client ID mode** (no embedded app secret; supports verified public identity in Phase 10 without redesign).
- **PKCE `S256`**, CSPRNG `state` checked in constant time (`subtle`), loopback listener strictly on `127.0.0.1:0`, system default browser only (never embedded login views).
- Default scope: `https://www.googleapis.com/auth/drive.file` (**sensitive**, NOT restricted). Explicit opt-in: `https://www.googleapis.com/auth/drive` (**restricted**). **Zero Gmail scopes ever requested.**
- Dropped unused `oauth2` crate to avoid pulling duplicate `reqwest 0.12.x` alongside `reqwest 0.13.6`.

## 4. Credential Storage Verification
- Live smoke test of `drivequilt.exe --json auth status` returned:
  ```json
  { "accounts": [], "vault_available": true, "vault_error": null }
  ```
- Backend on Windows: `windows-native-keyring-store 1.1.0` (Windows Credential Manager) via `keyring 4.2.0`.
- `config.toml` verified to contain **only** non-secret fields and opaque `credential_ref` / `oauth_client_ref` keys.
- `InMemoryCredentialStore` verified account isolation and simulated unavailable-vault failure (no plaintext fallback).

## 5. Multiple Account Support
- Each Google Drive account gets its own `ProviderId`, `AccountId` (`UUIDv7`), isolated `credential_ref`, `scope`, optional `drive_id`, and cached non-secret `remote_email` / `remote_permission_id`.
- Duplicate account sign-ins emit a clear warning based on `permissionId` without merging or clobbering accounts.
- `storage summary` deduplicates shared remote `permissionId` values when computing estimated combined totals and flags `is_incomplete_estimate: true` when any provider lacks quota data or needs reauthentication.
- Removing/logging out an account never deletes remote Drive/WebDAV files.

## 6. Test Counts and Results
All checks executed with `$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"` (`rustc 1.100.1`):
- `cargo metadata --format-version 1`: **exit `0`**
- `cargo fmt --all -- --check`: **exit `0`**
- `cargo check --workspace --all-targets`: **exit `0`**
- `cargo test --workspace`: **exit `0`** (**30 passed, 0 failed, 0 ignored**)
  - `drivequilt_auth` unit/async: `6 passed`
  - `drivequilt_core` unit + proptest: `8 passed`
  - `drivequilt_storage::cloud_mock_tests`: `5 passed`
  - `drivequilt_storage::regression`: `5 passed`
  - `drivequilt_testkit` contract suites: `5 passed`
  - `drivequilt_cli::cli_integration`: `1 passed`
- `cargo nextest run --workspace`: **exit `0`** (**30 passed, 0 skipped** in `0.569s`)
- `cargo clippy --workspace --all-targets -- -D warnings`: **exit `0`** (including `--benches` after adding `cloud_bench.rs`)
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: **exit `0`**
- `cargo build --release --workspace`: **exit `0`**

## 7. Performance Measurements
See [PHASE_2_BENCHMARKS.md](performance/PHASE_2_BENCHMARKS.md) for full CI tables and methodology caveats.
- `registry_register_200_and_resolve`: **`42.969 µs`**
- `gdrive_mock_list_250_paginated` (3 pages, loopback): **`947.74 µs`**
- `oauth_concurrent_refresh_8_way` (1 HTTP refresh hit): **`12.329 ms`**
- `cloud_mock_download_to_mem` (1 MiB / 16 MiB, loopback + BLAKE3): **`276.68 MiB/s`** / **`534.82 MiB/s`**
- Phase 1 `storage_bench`: zero regressions (e.g., `cross_provider_copy_verified` 1 MiB `84.745 MiB/s`, `blake3_local_hash` 1 MiB `1.3753 GiB/s`).
- Warm CLI startup: **`15.2 ms`** (cold first-run post-build: `1,320.1 ms`).

## 8. Binary Size
- `target\release\drivequilt.exe`: **`8,416,768` bytes (`8.03 MiB`)**, unstripped (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`). Growth vs Phase 1 (`2.57 MB` stripped) is expected from `rustls`/`aws-lc-rs`, `reqwest`, `opendal-service-webdav`, and `keyring`.

## 9. Memory Measurements
- 100 MiB local `copy` (BLAKE3 verified) via compiled release CLI: **`PeakWorkingSet64 = 13.70 MiB`** (`240.5 ms`, `exit=0`), well below the `80 MB` provisional target.

## 10. Actual CLI Demonstrations
Executed against an isolated temporary `--config` (removed afterward):
- `drivequilt version` -> `drivequilt 0.1.0-alpha.2 (Rust 2024, windows/x86_64)` (`exit=0`)
- `drivequilt --json auth status` -> `"vault_available": true` (`exit=0`)
- `drivequilt provider add-gdrive personal --name "Google Personal"` -> restricted `drive.file` default (`exit=0`)
- `drivequilt provider add-gdrive college --name "Google College" --scope drive` -> explicit full-access warning (`exit=0`)
- `drivequilt provider list` -> both shown independently with `NeedsReauth` (`exit=0`)
- `drivequilt --json storage summary` -> `"is_incomplete_estimate": true, "unavailable_count": 2` (`exit=0`)
- `drivequilt --json doctor` -> `schema_version: 2, provider_count: 2, healthy_count: 0, unhealthy_count: 2` (`exit=0`)
- Inspected `config.toml` -> **zero secrets**, only opaque `credential_ref` / `oauth_client_ref` keys.
- `drivequilt provider remove personal` & `college` -> cleanly removed (`exit=0`).

## 11. Alpha Cloud Integration Status
- **Verified (read-only inspection of `C:\Users\ajith\Desktop\Alpha\Alpha Cloud`):** Alpha Cloud v7.0 already exposes a native WebDAV server at `/dav`, `/dav/`, `/dav/*path` (`OPTIONS`, `PROPFIND`, `GET`/`HEAD` HTTP `206`, `PUT`, `MKCOL`, `DELETE`, `MOVE`, `COPY`, `LOCK`/`UNLOCK`, Basic Auth / App Passwords, `SlidingRateLimiter` `20`/60 s -> `429`).
- **Integration path:** `WebDavProvider` with `--alpha-cloud` and `disable_depth_infinity = true`.
- **Zero modifications** made to Alpha Cloud; **zero live uploads** performed against the user's server.
- Note: Cloudflare Tunnel free tier caps single HTTP PUT bodies at **100 MB** even though Alpha Cloud disables Axum's internal limit.

## 12. Security and Dependency Audit Results
- **`cargo deny check`:** **exit `0`** after adding `CDLA-Permissive-2.0` to `deny.toml` for `webpki-root-certs v1.0.12` (Mozilla CA root bundle via `rustls-platform-verifier`). Warnings only for duplicate `syn`/`windows-link` versions and 5 unused allowlist licenses (`BSD-2-Clause`, `MPL-2.0`, `OpenSSL`, `Unicode-DFS-2016`, `Zlib`).
- **`cargo audit`:** **exit `0`** — **0 security vulnerabilities** across `377` crate dependencies. `3` allowed `unmaintained` advisories on Linux-only transitive crates from `keyring 4.2.0` -> `zbus-secret-service-keyring-store 1.0.1`:
  - `zbus_names 4.3.5` (`RUSTSEC-2026-0371`)
  - `zvariant 5.15.2` (`RUSTSEC-2026-0370`)
  - `zvariant_derive 5.15.1` (`RUSTSEC-2026-0372`)
- **Secret scan across 37 changed/new Phase 2 files:** **PASS (`0` hits)** for Google API keys, OAuth tokens, refresh tokens, `GOCSPX-` secrets, AWS keys, and private keys.
- **No `unsafe` Rust** (`unsafe_code = "forbid"`).

## 13. Live Verification Status & Required Manual Steps
**NOT executed (blocked — no real credentials in environment):**
- Live Google Drive OAuth sign-in, token refresh, quota query, upload/download/copy against real Google accounts.
- Live connection to the owner's personal Alpha Cloud server.

**Exact manual verification steps for owner:**
1. Follow [GOOGLE_DRIVE_SETUP.md](providers/GOOGLE_DRIVE_SETUP.md) to create a Google Cloud Console **Desktop app** OAuth Client ID and add test users.
2. Run:
   ```bash
   drivequilt auth configure
   drivequilt provider add-gdrive personal --name "Google Personal"
   drivequilt provider add-gdrive college --name "Google College"
   drivequilt provider login personal
   drivequilt provider login college
   drivequilt provider quota personal
   drivequilt storage summary
   drivequilt ls /personal/
   drivequilt copy /personal/<test-file> /college/<test-file>
   ```
3. For Alpha Cloud, follow [WEBDAV_SETUP.md](providers/WEBDAV_SETUP.md) using a Tailscale HTTPS URL (or LAN `--allow-insecure-http` for local testing) and an App Password, then run `drivequilt provider health alpha-cloud` and `drivequilt ls /alpha-cloud/`.

### GitHub Push Blocker (Root Cause Verified)
- `git push -u origin main` failed with: `fatal: the receiving end does not support this repository's hash algorithm`.
- `GIT_TRACE_PACKET=1 git ls-remote origin` confirmed GitHub `Ajith-Anand-R/DriveQuilt` was created with **`object-format=sha256`**, while this local repo uses **`sha1`**.
- **Owner decision needed** (do not rewrite history unprompted):
  - **Option A (Recommended):** Delete/recreate the empty GitHub repo using default **SHA-1**, then push existing history intact.
  - **Option B:** Initialize a fresh local SHA-256 repository (`git init --object-format=sha256`) and migrate commits.
- Also note `.git/config` contains a duplicate typo remote `orgin` alongside `origin` (left untouched).

## 14. Local Git Commits
All Phase 2 commits created locally only (no push, no release). See `git log -n 10 --oneline` after final commit step.

## 15. Remaining Limitations
- Google Drive resumable upload sessions not yet implemented (multipart upload active).
- Google Workspace native docs (`VirtualDocument`) are detected and listed honestly but export conversion is deferred.
- Cross-provider `move` remains deferred until Phase 4 durable transfer journaling.
- WebDAV `RFC 4331` and local OS disk quota reporting remain honestly reported as `Unknown`.
- Linux `keyring` transitive `zbus` unmaintained warnings tracked for future upstream update.
- `drivequilt.exe` is unstripped (`8.03 MiB`); enabling `strip = true` in release profile can shrink distribution binaries later.
- Dedicated live internet benchmarks, cancellation-latency microbenchmark, and fuzzing remain pending.

## 16. Phase 3 Readiness
**READY** — `drivequilt_core`, `drivequilt_auth`, `drivequilt_storage`, `drivequilt_testkit`, and `drivequilt` CLI form a clean, verified foundation for **Phase 3 (Unified Namespace, SQLite + Rusqlite + FTS5 Metadata & Search)**. Do **not** begin Phase 3 until the project owner explicitly approves it and reviews live Google Drive / Alpha Cloud manual test results.
