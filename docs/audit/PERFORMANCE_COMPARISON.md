# Performance comparison

No before/after throughput improvement is claimed in this audit. The changes prioritize correctness. Historical 10k/100k/1M FTS5 measurements are in `docs/performance/PHASE_3_BENCHMARKS.md`; historical renderer measurements are in `docs/design/UI_REDESIGN_REPORT.md`. They were measured on earlier source snapshots.

| Metric | Current audit result | Needed for release claim |
| --- | --- | --- |
| Search at 10k, 100k, 1M | Not rerun | Repeat on fixed source with hardware, dataset generator, query distribution, and p95 recorded |
| Transfer throughput and peak memory | Not measured | Large local and controlled cloud transfers, including interrupted upload |
| Desktop startup | Not measured in this pass | Repeat cold/warm first-window timing with a defined method |
| Release binary size | CLI 17,737,728 B; desktop 27,155,456 B | Final `cargo build --release --workspace` exit 0 |

## Controlled desktop renderer sample

Windows release executable `0.1.0-alpha.5` from before the final memory-provider race fix, one local fixture with four indexed entries, default 1280×780 window, same isolated config and DB. Two separate processes were sampled five seconds after launch and again ten seconds later with PowerShell `Get-Process`. The second sample is reported below. This is an **idle first-launch sample**, not a 100k-row workload or formal benchmark. The final release build succeeded after this measurement but was not resampled. “WGPU” is the default run; the second run used `ICED_BACKEND=tiny-skia`.

| Process | Working set at 15 s | Peak working set | Private bytes at 15 s | CPU time gained over final 10 s |
| --- | ---: | ---: | ---: | ---: |
| Default renderer | 179,945,472 B | 188,899,328 B | 262,766,592 B | 0 s |
| Tiny Skia | 37,003,264 B | 37,052,416 B | 16,211,968 B | 0 s |

The default renderer exceeds the provisional `<80 MB` idle target on this fixture. Tiny Skia is below it, but only a startup/idle sample was made; scrolling responsiveness, DPI, CPU under interaction, and visual parity across all screens need controlled comparison before changing the default. Representative screenshots: [default renderer](screenshots/dashboard_dark_1280x720.png), [Tiny Skia](screenshots/dashboard_tiny_skia_dark_1280x720.png).

The Google Drive writer buffers the entire upload in `DriveBufferWriter.buf` (`crates/drivequilt_storage/src/gdrive.rs`). This contradicts a general bounded-memory transfer claim and needs a size-limited or resumable streaming implementation before large-file production use. No performance benefit is attributed to the safety fixes without a benchmark.
