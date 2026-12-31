# DriveQuilt

**One App. All Your Storage.**

DriveQuilt is an independent native Rust storage protection application and universal file explorer by Alpha Innovations, with an additional **RustyFiles community add-on** distribution channel.

> **Project status: `0.1.0-alpha.5` (Release Candidate — NOT yet cleared for public production release).** See [production readiness](docs/audit/PRODUCTION_READINESS.md) for verified behavior, real measurements, and external release gates.
>
> Core local storage, immutable content-addressed versioned backups (`BLAKE3`), recovery snapshots, in-process scheduling/watching, and the loopback `rclone` RC engine (`v1.75.2`) are implemented and tested locally. Cloud provider adapters still require live testing with authorized accounts before claiming production readiness.

## Key Capabilities

- **Immutable Versioned Backup & Recovery (`drivequilt_sync`):** Content-addressed `BLAKE3` version blobs under `<archive_prefix>/versions/<shard>/<blake3>` guarantee previous file versions stay independently recoverable across edits, overwrites, and local deletes. Includes automatic deduplication, deep bit-rot verification, retention pruning (always retains ≥ 1 snapshot), safe `rename`/`skip`/`overwrite` restore, and path-traversal protection.
- **Dedicated Protection Launch Mode (`--mode protection`):** Native Iced dashboard featuring a **60-second Quick Protect wizard**, protection KPIs, pause/resume control, live `sd-fs-watcher` forwarding, overdue schedule recovery, destination/external-drive reconnection status, immutable snapshots, verify, and restore controls.
- **Lightweight Renderer & Optional System Tray:** Uses `tiny-skia` by default (`--features gpu` opts into `wgpu`) for low idle RAM/CPU footprint (`~48–53 MiB` working set). Opt-in **Windows system tray icon** (`Settings` → keep scheduled backups running when closing the window) supports pause/resume, status inspection, reopen, and clean full exit.
- **Supervised Loopback `rclone` Engine (`ADR-0010`):** Pure safe Rust (`unsafe_code = "forbid"`) RC bridge over authenticated `127.0.0.1` with `--config NUL|/dev/null` (zero plaintext token files on disk), OS keyring secret injection, and **graphical account onboarding & Reconnect modals** inside **Storage** (plus CLI `provider add-rclone`, `rclone status`, `rclone backends`).
- **RustyFiles Community Add-on Compatibility:** Live `look.json` v1 appearance follower, profile-scoped single-instance lock & activation forwarding, idempotent `--uninstall` teardown, and top-level `drivequilt.exe` release ZIP packaging (`scripts/package_addon.ps1`, optional `-IncludeRclone` sidecar bundle).
- **Live Source-Run Development (No Installer):** Run `cargo watch -x "run -p drivequilt_desktop"` or `powershell -ExecutionPolicy Bypass -File scripts/dev_watch.ps1 [-Protection] [-Release]`.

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
