# Memory Budget (Target)

Provisional RSS budget for the desktop application when idle with 100k indexed metadata rows:

| Component | Target Budget | Controls |
| --- | --- | --- |
| Rust runtime + Tokio worker pool | `~10–15 MB` | Tuned worker thread count |
| SQLite page cache & connections | `~16 MB` | `PRAGMA cache_size = -16000` (16 MiB cap) |
| Iced + `wgpu` rendering context | `~30–40 MB` *(measure!)* | Validate early in Phase 5; beware GPU driver overhead |
| Active UI virtualized row window | `< 8 MB` | Paginate metadata queries; never hold 1M structs in RAM |
| Transfer staging buffers (active) | `< 64 MB` max | Fixed chunk pools, bounded `mpsc` channels |
| **Idle Total Target** | **`< 80 MB`** | Verify with OS Task Manager / `heaptrack` / Windows perf tools |

*Note:* If `wgpu` driver allocations inflate RSS above 80 MB on certain Windows/Linux GPUs, document both driver-reported GPU memory and process private working set transparently.
