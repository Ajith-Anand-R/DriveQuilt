# Phase 1 Execution Plan — Core Storage Engine & CLI

> **Status:** Planned — **DO NOT START until the project owner explicitly approves Phase 0 completion.**

## Objective
Build the minimal, rock-solid core storage engine (`drivequilt_core` + `drivequilt_storage`), shared provider contract suite (`drivequilt_testkit`), and developer CLI (`drivequilt`) supporting `memory` and `local_fs` backends with strict safety guarantees and zero cloud/GUI dependencies.

## Prerequisites / Entry Criteria
- Project owner explicitly approves Phase 0 (`docs/PHASE_0_REPORT.md`).
- Project owner confirms target license (`MIT OR Apache-2.0` recommended) or keeps `publish = false` during Phase 1.

## Ordered Implementation Steps

### Step 1: Pure Domain Foundation (`crates/drivequilt_core`)
1. Add `uuid` (`1.30.0`, `v4`, `v7`, `serde`) and `time` (`0.3.55`, `serde`) back to workspace dependencies as they become actively used.
2. Implement strong newtypes: `AccountId`, `PoolId`, `VirtualPath`.
3. Implement `VirtualPath` parser/validator rejecting:
   - Empty segments, `.`, `..`, `\`, NUL bytes, control chars (`0x00..=0x1F`)
   - Reserved Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`9`, `LPT1`–`9`) on materialization
   - Trailing dots/spaces on Windows targets
4. Implement `ProviderCapabilities`, `ProviderKind`, `ProviderEntry`, `EntryKind`, `Checksum`, `QuotaInfo` (with `is_shared: bool`), and typed `DriveQuiltError` variants (`thiserror`).
5. Write unit tests + `proptest` property tests covering hostile paths, Unicode, and checked byte arithmetic.

### Step 2: Storage Abstraction & Contract Tests (`crates/drivequilt_storage`, `crates/drivequilt_testkit`)
1. Define the capability-aware `StorageProvider` trait wrapping `opendal::Operator` (`0.60.0`) using `async-trait`.
2. Implement dynamic capability probing from `op.info().capability()` mapped to `ProviderCapabilities`.
3. Implement `MemoryProvider` (`services-memory`) for fast deterministic tests.
4. Implement `LocalFsProvider` (`services-fs`) with:
   - Root containment checks and symlink-escape protection (refuse outside-root symlinks by default)
   - Safe atomic writes (sibling `.part` -> flush -> verify -> rename)
   - Honest OS volume free/total quota probing
5. Build the reusable `drivequilt_testkit` provider contract suite (read, write, empty file, multi-chunk stream, range read, list, delete, missing-path `NotFound`, Unicode filenames, cancellation, unsupported error mapping).
6. Run contract suite against both `MemoryProvider` and `LocalFsProvider` (including symlink-escape tests on temp dirs).

### Step 3: Minimal Developer CLI (`apps/cli`)
1. Add `anyhow`, `serde_json`, `tokio`, and `drivequilt_core` back into `apps/cli`.
2. Implement minimal local-only commands:
   - `drivequilt ls <path> [--json]`
   - `drivequilt stat <path> [--json]`
   - `drivequilt cp <src> <dst> [--dry-run] [--overwrite]`
   - `drivequilt mv <src> <dst> [--dry-run]` (verify dst before src delete!)
   - `drivequilt rm <path> [--dry-run] --yes`
   - `drivequilt health <path> [--json]`
3. Keep `stdout` strictly for command output / JSON; send `tracing` logs to `stderr`.
4. Add CLI integration tests using `tempfile`.

### Step 4: Verification & Phase 1 Gate
1. Run `cargo fmt --all -- --check`
2. Run `cargo clippy --workspace --all-targets -- -D warnings`
3. Run `cargo test --workspace` (and `cargo nextest run`)
4. Run `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
5. Run `cargo deny check` and `cargo audit`
6. Run `scripts/verify_doc_links.ps1`
7. Record Phase 1 benchmark baseline for `VirtualPath` parsing (`criterion`).

## Explicitly Excluded from Phase 1
- Real Google Drive / OneDrive / Dropbox / Alpha Cloud authentication or network calls
- OS credential vault integration (`keyring` — Phase 2)
- SQLite metadata database & FTS5 search (Phase 3)
- Persistent background transfer queue (Phase 4)
- Native Iced desktop GUI (Phase 5)
- Smart storage pooling / replication / encryption / virtual drive mounting
