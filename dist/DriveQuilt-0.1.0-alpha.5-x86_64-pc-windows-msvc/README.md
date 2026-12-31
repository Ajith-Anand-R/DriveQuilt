# DriveQuilt

**One App. All Your Storage.**

DriveQuilt is an alpha-stage storage manager built in Rust by Alpha Innovations. The CLI and native desktop app provide local storage management, indexed search, and queued transfers. Several additional engines exist as workspace crates but are not yet connected to the apps.

> **Project status: `0.1.0-alpha.5`, under product audit.** See [production readiness](docs/audit/PRODUCTION_READINESS.md) for verified behavior and release blockers.
>
> Local storage has automated coverage. Cloud adapters and account setup paths require live verification with controlled accounts before production claims. Pooling, sync, streaming, and encryption crates are present but are not wired into the CLI or desktop app. Historical performance figures in phase reports are not current release measurements.

## Core Principles

- **Privacy First:** Local processing with no mandatory hosted service or subscription.
- **Native Performance:** Rust core engine and Iced desktop interface with zero Electron, Node.js, or bundled browser runtime.
- **Data Safety Over Speed:** Transfer journaling and integrity checks are implemented, with current safety findings and remaining recovery limits tracked in the [data safety review](docs/audit/DATA_SAFETY_REVIEW.md).
- **Extensible Architecture:** Capability-based provider interface powered by Apache OpenDAL and thin REST API adapters where needed so storage backends can be added without redesigning the core.
- **Honest Engineering:** Clear distinction between engineering targets, verified dependencies, planned features, and implemented behavior.

## Workspace Layout

```text
drivequilt/
├── apps/cli/              # `drivequilt` CLI
├── apps/desktop/          # `drivequilt-desktop` native UI
├── crates/
│   ├── drivequilt_core/        # Domain types
│   ├── drivequilt_auth/        # OAuth and OS credential store
│   ├── drivequilt_storage/     # Capability-aware storage providers
│   ├── drivequilt_metadata/    # SQLite metadata and transfer journal
│   ├── drivequilt_search/      # FTS5 search
│   ├── drivequilt_transfer/    # Transfer scheduler
│   ├── drivequilt_pool/        # Pool engine, not app-integrated
│   ├── drivequilt_sync/        # Sync engine, not app-integrated
│   ├── drivequilt_stream/      # Loopback stream, not app-integrated
│   ├── drivequilt_crypto/      # Vault crypto, not app-integrated
│   └── drivequilt_testkit/     # Shared provider test fixtures
├── docs/                  # Complete product, architecture, security, provider, performance, UX & ADR docs
├── scripts/               # Verification tooling
└── .github/workflows/     # CI, security auditing, and release provenance templates
```

See [docs/README.md](docs/README.md) for the documentation index and [the current audit](docs/audit/FINAL_PRODUCT_AUDIT.md) for the implementation map.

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
