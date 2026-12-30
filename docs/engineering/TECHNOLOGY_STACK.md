# Technology Stack

All versions verified directly from `crates.io` API on **2026-12-30**.

## Estimated Development Effort & Language Distribution

| Technology | Usage | Estimated Share |
| --- | --- | ---: |
| Rust Core | Application logic and storage management | 25% |
| Apache OpenDAL | Universal storage integration | 20% |
| Iced | Native desktop UI | 20% |
| Tokio | Async operations and concurrent transfers | 10% |
| SQLite + Rusqlite | Metadata, caching and FTS5 search | 8% |
| Reqwest + Rustls | Networking and secure connections | 5% |
| OAuth2 + Keyring | Authentication and credential management | 4% |
| BLAKE3 + XChaCha20Poly1305 | Integrity and encryption | 3% |
| Serde + Clap + Tracing | Configuration, CLI and logging | 3% |
| Axum | Local API and media streaming | 2% |

Estimated language split (application code): **Rust ~98%**, **SQL ~2%**, **JavaScript/TypeScript/Python 0%**. *(Bundled SQLite itself is written in C; this trade-off is intentionally accepted for proven reliability.)*

## Selected Core Stack

| Layer | Technology | Version | Rationale |
| --- | --- | --- | --- |
| Language & Edition | Rust (Edition 2024) | `1.100.1` (MSRV `1.95`) | Memory safety, zero-cost abstractions, cross-platform native binaries |
| Async Runtime | `tokio` | `1.55.1` | Industry standard, mature timers/IO/channels/cancellation |
| Storage Abstraction | `opendal` (Apache OpenDAL) | `0.60.0` | 50+ services, unified operator, streaming, composable retry/throttle layers |
| Serialization | `serde` / `serde_json` / `toml` | `1.0.230` / `1.0.157` / `1.2.3+spec-1.1.0` | Ubiquitous, zero-boilerplate structured data |
| HTTP & TLS | `reqwest` + `rustls` | `0.13.6` + `0.23.49` | Pure-Rust TLS (avoids OpenSSL DLL issues on Windows) |
| Errors | `thiserror` (libs) / `anyhow` (bins) | `2.0.27` / `1.0.105` | Clean boundary between typed errors and CLI context |
| Logging | `tracing` + `tracing-subscriber` | `0.1.45` + `0.3.24` | Structured async spans and secret-safe filtering |
| CLI | `clap` | `4.6.10` | Ergonomic derive-based subcommands & shell completions |
| Metadata DB | `rusqlite` (`bundled-full`) | `0.44.0` | **Finalized:** SQLite WAL + bundled amalgamation (over Redb, Fjall, Turso) |
| Search (Finalized) | SQLite FTS5 | Bundled | **Finalized:** Atomic with metadata; zero duplicate index |
| In-Memory Cache (Optional) | `moka` | Eval later | Introduce only if justified by measured read/UI hotspots |
| Search (Fallback Only) | `tantivy` | `0.27.0` | Reconsider **only** if measured benchmarks reveal a genuine FTS5 bottleneck |
| OAuth2 | `oauth2` | `5.1.0` | Official RFC 6749/PKCE flows; no unmaintained wrappers |
| OS Vault | `keyring` / `keyring-core` | `4.2.0` / `1.1.1` | Native Windows Credential Manager, macOS Keychain, Linux Secret Service |
| Secret Hygiene | `secrecy` + `zeroize` | `0.10.3` + `1.9.2` | Prevent accidental `Debug`/log leakage and zero memory on drop |
| Hashing | `blake3` + `sha2` | `1.8.9` + `0.11.3` | BLAKE3 for fast local dedup/integrity; SHA-256 for provider interop |
| Encryption (Phase 9) | `chacha20poly1305` + `argon2` | `0.11.0` + `0.6.0` | Modern AEAD (`XChaCha20-Poly1305`) + memory-hard KDF (`Argon2id`) |
| Desktop UI (Phase 5) | `iced` | `0.14.0` | Elm architecture, `wgpu` native rendering, MIT license, COSMIC ecosystem |
| Loopback API (Phase 8) | `axum` + `tower` + `tower-http` | `0.8.9` + `0.5.3` + `0.7.1` | Clean Tokio-native HTTP range streaming |

## Native (Non-Rust) Dependency Transparency
DriveQuilt requires **no Electron, Node.js, or JavaScript frontend**, but transparently includes native C/OS components where justified:
- SQLite C amalgamation (compiled statically via `rusqlite` `bundled-full`, Public Domain).
- OS graphics drivers & windowing APIs (`wgpu` -> DirectX 12 / Vulkan / Metal).
- OS credential vaults (Windows Credential Manager, macOS Keychain, Linux Secret Service).
- Optional Phase 11 filesystem drivers (WinFsp kernel driver on Windows, FUSE3 on Linux).

## Evaluated & Rejected / Deferred Alternatives
- **`slint` (`1.19.1`):** Rejected as default due to `GPL-3.0-only OR LicenseRef-Slint-...` commercial licensing friction vs Iced's pure `MIT`.
- **`gpui` (`0.3.0`):** Deferred; impressive performance in Zed, but younger standalone cross-platform widget ecosystem & docs compared to Iced.
- **`dioxus` (`0.7.10`):** Deferred; WebView mode introduces system browser engine dependency (conflicting with native-first goal).
- **`egui` (`0.38.1`):** Strong fallback for dev tools, but immediate-mode layout is less ergonomic for complex consumer desktop styling and AccessKit data tables.
- **`yup-oauth2` (`12.1.2`):** Deferred; Google-only and last updated `2026-01-07`. Using `oauth2` (`5.1.0`) gives one consistent PKCE flow across Google, OneDrive, and Dropbox.
- **`winfsp` (`0.13.3+winfsp-2.1`):** Excluded from core due to `LGPL-3.0-only` crate license + GPLv3/FLOSS-exception driver installer. Isolated strictly to optional Phase 11 `drivequilt_mount`.
