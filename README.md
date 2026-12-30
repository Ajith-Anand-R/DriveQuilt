# DriveQuilt

**One App. All Your Storage.**

DriveQuilt is an open-source universal storage manager built in Rust by Alpha Innovations. It connects, organizes, searches, backs up, and transfers files across cloud storage accounts, personal servers (including Alpha Cloud), object storage, network protocols, and physical drives through a single native application.

> **Project Status: Phase 4 Complete (`0.1.0-alpha.4` — SQLite FTS5 Search & Persistent Transfer Manager; Awaiting Owner Approval for Phase 5)**
>
> DriveQuilt now provides a working local, in-memory, Google Drive v3 (BYO Desktop OAuth2 PKCE + OS keyring), WebDAV, and Alpha Cloud v7.0 (`/dav/`) storage engine, SQLite WAL + FTS5 metadata indexing/search (benchmarked up to **1,000,000 records** at **`10.7–23.1 ms` p95** broad / **`0.3 ms` p95** selective), a persistent SQLite-backed transfer queue with `backon` jittered exponential retries, crash recovery, and verified non-destructive cross-provider `move`, plus the `drivequilt` CLI (`indicatif` progress bars). The native Iced desktop UI is planned for Phase 5.

## Core Principles

- **Privacy First:** Local processing with no mandatory hosted service or subscription.
- **Native Performance:** Rust core engine and native GPU-accelerated desktop interface (planned: Iced) with zero Electron, Node.js, or bundled browser runtime.
- **Data Safety Over Speed:** Durable transfer journals, integrity verification, non-destructive cross-provider moves, and recoverable manifests.
- **Extensible Architecture:** Capability-based provider interface powered by Apache OpenDAL and thin REST API adapters where needed so storage backends can be added without redesigning the core.
- **Honest Engineering:** Clear distinction between engineering targets, verified dependencies, planned features, and implemented behavior.

## Workspace Layout (`0.1.0-alpha.2`)

```text
drivequilt/
├── apps/cli/              # `drivequilt` CLI (auth, local, Google Drive, WebDAV/Alpha Cloud, transfers, doctor)
├── crates/
│   ├── drivequilt_core/        # Domain types, virtual paths, quota/health metadata, and error taxonomy
│   ├── drivequilt_auth/        # OAuth2 PKCE (S256) loopback flow, TokenManager, OS keyring vault, secret prompting
│   ├── drivequilt_storage/     # StorageProvider trait, OpenDAL adapters (local/memory/WebDAV), Drive v3, network policy, TOML v2 config
│   └── drivequilt_testkit/     # Shared provider contract suites & fault-injecting test doubles
├── docs/                  # Complete product, architecture, security, provider, performance, UX & ADR docs
├── scripts/               # Verification tooling
└── .github/workflows/     # CI, security auditing, and release provenance templates
```

See [docs/README.md](docs/README.md) for the complete documentation index, [docs/PHASE_2_REPORT.md](docs/PHASE_2_REPORT.md) for the Phase 2 report and live-verification steps, and [docs/PHASE_3_EXECUTION_PLAN.md](docs/PHASE_3_EXECUTION_PLAN.md) for the next planned milestone.

## License

Dual-licensed under **`MIT OR Apache-2.0`**, at your option. See [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [docs/decisions/ADR_0009_LICENSE_SELECTION.md](docs/decisions/ADR_0009_LICENSE_SELECTION.md).

## Quick Verification

```bash
cargo check --workspace --all-targets
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Contributing & Governance

- Engineering rules for contributors and AI agents: [AGENTS.md](AGENTS.md)
- Contribution guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Security reporting: [SECURITY.md](SECURITY.md)
- Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Changelog: [CHANGELOG.md](CHANGELOG.md)
