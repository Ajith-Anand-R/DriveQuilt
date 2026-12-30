# Changelog

All notable changes to Alpha Nexus will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project intends to adhere to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) starting at `0.1.0`.

## [Unreleased]

### Phase 2 — Real Cloud Storage Integration (2026-12-30)

- Added `nexus_auth` crate: typed `CredentialId`, `GoogleDriveScope` (`drive.file` default / `drive` opt-in), `OAuthClientConfig`, redacted `AuthTokenSet`, `AuthState`, `CredentialStore` (`OsKeyringStore` via `keyring 4.2.0` + `InMemoryCredentialStore`), PKCE `S256` + CSPRNG `state` + loopback listener (`127.0.0.1:0`), single-flight `TokenManager`, and `rpassword` secret prompting.
- Extended `nexus_core` with `QuotaStatus` (`Available | Unlimited | Unknown`) and `QuotaInfo.{status, retrieved_at}`.
- Extended `nexus_storage` with `network.rs` retry/backoff/`Retry-After`/rate-limit policy, `GoogleDriveProvider` (Drive REST API v3 with multi-account support, `about.get` shared quota, pagination, duplicate ambiguity refusal, `VirtualDocument` handling, soft-delete trash, range read, multipart upload, single `401` refresh retry, `429` backoff), `WebDavProvider` (OpenDAL `0.60.0` `services-webdav` + explicit `opendal::install_default()` rustls transport, HTTPS-mandatory default, Alpha Cloud v7.0 `/dav/` support), and secret-free TOML config `schema_version = 2` (reads `v1`).
- Extended `alpha-nexus` CLI with `auth configure`, `auth status`, `provider add-gdrive`, `provider add-webdav`, `provider login`, `provider reconnect`, `provider logout`, `provider quota`, `provider health`, and `storage summary`.
- Added Phase 1 regression suite (`regression.rs`), `axum` mock-network integration suite (`cloud_mock_tests.rs`), and Criterion mock-cloud benchmark suite (`cloud_bench.rs`).
- Verified `30/30` tests (`cargo test` & `cargo nextest`), `clippy -D warnings`, `doc -D warnings`, `cargo deny check` (added `CDLA-Permissive-2.0` for `webpki-root-certs`), `cargo audit` (`0` vulnerabilities; `3` Linux-only transitive `zbus` unmaintained warnings), and `0` secret-scan hits.
- Added `docs/PHASE_2_REPORT.md`, `docs/PHASE_3_EXECUTION_PLAN.md`, `docs/providers/GOOGLE_DRIVE_SETUP.md`, `docs/providers/WEBDAV_SETUP.md`, `docs/security/OAUTH_VERIFICATION_PLAN.md`, and `docs/performance/PHASE_2_BENCHMARKS.md`.
- Real live Google Drive / Alpha Cloud tests remain pending owner credentials; no live results were fabricated.

### Phase 1 — Core Storage Engine & CLI (2026-12-30)

- Finalized approved dual **`MIT OR Apache-2.0`** license (`LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`).
- Implemented `nexus_core`: strongly typed IDs (`ProviderId`, `AccountId`, `FileId`, `DirId`), validated `VirtualPath` and `ProviderPath` with Windows reserved-name and traversal protection, metadata/capability/quota/health types, structured `NexusError` taxonomy, and transfer options.
- Implemented `nexus_storage`: capability-based `StorageProvider` / `StorageWriter` traits, Apache `OpenDAL 0.60.0` adapters (`LocalFsProvider` with atomic staging + symlink-escape guard, `MemoryProvider` with prefix-based virtual dirs), thread-safe `StorageRegistry`, bounded-memory streaming transfer engine with BLAKE3 verification and cancellation, and secret-free TOML config store.
- Implemented `nexus_testkit`: reusable single-provider and cross-provider contract suites plus `FaultInjectingProvider`.
- Implemented `alpha-nexus` CLI (`version`, `provider add-local/list/remove/info`, `ls`, `stat`, `mkdir`, `upload`, `download`, `copy`, `rename`, `delete --yes`, `doctor`) with `--json`, `--config`, exit codes, and `stderr` progress reporting.
- Added compiled-binary CLI integration tests, property tests (`proptest`), and Criterion benchmark suite (`storage_bench`).
- Added `docs/PHASE_1_REPORT.md`, `docs/PHASE_2_EXECUTION_PLAN.md`, `docs/engineering/CLI_REFERENCE.md`, and `docs/performance/PHASE_1_BENCHMARKS.md`.

### Phase 0 — Foundation & Architecture (2026-12-30)

- Initialized Git repository on `main` (local only; no remote configured or pushed).
- Audited Windows and WSL Ubuntu 24.04 development environments and Cargo utilities.
- Verified live `crates.io` metadata, licenses, MSRVs, and upstream compatibility for candidate dependencies.
- Verified upstream Rustyard `CONTRIBUTING.md` manifest schema and Verified Build requirements (`actions/attest-build-provenance`).
- Scaffolded minimal Cargo workspace (`nexus_core`, `nexus_storage`, `nexus_testkit`, `apps/cli`) with Rust 2024 edition and MSRV `1.95`.
- Configured `rustfmt.toml`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `.editorconfig`, `.gitignore`, and GitHub Actions workflow definitions (CI, Security, Release template).
- Authored complete product, architecture, engineering, security, provider, performance, design, testing, release, and ADR documentation under `docs/`.
- Created `AGENTS.md`, `docs/PHASE_0_REPORT.md`, and `docs/PHASE_1_EXECUTION_PLAN.md`.
- No product features, GUI screens, real-account OAuth flows, or cloud resources were implemented or created.
