# Benchmarks

No benchmarks have been executed yet (Phase 0 preparation only).

Planned Criterion benchmark suites (`criterion = "0.8.2"`) for Phase 1+ and Phase 9:

- `bench_path_normalization`: Virtual path parsing, traversal rejection, and normalization throughput.
- `bench_metadata_index`: SQLite WAL + FTS5 insert/query latency across 10k, 100k, and 1M synthetic records.
- `bench_search_latency`: Global prefix/substring/extension queries targeting `< 100 ms` p95.
- `bench_hashing`: Streaming `BLAKE3` vs `SHA-256` throughput across 1 MB, 64 MB, and 1 GB files.
- `bench_transfer_pipeline`: Bounded-buffer streaming transfer throughput and peak RSS measurements.
- `bench_crypto_stream`: Chunked `XChaCha20-Poly1305` encrypt/decrypt throughput.

See [../docs/performance/BENCHMARK_PLAN.md](../docs/performance/BENCHMARK_PLAN.md) for methodology, reference hardware, and acceptance criteria.
