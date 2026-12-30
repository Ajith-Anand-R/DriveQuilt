# Benchmark Plan

All micro- and macro-benchmarks use **Criterion (`0.8.2`)** with recorded hardware, OS, compiler version, dataset seed, and network condition metadata.

## Planned Benchmark Suites
1. **`bench_path_normalization`** (Phase 1): Parse/validate 10k virtual paths including hostile inputs.
2. **`bench_metadata_index`** (Phase 3): Batch inserts of 10k, 100k, and 1M synthetic records into SQLite WAL + FTS5.
3. **`bench_search_latency`** (Phase 3): Prefix, multi-term, extension, and size-range queries across 1M rows (p50/p95/p99). Compare FTS5 vs `tantivy` only if FTS5 misses `< 100 ms` p95.
4. **`bench_hashing`** (Phase 4): Streaming `BLAKE3` vs `SHA-256` throughput (1 MB / 64 MB / 1 GB buffers).
5. **`bench_transfer_pipeline`** (Phase 4): Local-to-local and local-to-loopback-mock streaming throughput + peak RSS.
6. **`bench_ui_scroll`** (Phase 5): Frame times rendering 100k virtualized rows in Iced.
7. **`bench_crypto_stream`** (Phase 9): Chunked `XChaCha20-Poly1305` encrypt/decrypt throughput and `Argon2id` unlock latency (~250–500 ms intentional target).

## Rules
- Never compare debug builds (`cargo test`) as performance evidence — always `--release`.
- Never claim improvements without before/after Criterion output archived alongside the PR.
