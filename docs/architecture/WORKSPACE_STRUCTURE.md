# Workspace Structure

## Strategy: Minimal Now, Modular Later

DriveQuilt uses a Cargo workspace with a **target architecture** of focused crates, while avoiding empty placeholder crates during early phases.

## Phase 0 / Phase 1 Active Members

```text
drivequilt/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── rustfmt.toml
├── clippy.toml
├── deny.toml
├── apps/
│   └── cli/                  # `drivequilt_cli` -> binary `drivequilt`
├── crates/
│   ├── drivequilt_core/           # Pure domain models, errors, paths, pooling enums
│   ├── drivequilt_storage/        # OpenDAL facade, capability probing, adapters
│   └── drivequilt_testkit/        # Shared temp dirs, mocks, contract test suites
├── experiments/
│   └── compat_core/          # Excluded from main workspace; dependency validation probe
├── scripts/
│   └── verify_doc_links.ps1  # Internal markdown link checker
├── benchmarks/               # Criterion benchmark suite home
├── docs/                     # Complete Phase 0 documentation
└── .github/workflows/        # CI, security, release provenance templates
```

## Planned Crate Introduction Schedule

| Crate / App | Introduced In | Responsibility | Rationale for Separate Crate |
| --- | --- | --- | --- |
| `crates/drivequilt_auth` | Phase 2 | OAuth2+PKCE flows, token lifecycle, OS keyring integration | Isolates security-sensitive credential handling |
| `crates/drivequilt_config` | Phase 2 | Config schema, atomic saves, secret-free export/import | Shared across CLI, desktop, and tests |
| `crates/drivequilt_metadata` | Phase 3 | SQLite WAL DB, versioned migrations, entry/account repos | Isolates `rusqlite` native C compilation |
| `crates/drivequilt_search` | Phase 3 | FTS5 query engine (optional Tantivy behind trait if needed) | Allows benchmarking/swapping search backends |
| `crates/drivequilt_transfer` | Phase 4 | Streaming pipeline, durable journal, scheduler, retries | High reliability & fault-injection test boundary |
| `apps/desktop` | Phase 5 | Native Iced desktop GUI | Keeps heavy GPU/windowing deps out of CLI/core |
| `crates/drivequilt_pool` | Phase 6 | Namespace/Pool/Protection router & duplicate planner | Pure policy logic easy to property-test |
| `crates/drivequilt_sync` | Phase 7 | Backup schedules, snapshot diffs, conflict resolution | Decouples daemon/sync state machines |
| `crates/drivequilt_stream` | Phase 8 | Loopback Axum HTTP server w/ range requests | Keeps HTTP server deps out of CLI-only builds |
| `crates/drivequilt_crypto` | Phase 9 | `XChaCha20-Poly1305`, `Argon2id`, encrypted manifests | Strict cryptographic audit boundary |
| `crates/drivequilt_telemetry` | Phase 9 | Redacted tracing setup & opt-in local diagnostics | Centralizes log scrubbing guarantees |
| `crates/drivequilt_mount` | Phase 11 | Optional WinFsp (`LGPL-3.0-only`) / FUSE (`MIT`) adapters | Protects core license & avoids mandatory drivers |

## Dependency Rule

Arrows flow strictly downward; no cycles permitted. Workspace Cargo features stay minimal by default so CLI builds never pay compile time or binary size for unused GUI or mount dependencies.
