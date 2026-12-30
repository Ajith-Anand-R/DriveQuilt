# DriveQuilt — Phase 0 Final Report

**Date:** 2026-12-30  
**Phase Status:** **Complete (Pending Explicit Project Owner Approval to Start Phase 1)**  
**Tagline:** *One App. All Your Storage.*  
**Organization:** Alpha Innovations

---

## 1. Understanding of the Product
DriveQuilt is an open-source, local-first universal storage manager built in Rust. It connects multiple consumer cloud accounts (e.g., 4+ Google Drive accounts, OneDrive, Dropbox), personal servers (Alpha Cloud, NAS, Android personal servers), local/removable storage (folders, external HDDs, USB drives, SD cards), developer object stores (S3, R2, B2, Azure Blob, GCS), and network protocols (WebDAV, SFTP, SMB, HTTP-read, FTP with warning) through a single native desktop interface and CLI.

DriveQuilt stays **architecturally independent from Alpha Cloud** — Alpha Cloud integrates as one optional provider adapter. All core pooling keeps ordinary files **intact** on a chosen provider (or replicated whole in Protection Mode) with zero mandatory hosted relay, subscription, or Electron/Node runtime.

## 2. Environment Inspection Results
Full audit: [engineering/ENVIRONMENT_AUDIT.md](engineering/ENVIRONMENT_AUDIT.md).

- **Host OS & Hardware:** Windows 11 Home Insider Preview (`10.0.26340`, 64-bit), AMD Ryzen 7 7435HS (8C/16T), `15.8 GB` RAM, `97.2 GB` free on `C:`.
- **Windows Native:** `git 2.56.0.windows.2`, `rustup 1.29.4`, `rustc 1.100.1`, `cargo 1.100.1`, `rustfmt 1.11.0-stable`, `clippy 0.1.100`, `rust-analyzer`, Visual Studio Community `2026` (`VC Tools 14.52.37025`), Windows SDK `10.0.28000.0`, `cmake 4.4.4`, `ninja 1.13.2`.
  - Default `rustup` toolchain is `stable-x86_64-pc-windows-gnu`; `stable-x86_64-pc-windows-msvc` is also installed and used via `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc` for DriveQuilt verification.
- **WSL Ubuntu 24.04.5 LTS:** Running on WSL2 kernel `6.18.58.1`. Has `gcc 13.3.0`, `clang 18.1.3`, `cmake 3.28.3`, `ninja 1.11.1`, `pkg-config 1.8.1`, `git 2.43.0`, `openssl 3.0.13`. Missing Rust toolchain and GUI/keyring/FUSE dev headers inside WSL.

## 3. Tools Already Installed
- Rust core: `rustup`, `rustc`, `cargo`, `rustfmt`, `clippy`, `rust-analyzer` (both `gnu` and `msvc` toolchains)
- Cargo utilities: `cargo-nextest 0.9.154`, `cargo-audit 0.23.0`, `cargo-deny 0.22.3`, `cargo-llvm-cov 0.9.4`, `cargo-bloat 0.12.1`, `cargo-outdated 0.20.0`, `cargo-binstall`, `cargo-miri`
- Native build tools: Visual Studio Community 2026, Windows SDK `10.0.28000.0`, `cmake`, `ninja`

## 4. Newly Installed Tools
Only missing justified Rust components were installed via official `rustup`:
- `rust-src` on `stable-x86_64-pc-windows-gnu`
- `rust-src` on `stable-x86_64-pc-windows-msvc`
- `llvm-tools-preview` on `stable-x86_64-pc-windows-msvc` (required for `cargo-llvm-cov`)

No existing tools were uninstalled, downgraded, or altered. No global `.cargo/config.toml` or `rustup default` change was made.

## 5. Missing Tools & Blockers
- **Not blocking Phase 1:** `rustup`/`cargo` and Linux GUI/keyring/FUSE dev packages inside WSL Ubuntu 24.04 (needed when doing local Linux cross-checks/GUI testing).
- **Deferred (later phases):** `cargo-flamegraph`, `cargo-fuzz` (nightly/Linux, Phase 9), `cargo-about` / `cargo-cyclonedx` (Phase 10), WinFsp driver (Phase 11 only — intentionally **not** installed).
- **No elevated permissions or restarts required.**

## 6. Skills Discovered and Configured
Full inventory: [engineering/SKILLS_INVENTORY.md](engineering/SKILLS_INVENTORY.md).
- Checked installed skills and Agent Marketplace (`rust`, `sqlite`, `security`).
- No dedicated trusted Rust/Tokio/OpenDAL/SQLite/Iced/OAuth skills were available; enterprise SaaS plugins (`CrowdStrike`, `SentinelOne`, `Orca`, `SonarQube`, `Auth0`, etc.) were **not installed** as irrelevant or requiring commercial tokens.
- Mitigated by creating authoritative local project guides: `AGENTS.md`, `docs/engineering/RUST_GUIDELINES.md`, `docs/engineering/ASYNC_GUIDELINES.md`, `docs/security/SECURITY_ARCHITECTURE.md`, and `docs/testing/TEST_STRATEGY.md`.

## 7. Verified Technology Stack
All versions queried live from `crates.io` API on `2026-12-30` (full matrix: [engineering/DEPENDENCY_MATRIX.md](engineering/DEPENDENCY_MATRIX.md)):
- **Core:** Rust Edition 2024 (MSRV **`1.95`**, dictated by `opendal 0.60.0`), `tokio 1.55.1`, `serde 1.0.230`, `thiserror 2.0.27`, `anyhow 1.0.105`, `clap 4.6.10`, `tracing 0.1.45`
- **Storage:** `opendal 0.60.0` (`Apache-2.0`; includes `memory`, `fs`, `gdrive`, `onedrive`, `dropbox`, `s3`, `b2`, `gcs`, `azblob`, `webdav`, `sftp`, `ftp`, `http`)
- **HTTP/TLS:** `reqwest 0.13.6`, `rustls 0.23.49`
- **Metadata & Search:** `rusqlite 0.44.0` (`bundled-full` SQLite + FTS5); `tantivy 0.27.0` deferred unless FTS5 misses `< 100 ms` target at 1M rows
- **Auth & Security:** `oauth2 5.1.0`, `keyring 4.2.0` / `keyring-core 1.1.1`, `secrecy 0.10.3`, `zeroize 1.9.2`, `blake3 1.8.9`, `sha2 0.11.3`, `chacha20poly1305 0.11.0`, `argon2 0.6.0`
- **UI (Phase 5):** `iced 0.14.0` (`MIT`) — primary candidate; re-verify RAM/AccessKit at start of Phase 5
- **Local Streaming (Phase 8):** `axum 0.8.9`, `tower 0.5.3`, `tower-http 0.7.1`
- **Testing & Bench:** `criterion 0.8.2`, `proptest 1.12.0`, `insta 1.49.0`, `tempfile 3.27.0`, `wiremock 0.6.5`

## 8. Rejected Dependencies & Reasons
- **`slint 1.19.1`:** Excluded from core due to `GPL-3.0-only OR LicenseRef-Slint-...` licensing friction vs Iced's `MIT`.
- **`dioxus 0.7.10` (WebView mode):** Deferred; relies on system browser engine (conflicting with native-first architecture).
- **`gpui 0.3.0`:** Deferred; younger standalone cross-platform widget ecosystem compared to Iced.
- **`yup-oauth2 12.1.2`:** Deferred; Google-only and older release (`2026-01-07`) vs unified `oauth2 5.1.0`.
- **`winfsp 0.13.3+winfsp-2.1`:** Excluded from default workspace due to `LGPL-3.0-only` license and WinFsp driver redistribution rules; isolated strictly to optional Phase 11 `drivequilt_mount`.
- **Note on `deny.toml`:** All Phase 0–9 dependencies are compatible with `MIT OR Apache-2.0`.

## 9. Architecture Decisions
Ten ADRs authored under [decisions/README.md](decisions/README.md):
- Rust Edition 2024 + `unsafe_code = "forbid"` (`ADR-0001`)
- Apache OpenDAL behind capability-based `StorageProvider` facade (`ADR-0002`)
- Iced primary native UI — proposed, re-verify Phase 5 (`ADR-0003`)
- SQLite `rusqlite` `bundled-full` WAL mode (`ADR-0004`)
- SQLite FTS5 first, Tantivy conditional (`ADR-0005`)
- OS credential vaults via `keyring` (`ADR-0006`)
- Whole-file storage pooling; no default cross-account file splitting (`ADR-0007`)
- Windows-primary, cross-platform core (`ADR-0008`)
- Proposed `MIT OR Apache-2.0` dual license — **pending owner approval** (`ADR-0009`)
- Optional isolated virtual drive mounting in Phase 11 (`ADR-0010`)

## 10. Repository Structure
Local Git repository initialized on `main` (no remote, no push). Minimal scaffolded workspace:
- `crates/drivequilt_core`, `crates/drivequilt_storage`, `crates/drivequilt_testkit`, `apps/cli` (`drivequilt`)
- Excluded isolated experiment: `experiments/compat_core`
- Config & governance: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `.editorconfig`, `.gitignore`, `AGENTS.md`, `README.md`, `LICENSE` (draft pending approval), `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, `CODE_OF_CONDUCT.md`
- CI/Security/Release templates (actions pinned to verified 40-char commit SHAs): `.github/workflows/ci.yml`, `.github/workflows/security.yml`, `.github/workflows/release.yml`
- Tooling & benchmarks: `scripts/verify_doc_links.ps1`, `benchmarks/README.md`

## 11. Documentation Inventory
Central index: [README.md](README.md).
- Product (`docs/product/`): 9 files
- Architecture (`docs/architecture/`): 16 files
- Engineering (`docs/engineering/`): 14 files
- Security (`docs/security/`): 10 files
- Providers (`docs/providers/`): 12 files
- Performance (`docs/performance/`): 9 files
- Design & UX (`docs/design/`): 8 files
- Testing (`docs/testing/`): 9 files
- Release (`docs/release/`): 8 files
- ADRs (`docs/decisions/`): 11 files
- Phase Reports (`docs/PHASE_0_REPORT.md`, `docs/PHASE_1_EXECUTION_PLAN.md`): 2 files

## 12. Security Considerations
Covered in [security/THREAT_MODEL.md](security/THREAT_MODEL.md), [security/CREDENTIAL_STORAGE.md](security/CREDENTIAL_STORAGE.md), and [security/ENCRYPTION.md](security/ENCRYPTION.md):
- Zero plaintext credential storage; OS vault only (`keyring`) + `secrecy` / `zeroize`.
- `unsafe_code = "forbid"` workspace-wide.
- Strict `VirtualPath` traversal/reserved-name rejection and symlink containment.
- Loopback-only (`127.0.0.1` / `[::1]`) streaming server with ephemeral random token & `Host` validation.
- Non-destructive moves (verify destination before deleting source).
- SHA-pinned GitHub Actions with `persist-credentials: false` and `permissions: contents: read`.
- Zero secrets committed or requested.

## 13. Performance Targets (Provisional Goals — Not Measured Results)
See [performance/PERFORMANCE_TARGETS.md](performance/PERFORMANCE_TARGETS.md):
- Cold GUI startup `< 2.0 s`; Idle GUI RAM `< 80 MB` *(measure Iced/wgpu baseline in Phase 5)*
- Indexed filename search `< 100 ms` p95 across `1,000,000+` rows
- Bounded streaming transfer buffer `< 64 MB` independent of file size
- Background idle CPU `< 1%`

## 14. Compatibility Experiment Results
Executed in isolated `experiments/compat_core` (`RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc`):
- Command: `cargo test --no-fail-fast` -> **Exit `0`** (2m 51s cold compile, 400 locked crates).
- Tests passed: `sqlite_fts5_is_compiled_in ... ok`, `blake3_and_xchacha20poly1305_link ... ok` (`2 passed; 0 failed`).
- Verified simultaneous resolution & compilation of: `opendal 0.60.0` (`memory`, `fs`, `gdrive`, `onedrive`, `dropbox`, `s3`, `webdav`, `http`, `executors-tokio`, `layers-retry`, `layers-throttle`, `layers-timeout`), `tokio 1.55.1`, `reqwest 0.13.6` (`rustls`), `rusqlite 0.44.0` (`bundled-full`), `oauth2 5.1.0`, `keyring 4.2.0`, `secrecy 0.10.3`, `zeroize 1.9.2`, `blake3 1.8.9`, `sha2 0.11.3`, `chacha20poly1305 0.11.0`, `argon2 0.6.0`, `axum 0.8.9`, `tower 0.5.3`, `tower-http 0.7.1`.
- **Two valuable findings caught by experiment:**
  1. `opendal 0.60.0` `Operator::new(builder)` already returns `Result<Operator>` (`.finish()` was removed).
  2. `oauth2 5.1.0` default features pulled in `reqwest 0.12.28` alongside `reqwest 0.13.6` (and `tower-http 0.6.11` alongside `0.7.1`). In Phase 2, disable default `reqwest` feature in `oauth2` if single-version cleanliness is desired.
- **Not tested in Phase 0:** `iced 0.14.0` GUI compile/runtime probe (scheduled at start of Phase 5).

## 15. Quality Gate Results (Exact Executed Commands)
All run on `stable-x86_64-pc-windows-msvc` (`rustc 1.100.1`):

| Check | Command | Exit Code | Result |
| --- | --- | --- | --- |
| Metadata | `cargo metadata --format-version 1 --no-deps` | `0` | PASS |
| Check | `cargo check --workspace --all-targets` | `0` | PASS (`0.44s`, 0 errors) |
| Format | `cargo fmt --all -- --check` | `0` | PASS |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | `0` | PASS (`0.56s`, pedantic enabled) |
| Tests | `cargo test --workspace` | `0` | PASS (3 passed; 0 failed) |
| Nextest | `cargo nextest run --workspace` | `0` | PASS (`0.026s`, 3 passed; 0 skipped) |
| Docs | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | `0` | PASS (`7.54s`, 0 warnings) |
| Deny | `cargo deny check` | `0` | PASS (`advisories ok, bans ok, licenses ok, sources ok`; duplicate `windows-sys`/`windows-link` warnings from transitive deps) |
| Audit | `cargo audit` | `0` | PASS (1,712 advisories loaded, 141 crates scanned, 0 vulnerabilities) |
| Doc Links | `scripts/verify_doc_links.ps1` | `0` | PASS (116 markdown files, 154 internal links, 0 broken) |

*Honesty note:* A passing minimal Phase 0 scaffold confirms toolchain, lint, security, and boundary health — **not** application correctness.

*Minor benign warnings noted:* `cargo nextest` reports `opendal` unused in `drivequilt_storage` lib target (used only in its unit test during Phase 0; will move to active use in Phase 1). `cargo deny` reports expected `license-not-encountered` warnings for future-phase permissive allowlist entries and 2 upstream duplicate transitive crate warnings (`windows-link`, `windows-sys`).

## 16. Unresolved Architectural Decisions
1. **Google Drive OAuth Scope Strategy:** `drive.file` (sensitive, simpler verification) vs `drive` (restricted, full explorer, heavier review) vs BYO OAuth Client ID mode.
2. **Alpha Cloud Wire Protocol:** Confirm whether Alpha Cloud exposes WebDAV, S3-compatible API, or custom REST API before Phase 2.
3. **Final UI Confirmation (`iced 0.14.0`):** Validate AccessKit, virtual list FPS, and idle RSS in Phase 5 prototype.
4. **Search Engine (Resolved 2026-12-30):** **SQLite + Rusqlite + FTS5** (WAL, bundled SQLite; optional `moka` cache if justified) is **finalized** over Redb, Fjall, and Turso. Reconsider Tantivy **only** if measured benchmarks reveal a genuine bottleneck.
5. **Headless Linux Vault UX:** Decide whether Phase 9 adds an optional passphrase-encrypted local fallback vault for servers without Secret Service.

## 17. Google OAuth Publication Requirements
- Desktop clients MUST use **OAuth 2.0 Authorization Code + PKCE (`S256`)** with **Desktop app** client ID and loopback IP redirect (`http://127.0.0.1:<port>`).
- `drive.file` is **sensitive** (not restricted): requires basic verification, public HTTPS Privacy Policy & Terms on an authorized domain, demo video, and scope justification — **no mandatory CASA third-party audit**.
- `drive` and `drive.readonly` are **restricted**: full verification + potential annual third-party security assessment (CASA/RAMP).
- Development mode supports up to **100 test users** before production verification.
- See [security/PROVIDER_PERMISSIONS.md](security/PROVIDER_PERMISSIONS.md) and [providers/GOOGLE_DRIVE.md](providers/GOOGLE_DRIVE.md).

## 18. Rustyard Publication Requirements
Verified live against `rustyardorg/rustyard/main/CONTRIBUTING.md` (full doc: [release/RUSTYARD_PUBLICATION.md](release/RUSTYARD_PUBLICATION.md)):
- Public GitHub repository + OSI license + Rust ≥ 30% (top 1–2 language).
- Data-only TOML manifest at `registry/apps/drivequilt.toml` (`name`, `repository`, `alternatives_to`, `category`, `gui`, `binaries`).
- Automated checks: VirusTotal scan on release assets, automated Claude source review, package ownership check, `Cargo.lock` RustSec check (`Vulnerable dependencies` label for serious network-reachable advisories with fixes ≥ 3 months old).
- **Verified Build** badge achieved via `actions/attest-build-provenance` (already wired into `.github/workflows/release.yml`).

## 19. Recommended MVP Scope
Defined in [product/MVP_SCOPE.md](product/MVP_SCOPE.md): Phases 1–5 — local/removable storage, multi-account Google Drive + Alpha Cloud, SQLite WAL + FTS5 offline catalog/search, persistent streaming transfer engine (non-destructive moves), native Iced desktop UI, basic whole-file pooling, and secret-free config import/export.

## 20. Exact Phase 1 Execution Plan
See [PHASE_1_EXECUTION_PLAN.md](PHASE_1_EXECUTION_PLAN.md).

## 21. Changes Made to the Local Environment
- Installed `rust-src` on `stable-x86_64-pc-windows-gnu` and `stable-x86_64-pc-windows-msvc`.
- Installed `llvm-tools-preview` on `stable-x86_64-pc-windows-msvc`.
- Created local Git repo and files strictly inside `c:\Users\ajith\Desktop\DriveQuilt\`.
- Stored temporary crates.io query JSON in `$env:TEMP\drivequilt_crates_meta.json` (harmless temp file).
- Zero remotes added, zero commits pushed, zero cloud resources created, zero existing tools removed.

## 22. Remaining Risks
Tracked in [engineering/RISK_REGISTER.md](engineering/RISK_REGISTER.md). Highest-priority risks:
- `R-01`: Google OAuth restricted scope review time/cost.
- `R-02`: Data safety invariants during cross-provider moves (mitigated by design + fault-injection tests).
- `R-03`: Iced `0.14.0` RAM/AccessKit maturity (mitigated by Phase 5 prototype gate).
- `R-09`: Unsigned Windows binary false positives during Rustyard VirusTotal scanning.

## 23. Decisions Requiring Project Owner Approval
Before starting **Phase 1**, please confirm:
1. **Approve Phase 0 completion** and authorize beginning **Phase 1** (local/memory storage engine + CLI only).
2. **Confirm License Selection:** Approve `MIT OR Apache-2.0` dual license (recommended) or specify an alternative before replacing the draft `LICENSE` notice.
3. **Confirmed GitHub Repository:** `https://github.com/Ajith-Anand-R/DriveQuilt` (configured locally as `origin`; **not pushed**). Security contact email still needed prior to public release / Phase 10.
4. **Confirm Pre-Phase-2 Decisions:** Google Drive OAuth scope approach (`drive.file` vs `drive` vs BYO Client ID) and Alpha Cloud server protocol/API spec.
