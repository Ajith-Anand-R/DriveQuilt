# DriveQuilt benchmarks

These reports record historical measurements and their hardware, datasets, toolchain, and commands. They are not claims about the current release on every platform.

- [Metadata and search, 10k to 1M records](../docs/performance/PHASE_3_BENCHMARKS.md)
- [Mock cloud and multi-account operations](../docs/performance/PHASE_2_BENCHMARKS.md)
- [Foundation benchmarks](../docs/performance/PHASE_1_BENCHMARKS.md)
- [Benchmark methodology](../docs/performance/BENCHMARK_PLAN.md)

To reproduce a benchmark, use the release commit and toolchain named in its report, run on comparable hardware, and record the OS, CPU, RAM, storage, and input size. For the current workspace's Criterion suites, run `cargo bench -p drivequilt_storage --bench cloud_bench` or `cargo bench -p drivequilt_transfer --bench verified_move`. The cloud suite uses loopback mocks; it does not measure internet transfer speed or live provider reliability.
