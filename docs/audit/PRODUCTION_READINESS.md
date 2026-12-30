# Production readiness decision

**Decision: not ready for a production release.** DriveQuilt is an alpha application with useful local and mock-tested paths, but the product vision includes end-user pooling, sync, encryption, streaming, broad cloud support, and durable recovery that have not been verified together.

## Release gates

- Resolve open P1 DQ-005 (unbounded Google Drive upload memory). Exercise failure injection and supported-platform checks for the remediated journal, sync persistence, and overwrite paths before release.
- Integrate or clearly defer engine-only features in the UI, CLI, README, and packaging. No user-facing success claim should imply a crate-only feature is available.
- Run controlled live-provider contract checks and account lifecycle tests for each advertised cloud provider.
- Exercise clean installation, upgrade/migration, restart recovery, interactive UI controls, and accessibility on supported platforms.
- Build and inspect current release binaries and record actual sizes and resource usage. The existing `.github/workflows/release.yml` only builds/attests CLI and does not generate the archives described in `docs/release/GITHUB_RELEASES.md`.
- Verify current dependency advisories; `cargo audit` reported allowed warnings including `lru 0.16.4` unsoundness through the desktop text stack. A zero exit code is not a clean advisory slate.

## Current local evidence

The audit command log and build output are recorded in `REMEDIATION_REPORT.md`. Current Windows release executables are `target/release/drivequilt.exe` (17,737,728 B) and `target/release/drivequilt-desktop.exe` (27,155,456 B). An isolated first-launch desktop run and fresh captures covered onboarding, dashboard, settings, transfers and explorer; this does not verify every control. Idle renderer samples are in `PERFORMANCE_COMPARISON.md`. The historical screenshots in `docs/design/screenshots/after/` predate this audit.

**Release recommendation:** continue alpha remediation and independent verification. Do not tag, publish, submit to Rustyard, or call the application production ready.
