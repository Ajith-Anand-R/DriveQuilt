# Alpha Nexus

**One App. All Your Storage.**

Alpha Nexus is an open-source universal storage manager built in Rust by Alpha Innovations. It connects, organizes, searches, backs up, and transfers files across cloud storage accounts, personal servers (including Alpha Cloud), object storage, network protocols, and physical drives through a single native application.

> **Project Status: Phase 1 Complete (`0.1.0-alpha.1` — Core Storage Engine & CLI; Awaiting Owner Approval for Phase 2)**
>
> Alpha Nexus now provides a working local/in-memory storage engine, unified virtual path router, streaming BLAKE3-verified transfers, reusable provider contract tests, and the `alpha-nexus` CLI. Cloud providers (Google Drive, Alpha Cloud), SQLite indexing, and the native Iced desktop UI are planned for Phases 2–5.

## Core Principles

- **Privacy First:** Local processing with no mandatory hosted service or subscription.
- **Native Performance:** Rust core engine and native GPU-accelerated desktop interface (planned: Iced) with zero Electron, Node.js, or bundled browser runtime.
- **Data Safety Over Speed:** Durable transfer journals, integrity verification, non-destructive cross-provider moves, and recoverable manifests.
- **Extensible Architecture:** Capability-based provider interface powered by Apache OpenDAL so storage backends can be added without redesigning the core.
- **Honest Engineering:** Clear distinction between engineering targets, verified dependencies, planned features, and implemented behavior.

## Workspace Layout (Phase 0 Minimal Scaffold)

```text
alpha_nexus/
├── apps/cli/              # Minimal CLI entry point stub (`alpha-nexus`)
├── crates/
│   ├── nexus_core/        # Domain types, errors, and pooling mode enums
│   ├── nexus_storage/     # Apache OpenDAL storage abstraction boundary
│   └── nexus_testkit/     # Shared test helpers
├── docs/                  # Complete Phase 0 engineering, product, security & ADR docs
├── scripts/               # Verification tooling
├── benchmarks/            # Future Criterion benchmark suite placeholder
└── .github/workflows/     # CI, security auditing, and release provenance templates
```

See [docs/README.md](docs/README.md) for the complete documentation index, [docs/PHASE_0_REPORT.md](docs/PHASE_0_REPORT.md) for the full audit and validation report, and [docs/PHASE_1_EXECUTION_PLAN.md](docs/PHASE_1_EXECUTION_PLAN.md) for the next approved milestone plan.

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
