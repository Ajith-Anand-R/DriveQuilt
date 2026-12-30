# Phase 4 Execution Plan — Persistent Transfer Engine & Durable Job Scheduler

> **Status:** Planned — **DO NOT START until project owner approves Phase 3 completion.**

## Scope & Reuse
- Reuse the **already-migrated `transfer_jobs` table** inside `crates/drivequilt_metadata` (zero external Redis/brokers).
- Reuse `indicatif` (`MIT`) for rich terminal progress bars if justified for interactive CLI UX.
- Reuse existing `copy_between_providers`, `upload_local_file`, `download_to_local_file`, BLAKE3 verification, and `NetworkPolicy` from `drivequilt_storage`.

## Ordered Implementation Steps
1. **Create `crates/drivequilt_transfer`:**
   - Durable `TransferQueue` backed by `MetadataDb` atomic state transitions (`queued` → `running` → `verifying` → `completed` / `paused` / `failed` / `cancelled`).
   - Configurable bounded concurrency worker pool (global + per-provider semaphore limits).
   - Crash recovery on startup: automatically requeues or marks interrupted `running` jobs for safe retry/inspection.
   - Safe cross-provider `move`: strictly `copy` → verify BLAKE3 checksum → persist verified state → `delete` source!
   - Exponential backoff retry scheduling using `next_retry_at` in SQLite.
2. **CLI Extensions:**
   - `drivequilt transfer list / enqueue / pause / resume / cancel / retry / clear`
   - Enable `drivequilt move <src> <dst>` backed by the durable journal.
3. **Tests:**
   - Simulated crash mid-copy (source strictly preserved, destination cleaned/retried).
   - Concurrent multi-provider queue backpressure & cancellation.
   - Idempotent retry & checksum mismatch rejection.

## Explicitly Excluded from Phase 4
- Native Iced desktop GUI (Phase 5)
- Intelligent storage pooling / Rclone union policies (Phase 6)
- Automated backup & filesystem watcher sync (Phase 7)
