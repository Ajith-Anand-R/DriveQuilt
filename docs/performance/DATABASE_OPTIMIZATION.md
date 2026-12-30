# Database Optimization (SQLite)

- **WAL Mode (`PRAGMA journal_mode = WAL`):** Allows concurrent UI/search reads while background indexing writes.
- **Synchronous Mode (`PRAGMA synchronous = NORMAL`):** Strong crash safety with far fewer fsync stalls than `FULL` under WAL.
- **Prepared Statements & Batched Transactions:** Commit indexer inserts in batches (e.g., 500–2,000 rows per transaction) — 100x faster than per-row autocommit!
- **Single Writer Task:** Funnel all writes through one dedicated SQLite writer worker to eliminate `SQLITE_BUSY` lock contention.
- **Covering Indexes:** Align folder listing, sorting, duplicate size grouping, and extension filters with composite B-tree indexes.
- **FTS5 Maintenance:** Keep FTS5 synchronized transactionally; run periodic `optimize` only after large bulk imports.
- **Bounded Page Cache & `mmap`:** Tune `cache_size` conservatively (`-16000` = 16 MiB) and benchmark `mmap_size` on 1M rows.
