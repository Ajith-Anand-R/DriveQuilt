# Phase 2 Benchmarks — Mock Cloud Network & Regression Baseline

All measurements below were captured directly on the local development machine using **Criterion `0.8.2`** (`--sample-size 20`) and the compiled `target\release\drivequilt.exe` binary.

> **Important Methodology Caveat:**
> Mock cloud benchmarks run against an **in-process `axum 0.8.9` HTTP server on `127.0.0.1` loopback**. They measure DriveQuilt's client, serialization, pagination, single-flight locking, and streaming-pipeline overhead only — **never** compare loopback HTTP numbers directly with real internet transfer speeds or local filesystem throughput.

## Environment
- **OS:** Windows 11 (x86_64)
- **CPU:** AMD Ryzen 7 7435HS (8C / 16T)
- **RAM:** 15.8 GB
- **Rust Toolchain:** `stable-x86_64-pc-windows-msvc` (`rustc 1.100.1`, Edition 2024)
- **Profile:** Criterion `bench` (optimized) / `release` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`)
- **Buffer Size:** `1 MiB` (`DEFAULT_BUFFER_SIZE`)
- **Release Binary Size (`drivequilt.exe`):** `8,416,768` bytes (`8.03 MiB`, unstripped; includes `rustls`, `aws-lc-rs`, `reqwest`, `opendal-service-webdav`, `keyring`)

## Phase 2 Mock Cloud & Multi-Account Benchmarks (`cloud_bench`)

| Benchmark | Mean (Criterion CI) | Throughput / Notes |
| --- | --- | --- |
| `registry_register_200_and_resolve` | **`42.969 µs`** (`[42.721 µs, 43.251 µs]`) | ~215 ns per account registration + lookup across 200 accounts |
| `gdrive_mock_list_250_paginated` | **`947.74 µs`** (`[944.47 µs, 950.97 µs]`) | 250 entries across 3 Drive API v3 pages (`pageSize=100`) over loopback |
| `oauth_concurrent_refresh_8_way` | **`12.329 ms`** (`[11.183 ms, 13.606 ms]`) | 8 concurrent tasks requesting expired token; **asserted exactly 1 HTTP refresh** (includes 2 ms simulated IdP sleep) |
| `cloud_mock_download_to_mem/1024` | **`1.9865 ms`** (`[1.9438 ms, 2.0385 ms]`) | `503.40 KiB/s` (fixed HTTP round-trip overhead + BLAKE3 verify) |
| `cloud_mock_download_to_mem/1048576` (1 MiB) | **`3.6142 ms`** (`[3.4862 ms, 3.7368 ms]`) | **`276.68 MiB/s`** loopback streaming + BLAKE3 verify |
| `cloud_mock_download_to_mem/16777216` (16 MiB) | **`29.917 ms`** (`[29.583 ms, 30.279 ms]`) | **`534.82 MiB/s`** loopback streaming + BLAKE3 verify |

## Phase 1 Storage Baseline Comparison (`storage_bench`)

No regressions detected relative to Phase 1:

| Benchmark | Phase 1 Baseline | Phase 2 Measurement | Criterion Change |
| --- | --- | --- | --- |
| `virtual_path_parse_and_resolve` | `449.69 ns` | **`426.83 ns`** (`[423.82, 430.74]`) | `-4.2%` (improved) |
| `registry_register_and_resolve` | `323.33 ns` | **`305.41 ns`** (`[304.28, 306.56]`) | `-5.6%` (improved) |
| `local_list_50_entries` | `2.7574 ms` | **`2.0557 ms`** (`[1.9784, 2.1569]`) | `-25.6%` (improved) |
| `local_stat_file` | `158.64 µs` | **`125.55 µs`** (`[124.93, 126.21]`) | `-21.6%` (improved) |
| `cross_provider_copy_verified` (1 KiB) | `4.5366 ms` | **`3.8980 ms`** (`[3.8453, 3.9751]`) | `-11.7%` (improved) |
| `cross_provider_copy_verified` (1 MiB) | `12.502 ms` (`79.99 MiB/s`) | **`11.800 ms`** (`84.745 MiB/s`) | `-3.6%` (improved) |
| `blake3_local_hash` (1 KiB) | — | **`249.68 µs`** (`3.9113 MiB/s`) | `-15.1%` (improved) |
| `blake3_local_hash` (1 MiB) | `821.00 µs` (`1.19 GiB/s`) | **`710.05 µs`** (`1.3753 GiB/s`) | `-7.0%` (improved) |

*Note: Filesystem/OS benchmark improvements between runs reflect normal thermal/OS page-cache variance on Windows 11, not algorithmic changes in `local.rs`.*

## CLI Startup & 100 MiB Peak Memory (`drivequilt.exe`)

| Metric | Measurement |
| --- | --- |
| Cold CLI startup (`version`) | `1,320.1 ms` (first run after build; Windows Defender scan) |
| Warm CLI startup (`version`) | **`15.2 ms`** |
| 100 MiB CLI `upload --no-verify` (local) | `155.7 ms` (OS-cached temp NTFS) |
| 100 MiB CLI `copy` (BLAKE3 verified) | `240.5 ms` (`exit=0`) |
| 100 MiB CLI `copy` Peak RSS (`PeakWorkingSet64`) | **`13.70 MiB`** (Phase 1: `11.93 MB`; well below `80 MB` target) |

## Not Measured / Blocked in Phase 2
- **Real internet Google Drive / Alpha Cloud throughput:** Not measured because no real Google OAuth Client ID or Alpha Cloud credentials are configured in this environment.
- **Cancellation latency benchmark:** Functional cancellation is verified by unit/async tests in `drivequilt_auth` (`loopback_callback_handles_timeout_and_cancellation`) and `drivequilt_storage`; dedicated microbenchmark deferred.
- **Rate-limit recovery latency benchmark:** Verified functionally via mock `429` + `Retry-After: 0` in `gdrive_pagination_duplicates_vdocs_quota_and_rate_limit`.
