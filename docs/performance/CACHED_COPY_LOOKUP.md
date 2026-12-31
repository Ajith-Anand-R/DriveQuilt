# File intelligence benchmarks — 2026-12-31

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

## Guarded copy execution and cleanup

Command (exit 0):

```text
cargo bench -p drivequilt_storage --bench storage_bench -- guarded_copy_and_cleanup --warm-up-time 1 --measurement-time 3 --sample-size 30
```

Same Windows development machine and Rust 1.100.1 compiler described above. Source
is `crates/drivequilt_storage/benches/storage_bench.rs`. The fixture contains two
temporary local filesystem roots and generated 1 KiB / 1 MiB files. Each iteration
streams through OpenDAL, compares the selected full source digest before commit,
atomically commits with a no-replace hard link, re-reads/verifies the destination,
then removes only the generated destination. Fixture generation is outside timing;
per-iteration cleanup is included. This benchmark does not queue jobs or exercise
cloud providers.

| File size | Criterion mean estimate | 95% confidence interval | Estimated logical throughput |
| ---: | ---: | ---: | ---: |
| 1 KiB | 4.8207 ms | 4.7625–4.8806 ms | 207.44 KiB/s |
| 1 MiB | 12.232 ms | 12.135–12.332 ms | 81.756 MiB/s |

Criterion collected all 30 samples; the 1 MiB case extended collection to roughly
6 seconds because the requested 3 seconds was insufficient. Intervals describe
the mean estimate, not individual-call percentiles. These are warm repeated local
operations with other development work running, not isolated hardware reference
results or cold-cache measurements. No performance improvement over an earlier
implementation is claimed. Raw final output:
`target/implementation-checks/placement-benchmark-final.log`.

## Legacy move with fresh source verification

Command (exit 0):

```text
cargo bench -p drivequilt_transfer --bench verified_move -- --warm-up-time 1 --measurement-time 3 --sample-size 30
```

Same Windows machine/compiler as above. The new transfer benchmark uses the
existing workspace Criterion dependency only for development; it adds no
production dependency, executable size or runtime memory cost. Criterion is
already permitted by the workspace dependency/license policy and was built with
the current toolchain; minimum-toolchain execution was not separately repeated.

Two generated local roots and a temporary SQLite journal are prepared outside
timing. Each iteration writes the generated source fixture, enqueues a real move,
runs the scheduler through destination copy/hash verification and durable
`verifying` persistence, performs fresh pre/post metadata and full source hash
checks, deletes the source, journals completion, and removes the generated
destination. Fixture reset and destination cleanup are included in timing;
completed journal rows accumulate during the run. Any iteration failure exits
nonzero rather than producing success measurements.

| File size | Criterion mean estimate | 95% confidence interval | Estimated logical throughput |
| ---: | ---: | ---: | ---: |
| 1 KiB | 15.374 ms | 14.582–16.236 ms | 65.047 KiB/s |
| 1 MiB | 28.810 ms | 27.954–29.829 ms | 34.710 MiB/s |

Thirty samples per size, warm repeated local I/O. These are full workflow costs,
not isolated hash overhead, cold-cache latency, cloud performance or a comparison
against the old unguarded implementation. Criterion's automatic comparison to
an earlier development run is not an old/new implementation experiment. No
speed improvement is claimed. Raw final output:
`target/implementation-checks/move-guard-benchmark-final.log`.
