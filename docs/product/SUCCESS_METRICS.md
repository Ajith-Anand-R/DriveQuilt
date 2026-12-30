# Success Metrics

All metrics below are **evaluation criteria** for future releases, not achieved results.

## Engineering Quality Metrics
- **CI Reliability:** ≥ 99% green builds on `main` across Windows, Linux, and macOS.
- **Test Coverage:** Core domain (`drivequilt_core`), routing (`drivequilt_pool`), transfer journal (`drivequilt_transfer`), and crypto (`drivequilt_crypto`) target ≥ 80% branch/line coverage via `cargo-llvm-cov`.
- **Security Posture:** Zero unresolved high/critical RustSec advisories older than 30 days; zero `unsafe` blocks outside approved ADRs.
- **Contract Compliance:** 100% of enabled storage adapters pass the shared provider contract suite.

## Performance Targets (Measured on Reference Hardware)
- Cold startup to interactive window: `< 2.0 s`
- Idle RAM (GUI, idle queue, 100k indexed files): `< 80 MB` (provisional; measure Iced/wgpu baseline in Phase 5)
- Indexed filename search (1M rows, p95): `< 100 ms`
- Large file transfer memory overhead: bounded buffer budget (`< 64 MB` independent of file size)

## Product & Data Safety Metrics
- **Zero verified silent data-loss bugs** in release builds.
- **Crash recovery rate:** 100% of simulated interrupted non-expired transfers recover cleanly (resume or safe retry) in fault-injection tests.
- **Onboarding completion:** New user connects local folder + first cloud account in under 3 minutes without opening a terminal.

## Open Source & Ecosystem Metrics
- Passing Rustyard **Verified Build** badge (`actions/attest-build-provenance`) and clean `Cargo.lock` advisory check.
- Active contributor documentation (`CONTRIBUTING.md`, `AGENTS.md`, `ADDING_NEW_PROVIDERS.md`) enabling third-party provider PRs.
- Honest issue triage and public roadmap transparency.
