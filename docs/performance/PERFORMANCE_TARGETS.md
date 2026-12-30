# Performance Targets

> **Disclaimer:** Every figure below is a **provisional engineering target**, NOT a measured benchmark result. Targets are evaluated against the reference hardware documented in [../engineering/ENVIRONMENT_AUDIT.md](../engineering/ENVIRONMENT_AUDIT.md) (Windows 11, Ryzen 7 7435HS, 15.8 GB RAM, NVMe SSD).

| Metric | Target | Conditions / Dataset |
| --- | --- | --- |
| Cold app startup (GUI interactive) | `< 2.0 s` | Warm OS page cache, 100k indexed rows |
| CLI cold startup (`--version` / `ls`) | `< 50 ms` | Local filesystem, 1k entries |
| Idle RAM (Desktop GUI) | `< 80 MB` RSS | Idle queue, 100k indexed rows *(measure Iced/wgpu baseline in Phase 5)* |
| Idle RAM (CLI daemon/headless) | `< 25 MB` RSS | Idle background scheduler |
| Indexed filename search (p95) | `< 100 ms` | 1,000,000 synthetic metadata rows, SQLite FTS5 |
| Directory listing (cached UI) | `< 16 ms` | Paginated query, virtualized viewport |
| Peak transfer memory overhead | `< 64 MB` | Streaming 10 GB file, concurrency = 4 |
| Background idle CPU | `< 1%` | No active transfers or indexing |
| Transfer recovery | `100%` safe | Simulated disconnect/kill on resumable mock & local backends |

Network bandwidth, provider latency, and cloud API rate limits remain external bottlenecks outside local Rust optimization.
