# Contributing to DriveQuilt

Thank you for your interest in contributing to DriveQuilt.

> **Current Phase:** DriveQuilt is in **Phase 0 (Foundation)**. Do not submit production feature pull requests until Phase 1 is explicitly approved.

## Prerequisites

See [docs/engineering/ENVIRONMENT_SETUP.md](docs/engineering/ENVIRONMENT_SETUP.md) for the verified Windows, WSL, Linux, and macOS toolchain setup.

- Rust `1.95+` (MSRV pinned by `apache/opendal` `0.60.0`; current development uses `stable` `1.100.1`)
- `rustfmt` and `clippy`
- On Windows: `x86_64-pc-windows-msvc` recommended with Visual Studio C++ Build Tools and Windows SDK
- Recommended utilities: `cargo-nextest`, `cargo-audit`, `cargo-deny`, `cargo-llvm-cov`

## Quality Gates

Every pull request must pass:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
cargo deny check
```

## Coding & Architecture Rules

1. Read [AGENTS.md](AGENTS.md) and the relevant document under `docs/` before changing code.
2. Keep `drivequilt_core` free of concrete storage SDKs, UI code, databases, and OS credential stores.
3. Never commit secrets, OAuth client secrets, tokens, `.env` files, or private databases.
4. Keep `unsafe_code = "forbid"` intact unless an ADR explicitly approves a narrowly scoped exception.
5. Update relevant documentation and ADRs when architectural behavior changes.
6. Write tests for critical invariants, error paths, and failure recovery.
7. Never suppress warnings or errors to hide defects.

## Git Workflow

See [docs/engineering/GIT_WORKFLOW.md](docs/engineering/GIT_WORKFLOW.md).

- Branch naming: `feat/<topic>`, `fix/<topic>`, `docs/<topic>`, `perf/<topic>`, `sec/<topic>`
- Commit style: Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`, `test:`, `perf:`, `security:`)
- PRs require passing CI checks across Linux, Windows, and macOS.

## Licensing

By submitting a contribution once the repository license is finalized, you agree that your contribution will be licensed under the project's approved open-source license (`MIT OR Apache-2.0` proposed — pending owner confirmation).
