# Component Boundaries

> **Target dependency graph.** `drivequilt_config` and `drivequilt_mount` are not workspace members. Pool, sync, stream and crypto are now dependencies of both apps. Content identity is implemented inside the existing metadata crate, which already owns provider-backed indexing; cached lookup and streaming verification are separate APIs. See the [current audit](../audit/FINAL_PRODUCT_AUDIT.md) for the actual runtime graph.

## Dependency DAG

```mermaid
flowchart BT
    CORE["drivequilt_core (pure)"]
    CFG["drivequilt_config"]
    AUTH["drivequilt_auth"]
    CRYPTO["drivequilt_crypto"]
    STORE["drivequilt_storage"]
    META["drivequilt_metadata"]
    SEARCH["drivequilt_search"]
    POOL["drivequilt_pool"]
    XFER["drivequilt_transfer"]
    SYNC["drivequilt_sync"]
    STREAM["drivequilt_stream"]
    MOUNT["drivequilt_mount (optional)"]
    CLI["apps/cli"]
    GUI["apps/desktop"]

    CFG --> CORE
    AUTH --> CORE
    CRYPTO --> CORE
    STORE --> CORE
    STORE --> AUTH
    META --> CORE
    SEARCH --> CORE
    SEARCH --> META
    POOL --> CORE
    POOL --> META
    XFER --> CORE
    XFER --> STORE
    XFER --> META
    XFER --> CRYPTO
    SYNC --> CORE
    SYNC --> META
    SYNC --> XFER
    STREAM --> CORE
    STREAM --> STORE
    STREAM --> XFER
    MOUNT --> CORE
    MOUNT --> STORE
    MOUNT --> META
    CLI --> CORE
    CLI --> STORE
    CLI --> XFER
    CLI --> SEARCH
    CLI --> POOL
    CLI --> SYNC
    GUI --> CORE
    GUI --> STORE
    GUI --> XFER
    GUI --> SEARCH
    GUI --> POOL
    GUI --> SYNC
    GUI --> STREAM
```

## Strict Rules

1. **`drivequilt_core` has zero I/O crates:** No `tokio`, `reqwest`, `opendal`, `rusqlite`, `keyring`, or `iced`. Only data types (`serde`, `uuid`, `time`, `thiserror`).
2. **Provider logic stays in `drivequilt_storage`:** Provider-specific quirks (e.g., Google Drive `fileId`, S3 eventual consistency, Dropbox case-insensitivity) must be normalized inside adapter modules.
3. **Secrets stay in `drivequilt_auth`:** Other crates handle opaque `AccountId` references and short-lived scoped auth callbacks—never raw refresh tokens.
4. **UI is thin:** `apps/desktop` holds view state and sends typed commands; it never builds SQL queries, constructs HTTP requests, or performs blocking disk I/O.
5. **Optional native drivers isolated:** `drivequilt_mount` is never a default dependency of `cli` or `desktop`.
