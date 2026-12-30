# ADR-0005: SQLite FTS5 Finalized (Tantivy Only If Bottleneck Proven)

- **Status:** **Accepted & Finalized (Project Owner Confirmed 2026-12-30)**
- **Context:** Global filename search must target `< 100 ms` across 1M+ indexed metadata records while keeping engineering complexity, disk footprint, and idle RAM minimal.
- **Alternatives:** Introducing `tantivy 0.27.0` immediately (extra index directory, sync/consistency complexity, higher idle memory/binary size), raw SQL `LIKE` scans (too slow at 1M rows).
- **Selected Approach:** **SQLite FTS5** (`bundled-full`) finalized as the production search engine inside the same atomic SQLite WAL database. Keep query callers decoupled behind a clean module boundary.
- **Tradeoffs:** Slightly simpler ranking/fuzzy capabilities than Tantivy initially.
- **Consequences:** Zero dual-index drift, atomic consistency between metadata/mappings/search/journals, smaller binary, lower RAM, and far lower maintenance burden.
- **Reconsider If:** Measured benchmarks on representative 1M+ datasets reveal a genuine FTS5 performance or relevance bottleneck that cannot be resolved via indexing, tokenization, or query tuning.
