# Final product audit: current evidence

This is a source and local test audit of the current `0.1.0-alpha.5` tree. It does not certify the product for production. Earlier phase reports describe historical snapshots and design intent; this report distinguishes present app wiring from reusable engine crates. See the [issue register](ISSUE_REGISTER.md) for concrete defects and verification.

## Actual architecture

```mermaid
flowchart LR
  GUI[Desktop Iced state and backend] --> AUTH[Auth and OS keyring]
  CLI[CLI commands] --> AUTH
  GUI --> STORAGE[Storage registry and providers]
  CLI --> STORAGE
  GUI --> META[SQLite metadata and transfer journal]
  CLI --> META
  GUI --> SEARCH[FTS5 search]
  CLI --> SEARCH
  SEARCH --> META
  GUI --> TRANSFER[Transfer scheduler]
  CLI --> TRANSFER
  TRANSFER --> META
  TRANSFER --> STORAGE
  STORAGE --> ODAL[OpenDAL adapters]
  STORAGE --> CORE[Core domain types]
  POOL[Pool engine] --> STORAGE
  POOL --> META
  SYNC[Sync engine] --> STORAGE
  SYNC --> META
  STREAM[Loopback stream engine] --> STORAGE
  CRYPTO[Crypto engine]
  GUI --> POOL
  CLI --> POOL
  GUI --> SYNC
  CLI --> SYNC
  GUI --> STREAM
  CLI --> STREAM
  GUI --> CRYPTO
  CLI --> CRYPTO
```

The CLI and desktop manifests now depend on auth, core, storage, metadata, search,
transfer, pool, sync, stream and crypto (`apps/{cli,desktop}/Cargo.toml`). The
original audit's missing-wiring finding was remediated in later stages documented
in `PRODUCTION_READINESS.md`. Crate tests alone still cannot certify full user
workflows. The architecture documents include target-only components such as
`drivequilt_config` and `drivequilt_mount`. The new metadata content registry and
cached per-file copy lookup are tracked in [file intelligence progress](FILE_INTELLIGENCE_PROGRESS.md).

## Source review coverage

Reviewed workspace manifests, migration files, app message/backend paths, provider construction, transfer commit and journal paths, sync pair persistence, crypto and pool public surfaces, release workflow, ADR index, and relevant architecture/security/provider docs. Automated tests cover controlled local, memory, and mock HTTP fixtures. Real cloud accounts, third-party service behavior, clean-machine installation, interactive desktop accessibility, and cross-platform release behavior remain unverified.

## Main conclusion

Local and mock workflows offer an alpha foundation. Data safety defects in download commit, sync policy persistence, desktop preview containment, and transfer journal error handling were found during this pass; remediation status is recorded per issue. The product vision is broader than the current applications. Production release is blocked by incomplete application integration and independent live/recovery verification. No completion percentage is asserted because the product requirements contain features with differing scope and acceptance criteria.

## Fresh visual evidence

These images were captured by the opt-in `ui-capture` build from the audited source using one generated local provider with four indexed entries. The release executable was also launched and inspected interactively on Windows. Capture names describe requested logical window sizes; actual BMP pixel dimensions depend on Windows display scaling. Images prove rendering only.

| Screen | Screenshot |
| --- | --- |
| Onboarding, dark | ![Dark onboarding](screenshots/onboarding_dark_1280x720.png) |
| Onboarding, light | ![Light onboarding](screenshots/onboarding_light_1280x720.png) |
| Dashboard, dark | ![Dark dashboard](screenshots/dashboard_dark_1280x720.png) |
| Dashboard, larger window | ![Larger dashboard](screenshots/dashboard_dark_1920x1080.png) |
| Explorer with file detail | ![Explorer light](screenshots/explorer_list_light.png) |
| Settings | ![Settings light](screenshots/settings_light.png) |
| Transfer empty state | ![Transfers dark](screenshots/transfers_dark.png) |
