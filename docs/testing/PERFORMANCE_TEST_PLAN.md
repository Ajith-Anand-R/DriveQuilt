# Performance Test Plan

- Executed only in `--release` mode on documented reference hardware.
- **Phase 3 Gate:** Synthetic 1,000,000-row SQLite WAL + FTS5 benchmark measuring ingest time, DB disk size, and p50/p95/p99 filename search latency against `< 100 ms` target.
- **Phase 4 Gate:** 10 GB synthetic streaming copy measuring throughput and peak process RSS against `< 64 MB` buffer budget.
- **Phase 5 Gate:** Desktop startup timing (`< 2.0 s` target), idle RSS measurement (`< 80 MB` target), and 100k-row virtualized scroll frame timing.
- **Phase 9 Gate:** Regression guard verifying encryption throughput and memory stays within documented bounds.
