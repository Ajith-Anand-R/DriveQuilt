# Changelog

All notable changes to Alpha Nexus will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project intends to adhere to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) starting at `0.1.0`.

## [Unreleased]

### Phase 1 — Core Storage Engine & CLI (2026-12-30)

- Finalized approved dual **`MIT OR Apache-2.0`** license (`LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`).
- Implemented `nexus_core`: strongly typed IDs (`ProviderId`, `AccountId`, `FileId`, `DirId`), validated `VirtualPath` and `ProviderPath` with Windows reserved-name and traversal protection, metadata/capability/quota/health types, structured `NexusError` taxonomy, and transfer options.
- Implemented `nexus_storage`: capability-based `StorageProvider` / `StorageWriter` traits, Apache `OpenDAL 0.60.0` adapters (`LocalFsProvider` with atomic staging + symlink-escape guard, `MemoryProvider` with prefix-based virtual dirs), thread-safe `StorageRegistry`, bounded-memory streaming transfer engine with BLAKE3 verification and cancellation, and secret-free TOML config store.
- Implemented `nexus_testkit`: reusable single-provider and cross-provider contract suites plus `FaultInjectingProvider`.
- Implemented `alpha-nexus` CLI (`version`, `provider add-local/list/remove/info`, `ls`, `stat`, `mkdir`, `upload`, `download`, `copy`, `rename`, `delete --yes`, `doctor`) with `--json`, `--config`, exit codes, and `stderr` progress reporting.
- Added compiled-binary CLI integration tests, property tests (`proptest`), and Criterion benchmark suite (`storage_bench`).
- Added `docs/PHASE_1_REPORT.md`, `docs/PHASE_2_EXECUTION_PLAN.md`, `docs/engineering/CLI_REFERENCE.md`, and `docs/performance/PHASE_1_BENCHMARKS.md`.

### Phase 0 — Foundation & Architecture (2026-12-30)

- Initialized Git repository on `main` (local only; no remote configured or pushed).
- Audited Windows and WSL Ubuntu 24.04 development environments and Cargo utilities.
- Verified live `crates.io` metadata, licenses, MSRVs, and upstream compatibility for candidate dependencies.
- Verified upstream Rustyard `CONTRIBUTING.md` manifest schema and Verified Build requirements (`actions/attest-build-provenance`).
- Scaffolded minimal Cargo workspace (`nexus_core`, `nexus_storage`, `nexus_testkit`, `apps/cli`) with Rust 2024 edition and MSRV `1.95`.
- Configured `rustfmt.toml`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `.editorconfig`, `.gitignore`, and GitHub Actions workflow definitions (CI, Security, Release template).
- Authored complete product, architecture, engineering, security, provider, performance, design, testing, release, and ADR documentation under `docs/`.
- Created `AGENTS.md`, `docs/PHASE_0_REPORT.md`, and `docs/PHASE_1_EXECUTION_PLAN.md`.
- No product features, GUI screens, real-account OAuth flows, or cloud resources were implemented or created.
