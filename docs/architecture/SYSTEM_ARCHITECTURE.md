# System Architecture

> **Target architecture, not a current implementation diagram.** The CLI and desktop now depend on auth, storage, metadata, search, transfer, pool, sync, stream and crypto. `drivequilt_config` and `drivequilt_mount` remain target-only components. See the [current architecture audit](../audit/FINAL_PRODUCT_AUDIT.md) for release limits and [file intelligence progress](../audit/FILE_INTELLIGENCE_PROGRESS.md) for the new metadata-backed copy lookup.

## High-Level Diagram

```mermaid
flowchart TD
    UI["Desktop UI (Iced — Phase 5)"]
    CLI["CLI (Clap — Phase 1)"]
    API["Loopback Stream API (Axum — Phase 8)"]
    MOUNT["Virtual Drive Mount (WinFsp/FUSE — Phase 11, optional)"]

    CORE["Application Services & Storage Router"]
    POOL["Pool Policy Engine (drivequilt_pool)"]
    XFER["Transfer Engine & Scheduler (drivequilt_transfer)"]
    SEARCH["Search Engine (SQLite FTS5 / Tantivy opt.)"]
    SYNC["Sync & Backup Engine (drivequilt_sync)"]
    CRYPTO["Client-Side Crypto (drivequilt_crypto)"]
    META["Metadata DB (SQLite WAL — drivequilt_metadata)"]
    AUTH["OAuth2 + OS Keyring (drivequilt_auth)"]
    STORE["Capability-Based Storage Facade (drivequilt_storage)"]
    ODAL["Apache OpenDAL 0.60"]

    UI --> CORE
    CLI --> CORE
    API --> CORE
    MOUNT --> CORE

    CORE --> POOL
    CORE --> XFER
    CORE --> SEARCH
    CORE --> SYNC
    XFER --> CRYPTO
    XFER --> STORE
    SEARCH --> META
    SYNC --> XFER
    SYNC --> META
    POOL --> META
    AUTH --> STORE
    STORE --> ODAL

    ODAL --> P1["Google Drive / OneDrive / Dropbox"]
    ODAL --> P2["Alpha Cloud / WebDAV / SFTP / SMB"]
    ODAL --> P3["Local Disk / USB / HDD / SD"]
    ODAL --> P4["S3 / R2 / B2 / GCS / Azure Blob"]
```

## Architectural Principles

1. **Strict Layering:** UI (`apps/desktop`) and CLI (`apps/cli`) never call provider SDKs or SQLite directly; they invoke async application services backed by domain types in `drivequilt_core`.
2. **Non-Blocking UI:** All filesystem, network, hashing, and database operations execute on dedicated Tokio/blocking worker pools. UI threads only render view state and dispatch messages.
3. **Single Source of Truth for Local State:** SQLite (WAL mode) owns metadata catalog, transfer journal, sync state, and pool placement manifests. Loss of the local DB never renders ordinary unencrypted remote files inaccessible.
4. **Capability-Aware Abstraction:** Every provider reports exact capabilities (`read`, `write`, `range_read`, `multipart`, `server_side_copy`, `quota`, etc.). Missing capabilities trigger explicit fallbacks or clear `UnsupportedCapability` errors.
5. **Fault Isolation:** Provider disconnects, expired tokens, rate limits, or slow mounts never crash or freeze unrelated providers.
6. **Whole-File Integrity by Default:** Ordinary files remain intact on one provider (or replicated whole in Protection Mode). No silent cross-account striping.

## Normal Operation Flow (Cross-Provider Copy)

1. UI/CLI submits a transfer request with source `(account_id, entry_id/path)` and destination `(account_id, target_path)`.
2. Transfer engine validates provider capabilities, estimates quota impact, and writes a durable `queued` journal row.
3. Scheduler acquires a concurrency slot respecting global and per-provider rate limits.
4. Engine either executes a server-side copy (same provider & supported) or streams bytes through a bounded buffer while computing BLAKE3 digest incrementally.
5. Destination commit is verified (size + checksum where available), journal transitions to `completed`, and metadata index updates atomically.
6. For `move`, the source is deleted **only** after step 5 succeeds durably.

## Failure Scenarios & Responses

- **Network drop mid-transfer:** Journal retains state + resumable session URI (if supported); scheduler retries with jittered exponential backoff or pauses cleanly.
- **App crash:** Startup recovery scans non-terminal journal rows (`running`, `verifying`), reconciles partial artifacts, and resumes or re-queues safely.
- **Quota exhausted:** Pre-flight check warns; runtime `InsufficientQuota` pauses affected job without deleting source or stalling other providers.
- **Auth expired:** Token refresh runs once under a per-account mutex; if refresh fails, account transitions to `NeedsReauth` and dependent jobs pause cleanly.
