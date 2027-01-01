# DriveQuilt

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="apps/desktop/assets/drivequilt-logo-dark.png">
  <img alt="DriveQuilt logo" src="apps/desktop/assets/drivequilt-logo-light.png" width="88">
</picture>

[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/drivequilt/)

**Your local drives, cloud accounts, and personal storage in one workspace.**

DriveQuilt is a fast, lightweight, open source file explorer that unifies your local drives, cloud accounts, and personal storage in one workspace. Built with Rust for developers, homelab enthusiasts, power users, and people who value privacy. It combines browsing with versioned local backup and intelligent storage management tools.

[Download](https://github.com/Ajith-Anand-R/DriveQuilt/releases/latest) · [Screenshots](#screenshots) · [Usage](docs/engineering/CLI_REFERENCE.md) · [Benchmarks](benchmarks/README.md) · [Roadmap](docs/product/PRODUCT_ROADMAP.md) · [Contribute](CONTRIBUTING.md) · [Report a vulnerability](https://github.com/Ajith-Anand-R/DriveQuilt/security/advisories/new)

> **Project status: `0.1.1` experimental public preview.** This is not production-ready backup software. Keep independent copies of important data. See [production readiness](docs/audit/PRODUCTION_READINESS.md) for verified behavior and remaining risks.
>
> Core local storage, immutable content-addressed versioned backups (`BLAKE3`), recovery snapshots, in-process scheduling/watching, and the loopback `rclone` RC engine (`v1.75.2`) are implemented and tested locally. Cloud provider adapters still require live testing with authorized accounts before claiming production readiness.

## Install the preview

Download the archive for your platform from [GitHub Releases](https://github.com/Ajith-Anand-R/DriveQuilt/releases). Verify its `.sha256` file, extract it, then run `drivequilt-desktop` for the GUI or `drivequilt` for the CLI. Windows users can also install the RustyFiles community add-on ZIP after its catalog entry is accepted. These are portable builds; no installer, code signing, or macOS notarization is provided. Linux desktop builds may need GTK, X11 or Wayland, DBus, and fontconfig libraries. On Windows, cloud accounts require an OS credential store; optional `rclone` backends require a separately installed `rclone` executable.

For source builds, install Rust 1.95 or newer and run `cargo build --release --locked -p drivequilt_cli -p drivequilt_desktop`. Do not use destructive sync or move workflows with important data until their provider-specific safety contracts are verified.

## Screenshots

**Interface tour (24 seconds, captured from the app):**

![DriveQuilt interface tour showing dashboard, explorer, storage, backup, and search](docs/media/drivequilt-ui-tour.gif)

![DriveQuilt dashboard](docs/audit/screenshots/redesign_2026_12/dashboard_dark_1280x720.png)

![DriveQuilt dual-pane explorer](docs/audit/screenshots/redesign_2026_12/explorer_dual_pane_dark.png)

![DriveQuilt connected storage](docs/audit/screenshots/redesign_2026_12/storage_dark.png)

See the [desktop screenshot gallery](docs/audit/screenshots/redesign_2026_12/) for explorer, backup, and settings views.

For a first run, extract the portable archive, open the desktop app, and add a local folder from **Connected Storage**. Use `drivequilt --help` for CLI commands. Cloud connections require your own authorized account and remain experimental.

## Known limitations

- Cloud providers have mock coverage, but live account lifecycle, backup, and restore behavior remains unverified across providers.
- Remote conditional-create and source-removal guarantees are incomplete. Managed copy placement remains restricted to providers with verified no-replace writes.
- Tray controls, first install and upgrade, disk-full recovery, and long-running operation testing need broader real-world coverage.
- Portable binaries are unsigned. macOS Gatekeeper and Windows SmartScreen may warn; review the release provenance and checksums before running.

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
│   ├── drivequilt_pool/        # Pool engine
│   ├── drivequilt_sync/        # Sync and backup engine
│   ├── drivequilt_stream/      # Loopback stream
│   ├── drivequilt_crypto/      # Vault crypto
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
cargo check --workspace --all-targets --locked
cargo fmt --check -p drivequilt_cli -p drivequilt_desktop
cargo test --workspace --exclude rf-archive --exclude rf-win-ops
cargo deny check
cargo audit
```

The [CI workflow](.github/workflows/ci.yml) checks formatting, Clippy, documentation, and tests for every first-party crate. The excluded vendored test modules rely on upstream features not included in this workspace.

## Contributing & Governance

- Engineering rules for contributors and AI agents: [AGENTS.md](AGENTS.md)
- Contribution guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Security reporting: [SECURITY.md](SECURITY.md)
- Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Changelog: [CHANGELOG.md](CHANGELOG.md)
