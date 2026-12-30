# Phase 1 Benchmarks (Measured 2026-12-30)

All measurements recorded directly from this machine — zero synthetic or extrapolated claims.

## Environment & Methodology
- **Hardware:** AMD Ryzen 7 7435HS (8C / 16T), `15.8 GB` RAM, Windows 11 (`10.0.26340`, 64-bit), NTFS (`C:`)
- **Toolchain:** `rustc 1.100.1` (`stable-x86_64-pc-windows-msvc`), Edition 2024
- **Build Profile:** `--release` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`)
- **Buffer Size:** `1 MiB` (`1,048,576` bytes)
- **Criterion Flags:** `--sample-size 20 --warm-up-time 1 --measurement-time 2`

## Criterion Microbenchmarks (`cargo bench -p drivequilt_storage --bench storage_bench`)

| Benchmark | Mean Estimate | 95% Confidence Interval | Throughput |
| --- | ---: | --- | ---: |
| `virtual_path_parse_and_resolve` | `449.69 ns` | `[441.52 ns, 457.46 ns]` | — |
| `registry_register_and_resolve` | `323.33 ns` | `[318.52 ns, 328.18 ns]` | — |
| `local_list_50_entries` | `2.7574 ms` | `[2.6595 ms, 2.8981 ms]` | — |
| `local_stat_file` | `158.64 µs` | `[153.06 µs, 164.72 µs]` | — |
| `cross_provider_copy_verified / 1 KiB` | `4.5366 ms` | `[4.2943 ms, 4.7855 ms]` | `220.43 KiB/s` |
| `cross_provider_copy_verified / 1 MiB` | `12.502 ms` | `[12.141 ms, 12.877 ms]` | `79.99 MiB/s` |
| `blake3_local_hash / 1 KiB` | `309.45 µs` | `[289.75 µs, 325.74 µs]` | `3.16 MiB/s` |
| `blake3_local_hash / 1 MiB` | `821.00 µs` | `[780.53 µs, 856.08 µs]` | `1.19 GiB/s` |

## Release Binary CLI Measurements (`target/release/drivequilt.exe`)

| Metric | Measured Value | Notes |
| --- | ---: | --- |
| Binary size (stripped, thin LTO) | `2.57 MB` | Single native executable |
| CLI startup (`--version`, 5 runs) | `759 ms` (cold), `86.6`, `41.3`, `52.5`, `57.7 ms` | Mean `199.4 ms`; warm range `41–87 ms` |
| 100 MiB upload (`--no-verify`, atomic staging) | `443.5 ms` | `225.5 MiB/s` |
| 100 MiB cross-provider copy (BLAKE3 verified) | `643.5 ms` | `155.4 MiB/s` (includes full destination re-read hash!) |
| 100 MiB copy peak RSS (`PeakWorkingSet64`) | `11.93 MB` | Bounded 1 MiB buffer — flat w.r.t. file size |

## Notes & Optimization Observations
1. **No premature comparisons:** These figures measure DriveQuilt alone on a single NTFS volume. We make **no** speed claims relative to Rclone or other tools without equivalent side-by-side benchmarks.
2. **1 KiB copy latency (`4.54 ms`):** Dominated by NTFS file creation, atomic staging directory rename, and post-write re-read verification + Windows Defender real-time scanning.
3. **1 GiB benchmark:** Not executed in Phase 1 to avoid unnecessary disk wear/consumption during automated runs; planned for Phase 4/9 macro-benchmark harness.
4. **Future `local_list` improvement:** Moving `list()` metadata enrichment off sequential `symlink_metadata` calls (if profiled on 10k+ entry directories) will be measured before optimizing.
