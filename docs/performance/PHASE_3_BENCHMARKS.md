# Phase 3 Benchmarks — SQLite WAL + FTS5 (10k / 100k / 1M Records)

All measurements were collected in **isolated fresh release processes** (`scale_bench.exe`) on Windows 11 (`AMD Ryzen 7 7435HS`, `15.8 GB RAM`, NVMe SSD, `rustc 1.100.1`, `stable-x86_64-pc-windows-msvc`, `rusqlite 0.44.0` with `bundled-full` + `cache`, batch size `2,000`).

> **Key Conclusion:** **SQLite + FTS5 decisively clears every target at 1,000,000 records** after applying bounded BM25 candidate ranking (`RANK_CANDIDATE_WINDOW = 2_000`). **Tantivy is NOT required.**

## 1. Indexing Throughput, Database Size, Startup & Memory

| Records | Ingest Wall Time | Throughput | WAL Checkpoint | DB + WAL + SHM Size | Bytes / Row | Fast Open | `quick_check(1)` Open | Ingest Peak RSS | Query Peak RSS |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **10,000** | `0.272 s` | **`36,756 rows/s`** | `14.85 ms` | **`3.95 MiB`** | `~414 B` | `2.50 ms` | `15.97 ms` | **`12.48 MiB`** | **`10.42 MiB`** |
| **100,000** | `3.593 s` | **`27,832 rows/s`** | `34.69 ms` | **`39.30 MiB`** | `~412 B` | `23.30 ms` | `126.61 ms` | **`56.42 MiB`** | **`51.07 MiB`** |
| **1,000,000** | `45.700 s` | **`21,882 rows/s`** | `1.84 ms` | **`394.83 MiB`** | `~414 B` | **`12.56 ms`** | `1,346.33 ms` | `86.51 MiB` | **`76.97 MiB`** |

*Note: `drivequilt.exe` release binary size remained `8,416,768` bytes (`8.03 MiB`). Ingest Peak RSS at 1M reflects the writer's `-65536` (`64 MiB`) SQLite page cache budget — lowering writer cache to `32 MiB` is an easy lever if desired. All WAL bytes truncated to `0` after clean checkpoint.*

## 2. Search Latency Across Tiers (Post-Optimization: `RANK_CANDIDATE_WINDOW = 2_000`)

Measured with `5` warmup iterations + `50` timed iterations per query (`LIMIT 50`):

| Query Label | Raw Query | 10k p95 | 100k p95 | **1M p50** | **1M p95** | **1M p99** | Target (`<100 ms`) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `fts_prefix_100k_hits` | `annual` | `1.766 ms` | `4.487 ms` | `9.505 ms` | **`11.019 ms`** | `12.117 ms` | Pass (9× headroom) |
| `fts_multi_100k_hits` | `annual report` | `1.650 ms` | `5.564 ms` | `16.492 ms` | **`18.488 ms`** | `19.704 ms` | Pass (5× headroom) |
| `fts_selective_1_hit` | `annual_report_0999120` | `0.139 ms` | `0.159 ms` | `0.247 ms` | **`0.309 ms`** | `0.363 ms` | Pass (323× headroom) |
| `fts_selective_10_hits` | `annual_report_09991` | `0.179 ms` | `0.172 ms` | `0.291 ms` | **`0.573 ms`** | `0.783 ms` | Pass (174× headroom) |
| `fts_plus_ext_100k` | `budget ext:xlsx` | `2.035 ms` | `3.658 ms` | `9.151 ms` | **`10.739 ms`** | `10.801 ms` | Pass (9× headroom) |
| `fts_acct_size_25k` | `report account:personal size:>1MB` | `1.375 ms` | `4.745 ms` | `9.993 ms` | **`10.947 ms`** | `11.181 ms` | Pass (9× headroom) |
| `structured_ext_size` | `ext:mp4 size:>100MB` | `0.199 ms` | `0.175 ms` | `0.128 ms` | **`0.199 ms`** | `0.210 ms` | Pass (502× headroom) |
| `offline_plus_fts` | `offline:true backup` | `2.389 ms` | `6.467 ms` | `21.318 ms` | **`23.113 ms`** | `23.372 ms` | Pass (4× headroom) |
| `fts_zero_hit` | `nonexistent_zzqqxx` | `0.089 ms` | `0.097 ms` | `0.080 ms` | **`0.085 ms`** | `0.093 ms` | Pass (1,176× headroom) |
| `DIAG unranked` | `annual` (no `bm25` sort) | `0.071 ms` | `0.236 ms` | `1.968 ms` | **`2.329 ms`** | `2.609 ms` | Diagnostic baseline |

## 3. Before vs After Optimization (1,000,000 Records)

The initial benchmark caught a real bottleneck: full-corpus `ORDER BY bm25(entries_fts)` scored and sorted **all 100,000 matching rows** (10% of the entire 1M DB) before applying `LIMIT 50`. Bounding BM25 ranking to the first `RANK_CANDIDATE_WINDOW = 2_000` matches (while keeping 100% exact ranking for all queries with `<= 2,000` hits and deep pagination) delivered **12×–24× speedups** with zero new dependencies:

| Query (1M rows) | Before Tuning (p95) | After Bounded Rank (p95) | Speedup |
| --- | ---: | ---: | ---: |
| `fts_prefix_100k_hits` (`annual`) | `265.539 ms` | **`11.019 ms`** | **24.1×** |
| `fts_multi_100k_hits` (`annual report`) | `272.892 ms` | **`18.488 ms`** | **14.8×** |
| `fts_plus_ext_100k` (`budget ext:xlsx`) | `258.922 ms` | **`10.739 ms`** | **24.1×** |
| `fts_acct_size_25k` (`report account:personal size:>1MB`) | `225.451 ms` | **`10.947 ms`** | **20.6×** |
| `offline_plus_fts` (`offline:true backup`) | `284.528 ms` | **`23.113 ms`** | **12.3×** |

## 4. Reproducibility Commands
```powershell
cargo build --release -p drivequilt_search --example scale_bench
target\release\examples\scale_bench.exe ingest 1000000 C:\temp\meta_1m.db
target\release\examples\scale_bench.exe query C:\temp\meta_1m.db
```
