# Phase 4 Report — Persistent Transfer Engine & Durable Job Scheduler

**Project:** DriveQuilt (`One App. All Your Storage.`)
**Version:** `0.1.0-alpha.4`
**Date:** 2026-12-30
**Status:** **Complete & verified** — Phase 3 (SQLite metadata + FTS5 search) and Phase 4 (persistent transfer manager) are both complete. Awaiting owner approval for Phase 5 (`Iced` desktop UI) and push authorization.

---

## 1. Open-Source Engine Reuse (Zero Unnecessary Reinvention)
- **Existing SQLite WAL journal (`drivequilt_metadata`):** Reused the already-migrated `transfer_jobs` table (`0001_initial.sql`) on our dedicated single-writer OS thread — zero external brokers (no Redis/RabbitMQ/duplicate SQLite driver).
- **[`backon 1.7.1`](https://github.com/Xuanwo/backon) (`Apache-2.0`, maintained by Apache OpenDAL's author Xuanwo):** Reused `ExponentialBuilder` with jitter for exponential retry backoff (`default-features = false, features = ["std", "tokio-sleep"]`).
- **[`indicatif 0.18.6`](https://github.com/console-rs/indicatif) (`MIT`):** Reused for live CLI progress bar / transfer speed / state display on `stderr` (automatically silenced under `--json`).
- **Existing `drivequilt_storage` engine:** Reused `copy_between_providers`, `upload_local_file`, `download_to_local_file`, `StorageRegistry`, `BLAKE3` verification, and `CancellationToken`.

## 2. Delivered Components
- **Extended `crates/drivequilt_metadata/`:**
  - Typed `TransferOpKind`, `TransferJobState`, and `TransferJobRecord`.
  - New `src/transfers.rs` module + `MetadataDb` atomic CRUD:
    - `enqueue_transfer_job`
    - `claim_next_transfer_job` (atomic `queued` → `running`, respecting `next_retry_at`)
    - `update_transfer_job`
    - `recover_interrupted_jobs` (startup crash recovery)
    - `control_transfer_job` (`pause`, `resume`, `cancel`, `retry`)
    - `clear_finished_transfer_jobs`
    - `get_transfer_job` / `list_transfer_jobs`
  - Refactored `dispatch_writer_cmd` + `dispatch_transfer_cmd` cleanly to satisfy `clippy::too_many_lines`.
- **New crate `crates/drivequilt_transfer/`:**
  - `TransferEngine` & `TransferEngineConfig` (`max_concurrent`, `per_provider_limit`, `max_retries`, `buffer_size`, `verify_blake3`, `base_retry_ms`, `max_retry_ms`).
  - Bounded global + sorted/deduplicated per-provider `tokio::sync::Semaphore` worker pool (deadlock-free lock order).
  - **Strict non-destructive cross-provider `move` invariant:**
    1. Stream copy source → destination.
    2. Compute & verify `BLAKE3` digest on destination (`verify_blake3` forced `true` for `move`).
    3. Persist `state = verifying` + `expected_hash` durably to SQLite.
    4. **Only after verified digest is committed**, delete source file.
    5. Any interruption, write failure, or checksum mismatch **preserves the source file**.
  - Startup crash recovery sweeps `running`/`verifying` jobs back to `queued` (incrementing `retry_count`) or `failed` once `max_retries` is exceeded.
  - `compute_backoff_ms` via `backon::ExponentialBuilder`.
- **Extended `apps/cli/` (`src/transfer_cmds.rs`, `src/main.rs`):**
  - `drivequilt move <src> <dst> [--overwrite | --skip] [--buffer-size N]`
  - `drivequilt transfer list [--state <STATE>] [--limit N]`
  - `drivequilt transfer enqueue <copy|move> <src> <dst> [--overwrite | --skip]`
  - `drivequilt transfer run [--concurrency N] [--per-provider N] [--max-retries N] [--buffer-size N]`
  - `drivequilt transfer pause|resume|cancel|retry <id>`
  - `drivequilt transfer clear`

## 3. Verification Results (`stable-x86_64-pc-windows-msvc`, `rustc 1.100.1`)
- `cargo fmt --all -- --check`: **exit `0`**
- `cargo check --workspace --all-targets`: **exit `0`**
- `cargo clippy --workspace --all-targets -- -D warnings`: **exit `0`**
- `cargo nextest run --workspace`: **exit `0`** (**43 passed, 0 failed, 0 skipped**)
  - New Phase 4 integration tests:
    - `crash_recovery_requeues_or_fails_interrupted_jobs_safely`
    - `verified_cross_provider_move_persists_hash_and_deletes_source`
    - `failed_move_preserves_source_and_exhausts_backon_retries`
    - `control_transitions_pause_resume_cancel_retry_clear`
    - `cli_durable_move_and_transfer_queue_workflow`
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: **exit `0`**
- `cargo deny check`: **exit `0`** (`backon`: `Apache-2.0`, `indicatif`: `MIT`)
- `cargo audit`: **exit `0`** (**0 vulnerabilities** across `395` crates; same 3 Linux-only transitive `zbus` unmaintained warnings via `keyring 4.2.0`)
- `cargo build --release --bin drivequilt`: **exit `0`**
  - `drivequilt.exe`: **`10,753,536` bytes (`10.26 MiB`, stripped)** — only `+0.32 MiB` over `0.1.0-alpha.3` (`9.94 MiB`)
  - `drivequilt 0.1.0-alpha.4 (Rust 2024, windows/x86_64)`
- **Zero `unsafe` Rust** (`unsafe_code = "forbid"`).

## 4. Known Limitations & Remaining Work
- `transfer_jobs.resume_token` column is reserved for provider-native resumable upload sessions (Google Drive resumable session support remains a future enhancement).
- Running `transfer run` executes until the queue drains; a long-lived background daemon / IPC service is reserved for the Phase 5 `Iced` desktop app.
- Live Google Drive / Alpha Cloud tests remain pending owner-provided credentials.

## 5. Phase 5 Readiness
**READY** — Both Phase 3 (SQLite WAL + FTS5 metadata & search, 1M-row verified) and Phase 4 (durable transfer manager + safe `move`) are complete and clean. See [PHASE_5_EXECUTION_PLAN.md](PHASE_5_EXECUTION_PLAN.md).
