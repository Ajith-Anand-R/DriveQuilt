# ADR-0004: SQLite (`rusqlite` bundled-full) for Metadata

- **Status:** **Accepted & Finalized (Project Owner Confirmed 2026-12-30; compile-verified in Phase 0 `compat_core`)**
- **Context:** Local offline catalog, transfer journal, sync baselines, and pool mappings require decades-proven crash recovery, atomic multi-table transactions, fast indexed queries over 1M+ rows, built-in full-text search, and zero external DLL/server setup on Windows, Linux, and macOS.
- **Alternatives Considered & Rejected:**
  - `Redb` / `Fjall`: Pure-Rust embedded KV stores, but lack SQL relational queries, mature FTS5 search, and SQLite's decades of crash-recovery hardening.
  - `Turso` (libSQL/Turso ecosystem): Younger deployment/ecosystem maturity compared to upstream bundled SQLite for local desktop data safety.
  - `sled`: Less mature consistency/maintenance guarantees.
  - `sqlx`: Heavier async abstraction unnecessary for a single-writer local embedded DB.
  - JSON/TOML flat files: Fails at 1M rows and atomic crash recovery.
- **Selected Approach:** **SQLite** via `rusqlite 0.44.0` (`MIT`) with **`bundled-full`** (Public Domain SQLite C amalgamation + FTS5), **WAL** journal mode, dedicated writer worker, no database server, and optional **`moka`** in-memory cache **only if justified** by profiling.
- **Tradeoffs:** SQLite is written in C rather than Rust and introduces C compilation (`cc` crate) during builds (verified clean on Windows MSVC). This compromise is explicitly accepted rather than sacrificing proven data reliability for a pure-Rust dependency tree.
- **Consequences:** Single-file ACID DB combining metadata, storage mappings, FTS5 search, and transfer journals in atomic transactions; zero runtime DLL dependencies.
- **Reconsider If:** Measured benchmarks reveal a genuine bottleneck (write concurrency or multi-process contention) that cannot be solved via SQLite indexing, batching, WAL tuning, or optional caching.
