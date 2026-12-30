# Phase 3 Report — Unified Namespace, SQLite WAL & FTS5 Metadata Search

**Project:** Alpha Nexus (`One App. All Your Storage.`)
**Version:** `0.1.0-alpha.3`
**Date:** 2026-12-30
**Status:** **Complete & benchmarked at 10k / 100k / 1M records** — awaiting owner approval for Phase 4 and GitHub push resolution.

---

## 1. Delivered Crates & Features
- **New crate `crates/nexus_metadata/`** (`rusqlite 0.44.0`, `default-features = false, features = ["bundled-full", "cache"]`, zero external DB server):
  - **WAL architecture:** Dedicated single-writer OS thread (`sync_channel(64)`) so Tokio workers never block on SQLite disk I/O + concurrent `SQLITE_OPEN_READ_ONLY` reader connections.
  - **Forward-only versioned migrations (`0001_initial.sql`):** `schema_migrations`, `accounts`, `entries`, `pool_entries` (prep for Phase 6), `index_runs`, `transfer_jobs` (reserved for Phase 4), and external-content FTS5 table `entries_fts` (`tokenize='unicode61 remove_diacritics 2'`) synced atomically via `AFTER INSERT/UPDATE/DELETE` triggers.
  - **Partial unique indexes:** Enforces strict uniqueness handling SQLite's distinct-NULL behavior (`(account_id, native_id) WHERE native_id IS NOT NULL` for Google Drive duplicate filenames + `(account_id, logical_path) WHERE native_id IS NULL` for local/path providers).
  - **Corruption detection & quarantine recovery:** `MetadataDb::open_with_recovery` runs `PRAGMA quick_check(1)` and atomically moves corrupt `.db`/`-wal`/`-shm` files to `.corrupt-<epoch-ms>` before rebuilding cleanly (never silently deletes evidence).
  - **Spacedrive-inspired tiered indexer** *(conceptual reuse of Apache-2.0 post-2026-03-24 Spacedrive — zero code copied)*:
    - `IndexMode::Shallow` (default metadata-only BFS scan).
    - `IndexMode::Content` (full `blake3` for `<= 128 KiB`; fast `blake3-partial` fingerprint over `size_le_u64 || head(64KiB) || tail(64KiB)` via `read_range` for larger files — avoiding multi-GB cloud reads!).
    - `IndexMode::Deep` honestly returns `MetadataError::Unsupported` (reserved for Phase 8 thumbnails/EXIF).
    - Durable `index_runs` checkpointing of progress and pending directory queue; cancellation **never prunes** unvisited rows.
  - **Offline browsing:** `list_accounts()` and `list_children_offline()` serve indexed records even when drives are disconnected or cloud accounts are offline.
- **New crate `crates/nexus_search/`:**
  - Safe structured query parser (`ParsedQuery`): free-text terms, exact `"phrases"`, `ext:`, `account:`, `kind:`, `size:` (`>`, `>=`, `<`, `<=`, `=`, binary KiB/MiB/GiB/TiB & decimal KB/MB/GB/TB), `offline:`, `trashed:`. Escapes FTS5 punctuation cleanly so malformed user queries never crash.
  - Paginated flat-memory `SearchEngine` (`LIMIT <= 100`, `has_more` via `LIMIT + 1`).
  - **Bounded BM25 ranking optimization (`RANK_CANDIDATE_WINDOW = 2_000`)** delivering **12×–24× faster** 1M-row broad queries with zero extra dependencies.
- **Extended `apps/cli/`:**
  - Global `--db <PATH>` option (defaults to `ALPHA_NEXUS_DB` or OS data dir `metadata.db`).
  - `alpha-nexus index [virtual_path] [--mode shallow|content] [--batch-size N] [--no-prune]`
  - `alpha-nexus search <query> [--limit N] [--offset N]` (uses fast open without 1.3s `quick_check`, auto-recovers on corruption)
  - `alpha-nexus stats` (schema version, account/offline counts, entry counts, duplicate-size candidate groups, DB/WAL/SHM disk usage).

## 2. Git Object Format Investigation & Verified Backup
- **Root cause confirmed via `GIT_TRACE_PACKET=1 git ls-remote origin`:**
  - Local repository (`c:\Users\ajith\Desktop\Alpha Nexus`): **`sha1`** (`HEAD` = `22ec2466e0b02c5d106c5d9f598911b08c1bb98f` before Phase 3 commits).
  - Remote `origin` (`https://github.com/Ajith-Anand-R/Alpha-Nexus.git`): **`object-format=sha256`** with **`unborn HEAD`** (0 commits — completely empty).
  - Duplicate typo remote `remote.orgin` also exists in `.git/config` pointing to the same URL (untouched pending approval).
- **Verified full backup bundle created BEFORE any migration attempt:**
  - `C:\Users\ajith\Desktop\Alpha Nexus-backups\alpha-nexus-sha1-20261230-211019.bundle` (`312,491` bytes).
  - `git bundle verify`: `is okay`, `records a complete history`, contains `refs/heads/main` and `HEAD`, `sha1`.
- **Dry-run lossless migration verified in an isolated temp directory (active repo untouched!):**
  - `git fast-export --all` → `git init --bare --object-format=sha256` → `git fast-import`
  - Result: **`COMMITS_SRC=15 COMMITS_DST=15 SUBJECTS_EXACT_MATCH=True FSCK_EXIT=0`**, resulting SHA-256 `HEAD` = `ae5f23584dadaea9def3b5685a018609a92b6d383231e2bbe37f6393cbff1ad2`.
- **Active working repository was intentionally left on `sha1`** (no destructive in-place rewrite, no unauthorized push). Owner options:
  - **Option A (Recommended):** Recreate the empty GitHub repo using default **SHA-1** and push `main` directly.
  - **Option B:** Confirm switching the local repo to **SHA-256** using the verified `fast-export`/`fast-import` migration (re-exporting current `HEAD` including Phase 3 commits) from the verified backup.

## 3. Scale Benchmarks (10,000 / 100,000 / 1,000,000 Records)
Full tables and before/after tuning analysis: [PHASE_3_BENCHMARKS.md](performance/PHASE_3_BENCHMARKS.md).
- **1M ingest:** `45.700 s` (`21,882 rows/s`), **`394.83 MiB` DB**, WAL `0` after truncate, Peak RSS `86.51 MiB`.
- **1M startup:** **`12.56 ms`** fast open (`1,346.33 ms` with full `PRAGMA quick_check(1)`).
- **1M query Peak RSS:** **`76.97 MiB`**.
- **1M search p95 latencies (ALL `< 100 ms`!):**
  - Selective 1-hit / 10-hit: **`0.309 ms` / `0.573 ms`**
  - Structured B-tree (`ext:mp4 size:>100MB`): **`0.199 ms`**
  - Zero-hit FTS5: **`0.085 ms`**
  - Broad 100k-match (`annual`, `annual report`, `budget ext:xlsx`, `report account:personal size:>1MB`, `offline:true backup`): **`10.74 ms – 23.11 ms`** (up to **24.1× faster** than pre-tuning `225–285 ms`).
- **Decision confirmed:** **SQLite + FTS5 stays; Tantivy is NOT needed.**

## 4. Verification Gates (`stable-x86_64-pc-windows-msvc`, `rustc 1.100.1`)
- `cargo fmt --all -- --check`: **exit `0`** (re-verified before final commit)
- `cargo clippy --workspace --all-targets -- -D warnings`: **exit `0`**
- `cargo nextest run --workspace`: **exit `0`** (**38 passed, 0 skipped**)
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: **exit `0`**
- `cargo deny check`: **exit `0`** (all `rusqlite` deps MIT/permissive compatible)
- `cargo audit`: **exit `0`** (**0 vulnerabilities** across `388` crates; same 3 Linux-only transitive `zbus` unmaintained warnings from `keyring 4.2.0`)
- `cargo build --release --workspace --examples`: **exit `0`** (`alpha-nexus.exe` = `8,416,768` bytes / `8.03 MiB`)
- **Zero `unsafe` Rust** (`unsafe_code = "forbid"`).

## 5. Known Limitations & Remaining Work
- `IndexMode::Deep` (thumbnails/EXIF) deferred to Phase 8.
- Stale entry pruning runs only on full root scans (`prune_stale = true` and `start_path == ""`).
- Resuming mid-scan directly from `index_runs.cursor_json` is persisted in DB for audit/recovery; automatic resume UX will connect cleanly with the Phase 4 durable scheduler.
- Writer SQLite cache (`64 MiB`) pushes 1M-ingest Peak RSS to `86.51 MiB` (query Peak RSS is `76.97 MiB`). Tuning cache to `32 MiB` is trivial if lower peak ingest RAM is preferred.
- Live Google Drive / Alpha Cloud manual verification still pending owner credentials.

## 6. Phase 4 Readiness
**READY** — `transfer_jobs` schema is already migrated in `0001_initial.sql`, and the single-writer WAL SQLite actor provides atomic transactional storage for Phase 4's persistent transfer queue and crash recovery. See [PHASE_4_EXECUTION_PLAN.md](PHASE_4_EXECUTION_PLAN.md).
