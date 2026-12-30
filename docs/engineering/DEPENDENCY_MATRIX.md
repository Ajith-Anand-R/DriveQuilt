# Verified Dependency Matrix

All entries queried from `https://crates.io/api/v1/crates/<name>` on **2026-12-30**.

| Crate | Purpose | Version | License | MSRV | Updated | Status | Alternatives |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `opendal` | Storage abstraction | `0.60.0` | `Apache-2.0` | `1.95` | 2026-12-08 | **Active (Phase 0)** | Custom traits, `object_store` |
| `tokio` | Async runtime | `1.55.1` | `MIT` | `1.85` | 2026-12-27 | **Active (Phase 0)** | `smol`, `async-std` |
| `serde` | Serialization | `1.0.230` | `MIT OR Apache-2.0` | `1.71` | 2026-12-08 | **Active (Phase 0)** | — |
| `thiserror` | Library errors | `2.0.27` | `MIT OR Apache-2.0` | `1.77` | 2026-12-28 | **Active (Phase 0)** | Manual `Display` |
| `anyhow` | Binary errors | `1.0.105` | `MIT OR Apache-2.0` | `1.68` | 2026-11-23 | **Active (Phase 0)** | `eyre`, `miette` |
| `tracing` | Structured logs | `0.1.45` | `MIT` | `1.71.0` | 2026-12-14 | **Active (Phase 0)** | `log` |
| `tracing-subscriber` | Log formatter | `0.3.24` | `MIT` | `1.71.0` | 2026-12-14 | **Active (Phase 0)** | `env_logger` |
| `clap` | CLI parser | `4.6.10` | `MIT OR Apache-2.0` | `1.85` | 2026-11-24 | **Active (Phase 0)** | `argh`, `bpaf` |
| `async-trait` | Async trait sugar | `0.1.95` | `MIT OR Apache-2.0` | `1.71` | 2026-12-26 | **Active (Phase 0)** | Native RPITIT (non-dyn) |
| `uuid` | Account/job IDs | `1.30.0` | `Apache-2.0 OR MIT` | `1.89.0` | 2026-12-22 | **Active (Phase 0)** | `ulid` |
| `tempfile` | Test temp dirs | `3.27.0` | `MIT OR Apache-2.0` | `1.63` | 2026-03-11 | **Active (Phase 0)** | Manual cleanup |
| `reqwest` | HTTP client | `0.13.6` | `MIT OR Apache-2.0` | `1.85.0` | 2026-12-29 | Compat-tested | `ureq`, `hyper` |
| `rustls` | TLS stack | `0.23.49` | `Apache-2.0 OR ISC OR MIT` | `1.71` | 2026-12-18 | Compat-tested | `native-tls` |
| `rusqlite` | SQLite + FTS5 | `0.44.0` | `MIT` | `1.89.0` | 2026-12-10 | Compat-tested (Phase 3) | `sqlx` |
| `oauth2` | OAuth2 + PKCE | `5.1.0` | `MIT OR Apache-2.0` | `1.71` | 2026-12-29 | Compat-tested (Phase 2) | `yup-oauth2` |
| `keyring` | OS cred vault | `4.2.0` | `MIT OR Apache-2.0` | `1.88.0` | 2026-12-27 | Compat-tested (Phase 2) | `keyring-core` |
| `keyring-core` | Vault traits | `1.1.1` | `MIT OR Apache-2.0` | `1.85` | 2026-12-25 | Planned (Phase 2) | — |
| `secrecy` | Secret wrappers | `0.10.3` | `Apache-2.0 OR MIT` | `1.60` | 2024-10-09 | Compat-tested (Phase 2) | Custom newtypes |
| `zeroize` | Memory wipe | `1.9.2` | `Apache-2.0 OR MIT` | `1.85` | 2026-11-17 | Compat-tested (Phase 2) | — |
| `blake3` | Fast hashing | `1.8.9` | `CC0-1.0 OR Apache-2.0` | n/a | 2026-12-01 | Compat-tested (Phase 4) | `xxhash` (non-crypto) |
| `sha2` | Interop hash | `0.11.3` | `MIT OR Apache-2.0` | `1.88` | 2026-11-30 | Compat-tested (Phase 2) | `ring` |
| `chacha20poly1305` | AEAD encryption | `0.11.0` | `Apache-2.0 OR MIT` | `1.85` | 2026-08-05 | Compat-tested (Phase 9) | `aes-gcm` |
| `argon2` | KDF | `0.6.0` | `MIT OR Apache-2.0` | `1.85` | 2026-08-27 | Compat-tested (Phase 9) | `scrypt` |
| `axum` | Loopback API | `0.8.9` | `MIT` | `1.80` | 2026-04-14 | Compat-tested (Phase 8) | `tiny_http` |
| `tower` | Middleware | `0.5.3` | `MIT` | `1.64.0` | 2026-01-12 | Compat-tested (Phase 8) | — |
| `tower-http` | HTTP helpers | `0.7.1` | `MIT` | `1.65` | 2026-08-31 | Compat-tested (Phase 8) | — |
| `iced` | Desktop GUI | `0.14.0` | `MIT` | `1.88` | 2025-12-07 | Planned (Phase 5) | `egui`, `gpui`, `dioxus`, `slint` |
| `tantivy` | Full-text search | `0.27.0` | `MIT` | `1.88` | 2026-10-17 | Deferred (if FTS5 slow) | SQLite FTS5 |
| `criterion` | Benchmarks | `0.8.2` | `Apache-2.0 OR MIT` | `1.86` | 2026-02-04 | Planned dev-dep | `divan` |
| `proptest` | Property tests | `1.12.0` | `MIT OR Apache-2.0` | `1.88` | 2026-10-10 | Planned dev-dep | `quickcheck` |
| `insta` | Snapshot tests | `1.49.0` | `Apache-2.0` | `1.66.0` | 2026-10-03 | Planned dev-dep | Manual asserts |
| `wiremock` | HTTP mocking | `0.6.5` | `MIT/Apache-2.0` | n/a | 2025-08-24 | Planned dev-dep | `mockito`, `httpmock` |
| `loom` | Concurrency tests | `0.7.3` | `MIT` | `1.73` | 2026-11-08 | Optional dev-dep | Stress tests |
| `winfsp` | Win virtual FS | `0.13.3+winfsp-2.1` | `LGPL-3.0-only` | n/a | 2026-12-14 | Isolated (Phase 11) | Dokany |
| `fuser` | Linux FUSE | `0.23.0` | `MIT` | `1.85` | 2026-12-20 | Isolated (Phase 11) | `rfuse3` |

Note: `serde_json`, `toml`, `time`, `url`, `bytes`, `futures`, `criterion`, `insta`, `proptest`, and `wiremock` are intentionally added to `Cargo.toml` `[workspace.dependencies]` in the phase where each crate is first consumed (preventing unused-dependency compiler warnings introduced in Rust 1.100).
