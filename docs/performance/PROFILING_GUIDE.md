# Profiling Guide

## Recommended Tools
- **CPU Flamegraphs:** `cargo-flamegraph` (Linux/WSL `perf` or Windows `dtrace`/`blondie`) on `--release` with debug symbols (`debug = true` in a dedicated `[profile.profiling]`).
- **Binary Size:** `cargo-bloat --release --crates` (already installed: `0.12.1`).
- **Memory & Allocations:** OS Task Manager / Process Explorer (Windows), `/usr/bin/time -v` & `heaptrack` (Linux/WSL), or DHAT (`dhat` crate temporarily during profiling).
- **Async Task Diagnostics:** `tracing` spans + optional `tokio-console` when diagnosing stalled tasks or lock contention.
- **Microbenchmarks:** `criterion` (`0.8.2`) via `cargo bench`.

## Profiling Discipline
Always reproduce with realistic datasets (100k–1M indexed rows, multi-GB files) before optimizing. Revert any diagnostic instrumentation before merging.
