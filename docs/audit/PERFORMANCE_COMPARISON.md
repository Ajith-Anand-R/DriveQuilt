# Performance comparison

Measurements below compare the pre-integration Codex audit baseline against the Stage 9 release candidate (`tiny-skia` default renderer, all four engines integrated: Pool, Sync, Vault, Stream). All measurements were collected on the same Windows host using isolated `DRIVEQUILT_CONFIG` and `DRIVEQUILT_DB` directories.

| Metric | Codex Baseline | Stage 9 Release Candidate | Notes |
| --- | ---: | ---: | --- |
| CLI executable (`drivequilt.exe`) | 17,737,728 B (16.92 MiB) | **19,250,176 B (18.36 MiB)** | `+1.44 MiB` with Pool, Sync, Vault, Stream |
| Desktop executable (`drivequilt-desktop.exe`) | 27,155,456 B (25.90 MiB) | **23,463,424 B (22.38 MiB)** | **`-3.52 MiB`** after dropping `wgpu` |
| Desktop working set @ 15 s (default renderer) | 179,945,472 B (171.61 MiB) | **31,567,872 B (30.11 MiB)** | **`-82.5%`** (well under `<80 MB` target) |
| Desktop peak working set | 188,899,328 B (180.15 MiB) | **32,272,384 B (30.78 MiB)** | **`-82.9%`** |
| Desktop private bytes @ 15 s | 262,766,592 B (250.59 MiB) | **14,868,480 B (14.18 MiB)** | **`-94.3%`** |
| Desktop idle CPU delta (5 s → 15 s) | 0.000 s | **0.000 s** | Zero idle spin |

## Bounded-memory Google Drive resumable upload (streaming mock)

Executed via `crates/drivequilt_storage/tests/gdrive_bounded_memory.rs` (`--release --ignored --exact`) as independent OS processes sampled with .NET `PeakWorkingSet64`. Server hashes incoming chunks with `blake3` on the fly without retaining payloads in RAM. **Note:** mock verification only — live Google Drive confirmation remains under DQ-011.

| File size | Chunks (4 MiB) | Peak working set | Elapsed |
| ---: | ---: | ---: | ---: |
| 1 MiB (`1,048,576 B`) | 1 | 9,134,080 B (**8.71 MiB**) | 9 ms |
| 100 MiB (`104,857,600 B`) | 25 | 21,536,768 B (**20.54 MiB**) | 158 ms |
| 500 MiB (`524,288,000 B`) | 125 | 21,544,960 B (**20.55 MiB**) | 712 ms |
| 1 GiB (`1,073,741,824 B`) | 256 | 21,565,440 B (**20.57 MiB**) | 1,445 ms |

From 100 MiB to 1 GiB (10× file size), peak working set increased by only **28 KiB (0.03 MiB)** — confirming constant bounded memory.
