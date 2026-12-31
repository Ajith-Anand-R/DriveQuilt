# Architecture Decision Records (ADRs)

| ADR | Title | Status |
| --- | --- | --- |
| [ADR-0001](ADR_0001_RUST.md) | Rust (Edition 2024) as Core Language | Accepted |
| [ADR-0002](ADR_0002_STORAGE_ABSTRACTION.md) | Apache OpenDAL Behind Capability Facade | Accepted |
| [ADR-0003](ADR_0003_NATIVE_UI.md) | Iced as Primary Native Desktop UI | Proposed (Re-verify in Phase 5) |
| [ADR-0004](ADR_0004_METADATA_DATABASE.md) | SQLite (`rusqlite` bundled-full) for Metadata | **Finalized (Owner Confirmed)** |
| [ADR-0005](ADR_0005_SEARCH_ENGINE.md) | SQLite FTS5 Finalized (Tantivy Only If Needed) | **Finalized (Owner Confirmed)** |
| [ADR-0006](ADR_0006_CREDENTIAL_STORAGE.md) | OS Credential Vaults via `keyring` | Accepted |
| [ADR-0007](ADR_0007_STORAGE_POOLING.md) | Whole-File Pooling Without Default Splitting | Accepted |
| [ADR-0008](ADR_0008_CROSS_PLATFORM_STRATEGY.md) | Windows-Primary, Cross-Platform Core | Accepted |
| [ADR-0009](ADR_0009_LICENSE_SELECTION.md) | Dual License (`MIT OR Apache-2.0`) | **Finalized (Owner Approved)** |
| [ADR-0010](ADR_0010_FILESYSTEM_MOUNTING.md) | Optional Isolated Virtual Drive Mounting | Accepted (Phase 11) |
| [ADR-0011](ADR_0011_NATIVE_PLATFORM_ENGINES.md) | Isolated Native Platform Engines (RustyFiles & Glint Source Reuse) | Accepted (Owner Authorized) |
