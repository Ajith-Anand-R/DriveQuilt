# Scalability Plan

## Dataset Scaling Tiers

| Tier | Accounts | Indexed Files | Design Strategy |
| --- | --- | --- | --- |
| Small | 1–5 | `< 50,000` | Effortless single-DB SQLite WAL + FTS5 |
| Target | 5–20 | `1,000,000+` | Batched index commits, covering indexes, paginated queries, virtualized UI lists |
| Extreme | 20–50+ | `5,000,000+` | Partitioned/per-account sync cursors, optional Tantivy search swap behind `SearchEngine` trait, incremental UI loading |

## Bottlenecks & Guards
- **Memory never scales with file count:** Folder listings and search results strictly paginate (`LIMIT 100`).
- **Concurrency never scales unboundedly:** Global + per-account Tokio semaphores cap open sockets, file descriptors, and staging disk use.
- **UI never rebuilds 1M widgets:** Virtualized scrolling renders only visible viewport rows plus small overscan buffer.
