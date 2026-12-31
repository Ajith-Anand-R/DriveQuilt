# Cached copy lookup benchmark — 2026-12-31

Command: `cargo bench -p drivequilt_metadata --bench cached_copies` (exit 0).
Source: `crates/drivequilt_metadata/benches/cached_copies.rs`.

Reference environment: Windows, AMD Ryzen 7 7435HS (8 cores / 16 threads),
16,989,728,768 bytes reported physical memory, Rust 1.100.1 compiler. These are
local development-machine measurements, not cross-platform certification or an
MSRV verification. Other validation/build work ran during measurement; no claim
of isolated reference-machine performance or improvement over a baseline is made.

The benchmark creates fresh temporary SQLite/WAL databases with 100,000 and
1,000,000 regular-file entries. Two real local files contain identical bytes under
different names and are fully verified through the public API. Remaining entries
are synthetic metadata with varying names and sizes. Fixture setup/ingestion and
full-file hashing are excluded from query timing. Each query opens a fresh reader,
uses one transaction, retrieves one known other copy, and returns no unverified
size candidates. It does not instantiate providers or perform network I/O.

Criterion: 50 samples, 1 second warm-up, 3 second requested measurement period.
Additionally, 1,000 queries per dataset were timed individually with `Instant`
after warm-up and sorted for observed percentiles:

| Indexed entries | p50 | p95 | p99 |
| ---: | ---: | ---: | ---: |
| 100,000 | 1.0306 ms | 1.4606 ms | 1.7399 ms |
| 1,000,000 | 0.8888 ms | 1.1212 ms | 1.5027 ms |

Criterion's estimated mean interval was 924.60–978.48 µs for 100,000 and
910.83–924.18 µs for 1,000,000 entries. These are statistical confidence intervals,
not percentile bounds. Local raw output is retained in
`target/implementation-checks/content-benchmark-percentiles.log`; Criterion
artifacts are under `target/criterion/cached_copies_warm_os_cache_fresh_reader/`.

These are **warm OS cache** results with a **new reader connection** each time.
Cold OS/filesystem-cache latency was not measured. GUI task scheduling, opening
the app's database writer, hashing, network reads, massive same-size groups,
shared/hard-link physical identity, and end-to-end user interaction latency are
not represented. Results do not establish the global filename-search target.
The fixture demonstrates cached known-copy lookup below the 20 ms target on this
specific dataset, not a universal latency guarantee.
