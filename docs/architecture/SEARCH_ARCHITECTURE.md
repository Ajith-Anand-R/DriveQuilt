# Search Architecture

## Finalized Decision (Owner Confirmed 2026-12-30)

### Primary & Production Engine: SQLite FTS5
- Bundled directly into `rusqlite` (`bundled-full`, verified in Phase 0 `compat_core`).
- Zero extra index files on disk beyond the single WAL SQLite DB.
- Instant atomic transactional consistency across metadata, storage mappings, search, and transfer journals — no stale divergence between tables and search index.
- Uses `unicode61` tokenizer + prefix queries (`"report"*`) + structured filters (`account_id`, `extension`, `size_bytes`, `modified_at`).
- Substring fallback (`LIKE` / trigram FTS5 table if needed) evaluated empirically on 1M synthetic records.

### Conditional Fallback Only: Tantivy (`0.27.0`)
Do **not** introduce Tantivy unless measured benchmarks on representative 1M+ datasets reveal a genuine FTS5 performance or relevance bottleneck that cannot be resolved via indexing, tokenization, or query tuning.

## Query Pipeline

1. Parse user query into structured AST (`terms`, `ext:pdf`, `account:gdrive-1`, `size:>10MB`, `offline:true`).
2. Route structured predicates to B-tree indexes; text terms to FTS5.
3. Paginate results (`LIMIT 100 OFFSET ...`) so memory stays flat regardless of match count.
4. Return `SearchHit` containing `account_id`, online/offline badge, physical path, size, modified date, and snippet highlights.

## Performance Target

`< 100 ms` p95 indexed filename search across 1M synthetic records on documented reference hardware (target — to be benchmarked in Phase 3).
