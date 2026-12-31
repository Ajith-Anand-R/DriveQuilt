# ADR-0010: Supervised Loopback `rclone` RC Integration

- **Status:** Accepted
- **Date:** 2026-12-31
- **Context:** DriveQuilt uses Apache OpenDAL (`0.60.0`) as its native Rust storage backbone (ADR-0002), which covers S3, R2, B2, OneDrive, Dropbox, WebDAV, SFTP, FTP, HTTP, and local storage with zero external binaries. However, users also need access to `rclone`'s 70+ cloud backends (e.g., Mega, pCloud, Proton Drive, Box, Koofr, Jottacloud, Yandex, Azure Blob, GCS) and battle-tested bulk sync/check tooling without violating `unsafe_code = "forbid"` or storing plaintext credentials.
- **Alternatives Considered:**
  1. **C FFI (`librclone.so/.dll`) via `libloading`:** Requires `unsafe` Rust, complicates cross-platform builds, and crashes the host process if Go panics. Rejected.
  2. **Ad-hoc CLI subprocess per file operation:** High process-spawn overhead, awkward streaming, fragile stdout parsing, and leaks secrets if passed on CLI args. Rejected.
  3. **Writing `rclone.conf` to disk:** Violates DriveQuilt's zero-plaintext-token security rule. Rejected.
- **Selected Approach:**
  - Keep **Apache OpenDAL** as the primary native backend (ADR-0002 remains in effect).
  - Add an optional, lazy, supervised **loopback-only `rclone rcd` bridge** in `drivequilt_storage::rclone`:
    - Pure safe Rust (`unsafe_code = "forbid"`) with **zero new Cargo dependencies**.
    - Binds strictly to `127.0.0.1:<ephemeral_port>` with **per-session CSPRNG HTTP Basic Auth** (never `--rc-no-auth`).
    - Disables system proxies (`.no_proxy()`) for loopback RC traffic.
    - Passes `--config NUL` (Windows) / `--config /dev/null` (Unix) so `rclone` runs **100% in memory** with zero plaintext config files on disk.
    - Injects backend secrets strictly at runtime from `drivequilt_auth::CredentialStore` (OS keyring).
    - Redacts credentials and secret option values from all error strings.
    - Shares a single lazy `SharedRcloneDaemon` across all configured `rclone` providers and terminates cleanly via `core/quit` + child reap.
    - Implements the full `StorageProvider` trait (including range-capable streaming downloads via `--rc-serve`, capability detection via `operations/fsinfo`, quota via `operations/about`, and bounded-memory staged uploads via `operations/copyfile`).
  - Pin upstream `rclone` source builds to `v1.75.2` (`be8d6044eacb843b74d335db0c5fbe09222031fe`, MIT) via `scripts/build_rclone.ps1` and `scripts/build_rclone.sh` instead of committing Go sources or binaries into git.
- **Consequences:** Full 70+ cloud provider reach + native `rclone` `sync/copy`, `sync/sync`, and `operations/check` engine option for backups, while maintaining `unsafe_code = "forbid"`, zero plaintext secrets, clean `cargo deny check`, and zero startup cost when no `rclone` backend is configured.
