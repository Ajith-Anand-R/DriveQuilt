# Component Boundaries

## Dependency DAG

```mermaid
flowchart BT
    CORE["nexus_core (pure)"]
    CFG["nexus_config"]
    AUTH["nexus_auth"]
    CRYPTO["nexus_crypto"]
    STORE["nexus_storage"]
    META["nexus_metadata"]
    SEARCH["nexus_search"]
    POOL["nexus_pool"]
    XFER["nexus_transfer"]
    SYNC["nexus_sync"]
    STREAM["nexus_stream"]
    MOUNT["nexus_mount (optional)"]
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

1. **`nexus_core` has zero I/O crates:** No `tokio`, `reqwest`, `opendal`, `rusqlite`, `keyring`, or `iced`. Only data types (`serde`, `uuid`, `time`, `thiserror`).
2. **Provider logic stays in `nexus_storage`:** Provider-specific quirks (e.g., Google Drive `fileId`, S3 eventual consistency, Dropbox case-insensitivity) must be normalized inside adapter modules.
3. **Secrets stay in `nexus_auth`:** Other crates handle opaque `AccountId` references and short-lived scoped auth callbacks—never raw refresh tokens.
4. **UI is thin:** `apps/desktop` holds view state and sends typed commands; it never builds SQL queries, constructs HTTP requests, or performs blocking disk I/O.
5. **Optional native drivers isolated:** `nexus_mount` is never a default dependency of `cli` or `desktop`.
