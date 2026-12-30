# Feature completeness matrix

Codes: **A** implemented and locally verified; **B** implemented but insufficiently tested; **C** partial; **E** engine only; **H** missing; **I** blocked by external verification; **J** intentionally deferred. Verification means the evidence named in the row, not a production guarantee.

| Feature | Status | Evidence and remaining limit |
| --- | --- | --- |
| Local folder connection and file operations | B | CLI and desktop call `drivequilt_storage::LocalFsProvider`; `crates/drivequilt_storage/tests/regression.rs` and CLI integration tests exercise temp folders. Clean installation and UI interaction remain unverified. |
| Unified namespace | C | `StorageRegistry` routes `/provider/path`; no virtual pool namespace in either app. |
| Google Drive account and operations | I | `gdrive.rs`, OAuth/keyring code, and `cloud_mock_tests.rs` exist. Live consent, account lifecycle, quotas, and rate limits are not verified here. |
| WebDAV / Alpha Cloud | I | OpenDAL WebDAV adapter and mock server tests; no controlled live server verification here. Alpha Cloud is a WebDAV configuration, not a separately verified adapter. |
| OneDrive / Dropbox / S3 / SFTP / FTP / HTTP | C | Provider constructors and capability tests exist in `drivequilt_storage`; not all have live CRUD contract coverage or desktop setup flows. HTTP is read-only; FTP requires plaintext opt-in. |
| SMB, Box, MEGA, pCloud | J | No working adapter in workspace. |
| SQLite metadata, offline cache, FTS5 search | B | `drivequilt_metadata`, `drivequilt_search`, CLI and desktop wiring; tests and prior synthetic benchmarks exist. Current 1M record/restart behavior has not been independently rerun in this audit. |
| Queued cross-provider transfer | B | `drivequilt_transfer` is app-connected and has integration tests. Journal error and destination commit findings appear in `ISSUE_REGISTER.md`; large interrupted cloud transfers remain unverified. |
| Storage pool placement and protection | E | `drivequilt_pool` has router/store/tests; neither app depends on it. |
| Sync and backup | E | `drivequilt_sync` has planner/engine/store/tests; neither app depends on it. Persistence safety findings appear in `ISSUE_REGISTER.md`. |
| Client-side encryption | E | `drivequilt_crypto` implements a vault and chunked format with tests; neither app depends on it. No user vault workflow or recovery drill verified. |
| Media streaming | E | `drivequilt_stream` has a loopback server and tests; neither app depends on it. |
| Virtual drive mount | H | No mount crate or OS driver integration. |
| Installer and reproducible platform packages | C | Release workflow builds a CLI binary and attests it; it does not package the desktop app or create the documented archives. |

The older `docs/product/FEATURE_MATRIX.md` labels all rows “Planned” and does not reflect current implementation. This matrix is the current source-based inventory.
