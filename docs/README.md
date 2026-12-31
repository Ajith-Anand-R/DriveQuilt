# DriveQuilt Documentation Index

**One App. All Your Storage.** — Complete engineering, product, architecture, security, provider, performance, UX, testing, release, and ADR documentation.

> **Status Legend:** Every document distinguishes **Implemented** (verified in codebase), **Verified** (executed directly in Phase 0–2 checks), **Planned** (future phase specification), and **Target** (provisional engineering goal, not yet measured).

> **Current audit:** Historical phase reports and design specifications below contain claims that do not match the present app wiring. Use [the final product audit](audit/FINAL_PRODUCT_AUDIT.md), [feature matrix](audit/FEATURE_COMPLETENESS_MATRIX.md), and [production readiness decision](audit/PRODUCTION_READINESS.md) for the current evidence and limitations.

## Phase Reports & Plans

- [PHASE_0_REPORT.md](PHASE_0_REPORT.md) — Complete Phase 0 audit, compatibility results, quality gates, and approval items.
- [PHASE_1_EXECUTION_PLAN.md](PHASE_1_EXECUTION_PLAN.md) — Phase 1 implementation plan (completed).
- [PHASE_1_REPORT.md](PHASE_1_REPORT.md) — Phase 1 implementation report, tests, benchmarks, and live CLI demo.
- [PHASE_2_EXECUTION_PLAN.md](PHASE_2_EXECUTION_PLAN.md) — Phase 2 execution plan (completed).
- [PHASE_2_REPORT.md](PHASE_2_REPORT.md) — Phase 2 implementation report, auth/cloud verification, benchmarks, and Alpha Cloud status.
- [PHASE_3_EXECUTION_PLAN.md](PHASE_3_EXECUTION_PLAN.md) — Phase 3 execution plan (completed).
- [PHASE_3_REPORT.md](PHASE_3_REPORT.md) — Phase 3 implementation report, 10k/100k/1M benchmarks, and Git SHA-256 backup/investigation.
- [PHASE_4_EXECUTION_PLAN.md](PHASE_4_EXECUTION_PLAN.md) — Phase 4 execution plan (completed).
- [PHASE_4_REPORT.md](PHASE_4_REPORT.md) — Phase 4 implementation report (durable transfer engine, `backon`, `indicatif`, safe `move`).
- [PHASE_5_EXECUTION_PLAN.md](PHASE_5_EXECUTION_PLAN.md) — Phase 5 execution plan (completed).
- [PHASE_5_REPORT.md](PHASE_5_REPORT.md) — Phase 5 implementation report (`Iced 0.14.0` desktop app, `rfd`, 16.52 MiB binary).
- [PHASE_6_EXECUTION_PLAN.md](PHASE_6_EXECUTION_PLAN.md) — Phase 6 execution plan (smart storage pooling & dedup; awaiting owner approval).

## Product (`docs/product/`)

- [VISION.md](product/VISION.md)
- [PRODUCT_REQUIREMENTS.md](product/PRODUCT_REQUIREMENTS.md)
- [USER_PERSONAS.md](product/USER_PERSONAS.md)
- [USE_CASES.md](product/USE_CASES.md)
- [FEATURE_MATRIX.md](product/FEATURE_MATRIX.md)
- [MVP_SCOPE.md](product/MVP_SCOPE.md)
- [COMPETITOR_ANALYSIS.md](product/COMPETITOR_ANALYSIS.md)
- [PRODUCT_ROADMAP.md](product/PRODUCT_ROADMAP.md)
- [SUCCESS_METRICS.md](product/SUCCESS_METRICS.md)

## Architecture (`docs/architecture/`)

- [SYSTEM_ARCHITECTURE.md](architecture/SYSTEM_ARCHITECTURE.md)
- [WORKSPACE_STRUCTURE.md](architecture/WORKSPACE_STRUCTURE.md)
- [COMPONENT_BOUNDARIES.md](architecture/COMPONENT_BOUNDARIES.md)
- [PROVIDER_INTERFACE.md](architecture/PROVIDER_INTERFACE.md)
- [STORAGE_ROUTER.md](architecture/STORAGE_ROUTER.md)
- [VIRTUAL_FILESYSTEM.md](architecture/VIRTUAL_FILESYSTEM.md)
- [METADATA_SCHEMA.md](architecture/METADATA_SCHEMA.md)
- [SEARCH_ARCHITECTURE.md](architecture/SEARCH_ARCHITECTURE.md)
- [TRANSFER_ENGINE.md](architecture/TRANSFER_ENGINE.md)
- [STORAGE_POOLING.md](architecture/STORAGE_POOLING.md)
- [SYNC_ENGINE.md](architecture/SYNC_ENGINE.md)
- [CACHE_STRATEGY.md](architecture/CACHE_STRATEGY.md)
- [OFFLINE_ARCHITECTURE.md](architecture/OFFLINE_ARCHITECTURE.md)
- [STREAMING_ARCHITECTURE.md](architecture/STREAMING_ARCHITECTURE.md)
- [ERROR_HANDLING.md](architecture/ERROR_HANDLING.md)
- [RECOVERY_ARCHITECTURE.md](architecture/RECOVERY_ARCHITECTURE.md)

## Engineering (`docs/engineering/`)

- [EXPLORER_REPOSITORY_RESEARCH.md](engineering/EXPLORER_REPOSITORY_RESEARCH.md) — verified upstream clones and selective reuse decisions.
- [FILE_INTELLIGENCE_PROGRESS.md](audit/FILE_INTELLIGENCE_PROGRESS.md) — current universal explorer implementation evidence and remaining scope.

- [ENVIRONMENT_SETUP.md](engineering/ENVIRONMENT_SETUP.md)
- [ENVIRONMENT_AUDIT.md](engineering/ENVIRONMENT_AUDIT.md)
- [TECHNOLOGY_STACK.md](engineering/TECHNOLOGY_STACK.md)
- [DEPENDENCY_MATRIX.md](engineering/DEPENDENCY_MATRIX.md)
- [OPEN_SOURCE_REUSE_PLAN.md](engineering/OPEN_SOURCE_REUSE_PLAN.md)
- [SKILLS_INVENTORY.md](engineering/SKILLS_INVENTORY.md)
- [CODING_STANDARDS.md](engineering/CODING_STANDARDS.md)
- [RUST_GUIDELINES.md](engineering/RUST_GUIDELINES.md)
- [ASYNC_GUIDELINES.md](engineering/ASYNC_GUIDELINES.md)
- [API_CONVENTIONS.md](engineering/API_CONVENTIONS.md)
- [GIT_WORKFLOW.md](engineering/GIT_WORKFLOW.md)
- [CI_CD.md](engineering/CI_CD.md)
- [CLI_REFERENCE.md](engineering/CLI_REFERENCE.md)
- [DEVELOPMENT_WORKFLOW.md](engineering/DEVELOPMENT_WORKFLOW.md)
- [TECHNICAL_DEBT.md](engineering/TECHNICAL_DEBT.md)
- [RISK_REGISTER.md](engineering/RISK_REGISTER.md)

## Security (`docs/security/`)

- [THREAT_MODEL.md](security/THREAT_MODEL.md)
- [SECURITY_ARCHITECTURE.md](security/SECURITY_ARCHITECTURE.md)
- [AUTHENTICATION.md](security/AUTHENTICATION.md)
- [CREDENTIAL_STORAGE.md](security/CREDENTIAL_STORAGE.md)
- [ENCRYPTION.md](security/ENCRYPTION.md)
- [DATA_PRIVACY.md](security/DATA_PRIVACY.md)
- [PROVIDER_PERMISSIONS.md](security/PROVIDER_PERMISSIONS.md)
- [SUPPLY_CHAIN_SECURITY.md](security/SUPPLY_CHAIN_SECURITY.md)
- [DATA_INTEGRITY.md](security/DATA_INTEGRITY.md)
- [INCIDENT_RESPONSE.md](security/INCIDENT_RESPONSE.md)
- [OAUTH_VERIFICATION_PLAN.md](security/OAUTH_VERIFICATION_PLAN.md)

## Providers (`docs/providers/`)

- [PROVIDER_OVERVIEW.md](providers/PROVIDER_OVERVIEW.md)
- [CAPABILITY_MATRIX.md](providers/CAPABILITY_MATRIX.md)
- [GOOGLE_DRIVE.md](providers/GOOGLE_DRIVE.md)
- [GOOGLE_DRIVE_SETUP.md](providers/GOOGLE_DRIVE_SETUP.md)
- [ONEDRIVE.md](providers/ONEDRIVE.md)
- [DROPBOX.md](providers/DROPBOX.md)
- [LOCAL_FILESYSTEM.md](providers/LOCAL_FILESYSTEM.md)
- [ALPHA_CLOUD.md](providers/ALPHA_CLOUD.md)
- [WEBDAV.md](providers/WEBDAV.md)
- [WEBDAV_SETUP.md](providers/WEBDAV_SETUP.md)
- [SFTP.md](providers/SFTP.md)
- [SMB.md](providers/SMB.md)
- [S3_COMPATIBLE.md](providers/S3_COMPATIBLE.md)
- [ADDING_NEW_PROVIDERS.md](providers/ADDING_NEW_PROVIDERS.md)

## Performance (`docs/performance/`)

- [PERFORMANCE_TARGETS.md](performance/PERFORMANCE_TARGETS.md)
- [PHASE_1_BENCHMARKS.md](performance/PHASE_1_BENCHMARKS.md)
- [PHASE_2_BENCHMARKS.md](performance/PHASE_2_BENCHMARKS.md)
- [PHASE_3_BENCHMARKS.md](performance/PHASE_3_BENCHMARKS.md)
- [BENCHMARK_PLAN.md](performance/BENCHMARK_PLAN.md)
- [MEMORY_BUDGET.md](performance/MEMORY_BUDGET.md)
- [CPU_BUDGET.md](performance/CPU_BUDGET.md)
- [NETWORK_OPTIMIZATION.md](performance/NETWORK_OPTIMIZATION.md)
- [DATABASE_OPTIMIZATION.md](performance/DATABASE_OPTIMIZATION.md)
- [LARGE_FILE_HANDLING.md](performance/LARGE_FILE_HANDLING.md)
- [PROFILING_GUIDE.md](performance/PROFILING_GUIDE.md)
- [SCALABILITY_PLAN.md](performance/SCALABILITY_PLAN.md)

## Design & UX (`docs/design/`)

- [DESIGN_SYSTEM.md](design/DESIGN_SYSTEM.md)
- [INFORMATION_ARCHITECTURE.md](design/INFORMATION_ARCHITECTURE.md)
- [SCREEN_INVENTORY.md](design/SCREEN_INVENTORY.md)
- [USER_FLOWS.md](design/USER_FLOWS.md)
- [ACCESSIBILITY.md](design/ACCESSIBILITY.md)
- [RESPONSIVE_LAYOUT.md](design/RESPONSIVE_LAYOUT.md)
- [INTERACTION_GUIDELINES.md](design/INTERACTION_GUIDELINES.md)
- [ERROR_STATES.md](design/ERROR_STATES.md)

## Testing (`docs/testing/`)

- [TEST_STRATEGY.md](testing/TEST_STRATEGY.md)
- [UNIT_TEST_PLAN.md](testing/UNIT_TEST_PLAN.md)
- [INTEGRATION_TEST_PLAN.md](testing/INTEGRATION_TEST_PLAN.md)
- [PROVIDER_CONTRACT_TESTS.md](testing/PROVIDER_CONTRACT_TESTS.md)
- [PERFORMANCE_TEST_PLAN.md](testing/PERFORMANCE_TEST_PLAN.md)
- [SECURITY_TEST_PLAN.md](testing/SECURITY_TEST_PLAN.md)
- [FAILURE_RECOVERY_TESTS.md](testing/FAILURE_RECOVERY_TESTS.md)
- [PLATFORM_TEST_MATRIX.md](testing/PLATFORM_TEST_MATRIX.md)
- [RELEASE_ACCEPTANCE_TESTS.md](testing/RELEASE_ACCEPTANCE_TESTS.md)

## Release (`docs/release/`)

- [RELEASE_STRATEGY.md](release/RELEASE_STRATEGY.md)
- [PACKAGING.md](release/PACKAGING.md)
- [RUSTYARD_PUBLICATION.md](release/RUSTYARD_PUBLICATION.md)
- [GITHUB_RELEASES.md](release/GITHUB_RELEASES.md)
- [VERSIONING.md](release/VERSIONING.md)
- [LICENSE_COMPLIANCE.md](release/LICENSE_COMPLIANCE.md)
- [PRIVACY_POLICY_REQUIREMENTS.md](release/PRIVACY_POLICY_REQUIREMENTS.md)
- [RELEASE_CHECKLIST.md](release/RELEASE_CHECKLIST.md)

## Architecture Decision Records (`docs/decisions/`)

- [README.md](decisions/README.md)
- [ADR_0001_RUST.md](decisions/ADR_0001_RUST.md)
- [ADR_0002_STORAGE_ABSTRACTION.md](decisions/ADR_0002_STORAGE_ABSTRACTION.md)
- [ADR_0003_NATIVE_UI.md](decisions/ADR_0003_NATIVE_UI.md)
- [ADR_0004_METADATA_DATABASE.md](decisions/ADR_0004_METADATA_DATABASE.md)
- [ADR_0005_SEARCH_ENGINE.md](decisions/ADR_0005_SEARCH_ENGINE.md)
- [ADR_0006_CREDENTIAL_STORAGE.md](decisions/ADR_0006_CREDENTIAL_STORAGE.md)
- [ADR_0007_STORAGE_POOLING.md](decisions/ADR_0007_STORAGE_POOLING.md)
- [ADR_0008_CROSS_PLATFORM_STRATEGY.md](decisions/ADR_0008_CROSS_PLATFORM_STRATEGY.md)
- [ADR_0009_LICENSE_SELECTION.md](decisions/ADR_0009_LICENSE_SELECTION.md)
- [ADR_0010_FILESYSTEM_MOUNTING.md](decisions/ADR_0010_FILESYSTEM_MOUNTING.md)
