# Phase 3 Execution Plan — Unified Namespace, SQLite Metadata & FTS5 Search

> **Status:** Planned — **DO NOT START until project owner approves Phase 2 completion.**

## Finalized Architecture (Owner Confirmed)
- **Database:** SQLite via `rusqlite 0.44.0` (`bundled-full`), **WAL** journal mode, dedicated single-writer worker thread.
- **Search:** **SQLite FTS5** inside the same atomic SQLite database (no Tantivy unless measured 1M-row benchmarks reveal a genuine bottleneck).
- **Caching:** Optional `moka` only if profiling justifies it.
- **Reuse Strategy:** Follow [OPEN_SOURCE_REUSE_PLAN.md](engineering/OPEN_SOURCE_REUSE_PLAN.md) (reuse Apache-2.0 post-`2026-03-24` Spacedrive indexing/content-identity *concepts* only, OpenDAL `services-*`/`layers-*`, and Rclone union policies in Phase 6 — zero copyleft code or foreign runtimes).

## Ordered Implementation Steps
1. **Create `crates/drivequilt_metadata`:**
   - Schema migrations table (`schema_migrations`), forward-only SQL migrations (`0001_initial.sql`).
   - Tables: `accounts`, `entries` (partial unique indexes handling nullable Google Drive `native_id`!), `pool_entries` (prep for Phase 6), `entries_fts` (`USING fts5`).
   - Dedicated SQLite writer actor + read-only connection pool so searches never block behind indexing writes.
   - Startup `PRAGMA quick_check` on unclean shutdown & safe quarantine/rebuild flow.
2. **Indexer Service:**
   - Incremental directory indexer walking any `StorageProvider` (`local_fs`, `gdrive`, `webdav`, `memory`) into batched transactions (500–2,000 rows per commit).
   - Offline browsing preserved when removable drives disconnect or cloud providers go offline.
3. **Create `crates/drivequilt_search`:**
   - Structured query parser (`terms`, `ext:`, `account:`, `size:`, `offline:`) backed by SQLite FTS5 + B-tree indexes.
   - Paginated results (`LIMIT 100`) keeping memory flat regardless of hit count.
4. **CLI Extensions:**
   - `drivequilt index [virtual_path]`, `drivequilt search <query>`, `drivequilt stats`.
5. **Benchmarks (1M Synthetic Records):**
   - Measure ingest throughput, DB disk size, and p50/p95/p99 search latency against `< 100 ms` p95 target.
   - Verify whether SQLite FTS5 satisfies all targets before considering any alternative.

## Explicitly Excluded from Phase 3
- Persistent background transfer queue & crash recovery (Phase 4)
- Native Iced desktop GUI (Phase 5)
- Intelligent storage pooling / duplicate deletion UI (Phase 6)
