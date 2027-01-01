# Changelog

All notable changes to DriveQuilt will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project intends to adhere to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) starting at `0.1.0`.

## [Unreleased]

## [0.1.1] - 2027-01-01

### Fixed

- Build the Linux release on Ubuntu 24.04 so its binaries do not require the newer GLIBC 2.43 from Ubuntu 26.04. The release workflow checks dynamic loading for both executables from the packaged archive and runs the packaged CLI version command before attesting and publishing.
- Update locked `zbus` and `zbus_macros` to `5.19.3`, addressing RustSec advisory `RUSTSEC-2026-0752`.

### Changed

- Present DriveQuilt as a unified local and cloud storage workspace in the README. Live cloud provider behavior remains unverified.

## [0.1.0] - 2026-12-31

Experimental public preview with portable CLI and desktop builds, immutable versioned local backups, recovery snapshots, and RustyFiles add-on packaging. Cloud provider behavior has not been verified with live accounts. Remote no-replace and safe source-removal contracts remain incomplete; do not rely on destructive operations for important data. Packages are unsigned and macOS builds are not notarized.

### Fixed

- The macOS filesystem watcher now reports edits as modifications and discards
  buffered writes on deletion, preventing duplicate file creation events.

- Glint search now returns native paths for nested files on Linux and macOS,
  preserving literal backslashes in Unix filenames.
- The desktop app polls tray actions only on Windows.

### Beta Optimization, System Tray, Graphical `rclone` Onboarding & Failure Verification (2026-12-31)

- **Idle Memory & CPU Fix (`tiny-skia` default):** Removed `"wgpu"` from default `iced` features
  in root `Cargo.toml` and exposed optional `gpu = ["iced/wgpu"]` in `apps/desktop/Cargo.toml`.
  Reduced release idle working set from `189.24 MiB` → `48.27 MiB` (`−74.5%`), private bytes from
  `273.50 MiB` → `31.41 MiB` (`−88.5%`), idle CPU (`10 s`) from `0.203 s` → `0.016 s` (`−92.1%`),
  and binary size from `33.66 MiB` → `29.02 MiB` (`−4.64 MiB`).
- **Optional Windows System Tray (`apps/desktop/src/tray.rs`):** Added zero-`unsafe`
  `tray-icon 0.29.0` support (`MIT OR Apache-2.0`, `thread_local!` for `!Send` UI handles) with
  `close_to_tray` preference in **Settings**, live status label, **Open DriveQuilt**,
  **Open Protection Mode**, **Pause / Resume Protection**, and **Exit DriveQuilt**.
- **60-Second Quick Protect Wizard (`apps/desktop/src/views/protection.rs`):** Added one-card
  onboarding flow (`Choose local folder` → `Destination provider ID` → `15m / Hourly / Daily` →
  `Protect Now`) plus header **Pause / Resume Protection** toggle.
- **Graphical `rclone` Onboarding & Reconnect (`apps/desktop/src/rclone_backend.rs`, `views/storage.rs`):**
  Added **rclone (70+ Clouds)** quick-add tile with dynamic backend discovery, filter input,
  non-secret `key=value` options, OS keyring secret storage (zero plaintext in `config.toml`), and
  **Reconnect** credential update modal for existing `rclone` accounts.
- **Failure-Case & Scale Test Suite (`crates/drivequilt_sync/tests/failure_cases.rs`):** Added 5
  integration tests covering cancelled backup recovery, unwritable destination preservation,
  removable drive disconnect/retry/reconnect, concurrent edits preserving previous snapshot, and
  200-file snapshot/prune/restore with `BLAKE3` verification (**5/5 pass**).
- **RustyFiles Add-on Lifecycle & Clean Sidecar Verification:** Verified local catalogue
  (`local-addons.json`), live atomic `look.json` swaps (`51.59 MiB` flat WS), single-instance
  second launches, `--uninstall` teardown preserving `dataDir`, `0.1.0 → 0.1.1` upgrade survival,
  and sidecar `rclone.exe` auto-discovery (`v1.75.2-DEV`, `in-memory (NUL)`).

### Supervised `rclone` Integration & Automatic Backup/Recovery Engine (2026-12-31)

- **Supervised Loopback `rclone` RC Bridge (`ADR-0010`):**
  - Added `drivequilt_storage::rclone` (`discovery`, `rc`, `provider`) in pure safe Rust
    (`unsafe_code = "forbid"`, zero new Cargo dependencies).
  - Launches `rclone rcd` bound strictly to `127.0.0.1:<ephemeral_port>` with per-session CSPRNG
    Basic Auth, `.no_proxy()`, and `--config NUL|/dev/null` (zero plaintext token files on disk).
  - Added `ProviderKind::Rclone` (`drivequilt_core`) and `RcloneProviderConfig` (`config.toml`
    `schema_version = 4`, still reads `v1`–`v4` seamlessly) with secrets strictly in the OS keyring.
  - Added lazy `SharedRcloneDaemon` in `load_configured_registry`, pinned reproducible build
    scripts (`scripts/build_rclone.ps1`, `scripts/build_rclone.sh`) targeting `rclone v1.75.2`
    (`be8d6044eacb843b74d335db0c5fbe09222031fe`, MIT), and live integration tests.
- **Automatic Backup & Recovery Engine (`drivequilt_metadata` migration `0006` + `drivequilt_sync`):**
  - Added SQLite tables `backup_schedules`, `backup_snapshots`, `backup_snapshot_entries`, and
    `backup_restore_runs` (`LATEST_SCHEMA_VERSION = 6`).
  - Added `BackupRecoveryStore`, `BackupEngineBackend` (`native` | `rclone`), immutable snapshot
    cataloging with canonical `manifest_blake3`, deep `BLAKE3` integrity verification (detecting
    missing files, size drift, and bit-rot), safe retention pruning (always retains >= 1 snapshot),
    and verified full/selective restore with path-traversal protection and `rename`/`skip`/`overwrite`
    conflict handling.
  - Added `BackupScheduler` with timer scheduling, debounced watcher triggers, single-flight
    per-pair locking, exponential retry backoff, and honest `DeletionGuard` pause handling.
- **CLI & Desktop UI Wiring:**
  - Added CLI commands `rclone {status,backends}`, `provider add-rclone`, and
    `sync {schedule,unschedule,schedules,daemon,snapshots,snapshot-create,snapshot-verify,snapshot-prune,restore,restores}`.
  - Upgraded Desktop **Sync & Backup** view with live `rclone` status badge, **Schedule** editor
    modal, **Recovery Snapshots** list, **Verify** (BLAKE3), **Prune**, and **Restore…** modal.

### Release Candidate Completion Pass (2026-12-31)

- **Phase 1 — Correctness & Safety (`3bc67d5`):**
  - Fixed `CloseExplorerTab` index bug when closing a preceding tab and preserved history across
    `NewExplorerTab`; added comprehensive regression tests.
  - Hardened `drivequilt_native_ops::win::fastcopy`: stages full-`BLAKE3` copies, removes newly
    created partial files on failure/cancel, propagates non-cross-volume move errors (instead of
    falling through to copy+delete), refuses recursive cross-volume moves of reparse points, and
    prevents cross-volume directory moves from deleting skipped source entries.
  - Hardened Recycle Bin restore against dangling symlink overwrites (`symlink_metadata`).
  - Added integration tests for bulk rename swap/undo, move conflict policies, junction deletion
    safety, Recycle Bin move/list/restore + conflict guard, and locked-file move handling.
- **Phase 2 — Universal Explorer & Engine Wiring (`64b9f60`):**
  - Added **dual-pane browsing** (`apps/desktop/src/dual_pane.rs`) with independent tabs, history,
    selection, sorting, scroll state, `Ctrl+Shift+D` toggle, `F6` pane switch, and symmetric
    cross-pane `Copy`/`Move` backed by `drivequilt_transfer` (default single-pane preserved).
  - Implemented **automatic background Glint snapshot loading on startup** under
    `%LOCALAPPDATA%\DriveQuilt\glint_snapshots\` with corruption cleanup and >24h staleness
    reconciliation, plus persisted **storage growth history** (`growth_history.toml`).
  - Wired **on-demand `BLAKE3` checksums**, **folder-size analysis drill-down**, **multi-format
    archive creation (`ZIP`, `7z`, `tar.zst`)**, and **archive editing (`Add`, `Mkdir`, `Delete`)**
    inside `ArchiveBrowser` via vendored `rf-archive`.
- **Phase 6 — Windows Packaging & Metadata (`4909b46`):**
  - Added zero-dependency `apps/desktop/build.rs` embedding multi-resolution quilt `.ico` and
    `VERSIONINFO` metadata via Windows SDK `rc.exe`.
  - Added `packaging/windows/DriveQuilt.iss` (Inno Setup 6), `Install-DriveQuilt.ps1` (per-user
    zero-tool installer/uninstaller), and `INSTALL.md` (unsigned RC disclosure + SHA-256 steps).
  - Built portable archive `dist/DriveQuilt-0.1.0-alpha.5-x86_64-pc-windows-msvc-portable.zip`
    with `dist/SHA256SUMS.txt` and all `vendor-licenses/`.

### Final Product Completion Pass: Favorites, Clipboard, Tabs, ACL Properties & Treemap Drill-Down (2026-12-31)

- **Persisted Favorites / Bookmarks** (`apps/desktop/src/{backend,state,views/explorer,views/mod}.rs`):
  added `favorites` to `UiPreferences` (`ui_prefs.toml`), toolbar Pin/Unpin toggle, and sidebar
  `FAVORITES` section with one-click navigation.
- **In-app Explorer Clipboard (`Ctrl+C`/`Ctrl+X`/`Ctrl+V`)**: copies/moves selected entries via
  real `drivequilt_transfer` queue jobs with context menu entries and dynamic toolbar Paste button.
- **Tabbed Explorer Browsing (`Ctrl+T`)**: independent `ExplorerTab` state (`path`, `back`,
  `forward`), tab bar with `+`/`×` controls, and switch/close handling.
- **Read-only Windows Owner & ACL properties**: wired vendored `rf_win_ops::security::read` via
  `native_backend::read_local_security_summary` into the Explorer Details panel.
- **Interactive Analytics treemap drill-down**: folder treemap tiles trigger
  `Message::AnalyzePath(path)` for direct subdirectory analysis.
- **Glint `FolderHistory` UI**: added **Recently Visited Folders** one-click chips to Recent Files.
- Added unit test `favorites_tabs_and_clipboard_state_transitions_work`.

### Complete Functional Integration, Watcher Lifecycle & Adaptive Perf Routing (2026-12-31)

- Added **[docs/CAPABILITY_MATRIX.md](docs/CAPABILITY_MATRIX.md)** mapping every vendored
  RustyFiles, Glint, Spacedrive, OpenDAL, and `trash` capability plus Czkawka/Rclone/FreeFileSync
  evaluations and full classification of all 24 original upstream test failures.
- **Fixed all 3 Windows test failures in `vendor/sd-fs-watcher` (now 36/36 passing)** and
  restored all 20 MIT `rars`-generated `rf-archive` test fixture files verbatim.
- **Implemented continuous Spacedrive `FsWatcher` lifecycle** (`apps/desktop/src/watcher.rs`)
  with live background monitoring, debounced Explorer auto-refresh, clean `unwatch()`/`stop()`
  on folder switch and exit, and live statusbar pill (`Watcher: live (N ev)`).
- **Extended Glint runtime integration** with persistent snapshot save/load
  (`FileIndex::{save_glint_snapshot, load_glint_snapshot}`) and bounded `FolderHistory`
  tracking during Explorer navigation.
- **Completed Explorer modals & shortcuts**:
  - **Archive Browser** modal (`drivequilt_archive::list_archive`) and **Extract Here** for all
    supported formats (`zip`, `7z`, `tar*`, `iso`, `udf`), plus **Zip** selection compression.
  - **Native Recycle Bin** viewer & one-click **Restore** modal (no silent overwrites).
  - Added **`F2`** (rename selected item) and **`Ctrl+Z`** (undo last bulk rename) shortcuts.
- **Adaptive performance routing** in `drivequilt_native_ops`:
  - Single-pass local `FindFirstFileExW` path cut 100k flat enumeration from `76.8 ms` → `37.4 ms`
    (delegating UNC/junction paths to vendored `rf_win_ops::listing`).
  - Same-volume warm `< 2 GiB` copies without progress/throttle route via `std::fs::copy`
    (`CopyFileExW`, `95.9 ms` vs `137.9 ms` `CopyFile2 V2` vs `153.9 ms` `V1` in `perf_diag`).

### Verbatim Upstream Engine Vendoring & Adapter Rewiring (2026-12-31)

- **Replaced rewritten engine modules with 89,182 LOC of verbatim vendored upstream crates**
  (`vendor/VENDORED.md`, **93.2% direct reuse ratio** across 7 crates vs 6,511 LOC of adapters):
  - **`vendor/glint-num`**, **`vendor/glint-query`**, **`vendor/glint-index`** (MIT, `shadijhade/glint`
    @ `fec9eff0`; dual `windows = "0.101"` alongside workspace `windows = "0.62"`).
  - **`vendor/rf-core-lite`**, **`vendor/rf-win-ops`**, **`vendor/rf-archive`** (MIT,
    `gelenmedya/rustyfiles` @ `03ba0a3b`; git-only `rarchive` RAR replaced with explicit-error
    disabled shims to preserve `deny.toml` `allow-git = []`).
  - **`vendor/sd-fs-watcher`** (Apache-2.0, `spacedriveapp/spacedrive` @ `3abbaaa8`) for
    cross-platform filesystem change monitoring.
- Rewired `drivequilt_native_ops`, `drivequilt_native_index`, `drivequilt_storage_analysis`,
  `drivequilt_archive`, and `drivequilt_search` as thin safe adapters over the vendored crates;
  removed redundant rewritten `typos.rs` and `treemap.rs`.
- Added MIT `trash = "5.4"` for non-Windows Recycle Bin support in `drivequilt_native_ops`.
- Fixed Recycle Bin fallback flag (`permanent = false`) in `drivequilt_native_ops/src/win/recycle.rs`.
- Added active upstream engine provenance badges (`RustyFiles`, `Glint`, `OpenDAL`, `Spacedrive`,
  `Rclone Deferred`) to Desktop Storage Analytics.
- Updated `deny.toml` to allow `bzip2-1.0.6` (`libbz2-rs-sys`) and ignore `RUSTSEC-2026-0543`
  (unmaintained `chrono` pulled transitively by `opendal-service-sftp`/`russh` and RustyFiles crates).
- Measured head-to-head release gains vs prior rewritten `af6e8e1`: 10k small-file copy `4,132.7 ms`
  → `3,173.8 ms` (**2.84×** vs `std::fs`), 20k delete `2,332.3 ms` → `1,447.5 ms`, same-volume
  256 MiB move `2.804 ms` → `1.688 ms`, 100k enumeration `76.8 ms` → `49.6 ms`, 100k cleanup
  `16,301.9 ms` → `8,434.3 ms`.

### Deep Native Engine Integration: RustyFiles & Glint (2026-12-31)

- Added **[ADR-0011](docs/decisions/ADR_0011_NATIVE_PLATFORM_ENGINES.md)** isolating
  audited Win32 `unsafe` calls inside dedicated native platform crates
  (`drivequilt_native_ops` and `drivequilt_native_index`) while keeping
  `drivequilt_core` and all business/UI crates `#![forbid(unsafe_code)]`.
- Added **`drivequilt_native_ops`** (`MIT` RustyFiles @ `03ba0a3b`):
  `CopyFile2` V2/V1 copy with unbuffered/restartable thresholds, atomic temp-swap
  replace, small-file folder spreading, progress/pause/cancel/throttle,
  `MoveFileExW` same-volume instant rename, parallel permanent delete
  (`fastdelete`), Windows native Recycle Bin move/list/restore, `FindFirstFileExW`
  large-fetch enumeration with placeholder visibility & junction retry, exact
  `\\?\` long-path handling, and swap-safe bulk rename with undo.
- Added **`drivequilt_native_index`** (`MIT` Glint @ `fec9eff0` + RustyFiles `mft.rs`):
  `#![forbid(unsafe_code)]` NTFS boot/fixup/data-run and `USN_RECORD_V2`/`V3`
  parsers, Win32 `FSCTL_ENUM_USN_DATA` / `FSCTL_READ_USN_JOURNAL` reader with
  graceful non-admin fallback to parallel `FindFirstFileExW` walk, compact
  in-memory search index, and bounded folder visit history.
- Added **`drivequilt_storage_analysis`** (`MIT` RustyFiles `treemap.rs`):
  squarified treemap layout, parallel folder size calculation, largest-file
  min-heap discovery, file-type distribution, and volume utilization metrics.
- Added **`drivequilt_archive`** (`zip = "9.10.1"` default, `tar-gz` optional):
  Zip Slip path traversal protection, ZIP header consistency validation,
  cooperative cancellation, and zero git-only dependencies.
- Enhanced **`drivequilt_search`**: bounded Damerau-Levenshtein typo-tolerant
  matching (using Glint's edit budget), filename ranking, and pure-Rust `memchr`
  + `rayon` content search (zero external `rg` / `fd` / `pdu` required).
- Wired **`drivequilt_storage`** (`LocalFsProvider::list` uses `FindFirstFileExW`)
  and **`drivequilt_transfer`** (unified operation manager dispatches safe
  local-to-local copies through `drivequilt_native_ops` while keeping OpenDAL
  for all remote/cloud/cross-provider transfers).
- Wired **`apps/desktop`**: Bulk Rename modal with live preview & undo, Recycle
  Bin vs Parallel Permanent Delete confirmation modal, `Extract ZIP Here`,
  Search `Typo-Tolerant` & `Content Search` toggles, Analytics **Native Disk
  Analyzer & Treemap** panel, and Explorer keyboard shortcuts (`F5`, `Alt+Left/Right/Up`).
- Replaced `chrono` in `drivequilt_native_ops` with workspace `time` and
  upgraded `zip` to `9.10.1`, eliminating all 6 ZIP security advisories
  (`cargo deny check` and `cargo audit` both exit `0`).
- Added reproducible release benchmarks (`native_bench`, `analysis_bench`).
  Measured on Windows: copying 10,000 small files `2.91x` faster (`4.13 s` vs
  `12.04 s`), deleting 10,000 files `2.89x` faster (`1.21 s` vs `3.49 s`),
  256 MiB same-volume move `2.804 ms`, 20,000-file parallel analysis + treemap
  `44.4 ms`.

### Selective MIT engine integration from RustyFiles & Glint (2026-12-31)

- Adapted **RustyFiles** (`rf-core/src/sort.rs`, `MIT`, commit `03ba0a3b`) into
  `drivequilt_core::natural_cmp` and wired it into Desktop Explorer name sorting
  (`file2.txt < file10.txt`, version numbers, stem-before-extension, dotfiles,
  zero allocations on ASCII filenames).
- Adapted **Glint** (`glint-query/src/typos.rs`, `MIT`, commit `fec9eff0`) into
  `drivequilt_search::{MAX_NEAR, typo_edit_budget}`.
- Added root `THIRD_PARTY_NOTICES.md` with exact source paths, pinned commits,
  and verbatim MIT notices. Documented why `rf-win` (`windows 0.62`, `unsafe`),
  `glint-index`/`glint-win` (`windows 0.101`, `unsafe`), and `rf-archive`
  (git-pinned `rarchive` + 10+ codecs) cannot be dropped directly into the
  `unsafe_code = "forbid"` core workspace without isolated crates/ADRs.

### Verified Duplicates view, backup protection, safe copy removal & upload warnings (2026-12-31)

- Added SQLite migration `0005_backup_protection.sql` (`protected_copies` table
  kept separate from `entry_content` so protection survives re-verification).
- Added `MetadataDb::set_copy_protected`, `list_verified_duplicate_groups`
  (computing reclaimable bytes strictly excluding protected backups and always
  retaining at least 1 copy), and `find_verified_by_blake3`.
- Added `drivequilt_transfer::remove_redundant_copy` (refuses protected backups,
  unverified entries, final verified copies, or offline retained copies; live-hashes
  both target and a distinct online retained copy before deletion) and
  `check_local_upload_duplicates` (streaming `BLAKE3` check before uploading).
- Added the dedicated **Duplicates** desktop smart view (`views/duplicates.rs`)
  with backup-protection toggles, two-step safe-removal confirmation, and a
  **Duplicate Upload Warning** modal when uploading a file that matches an
  already-verified indexed copy.

### Automatic verified transfer indexing (2026-12-31)

- Completed `BLAKE3`-verified `Copy`, `Replicate`, `Move`, and `Upload` jobs
  now atomically register their destination entry and verified content identity
  in SQLite (`register_verified_transfer`) when the destination account is
  already indexed. **Find duplicates** immediately sees newly copied files
  without requiring a manual rescan or second hash pass.
- Completed `Move` jobs remove the unique deleted source entry from the index
  (`remove_indexed_file`, cascading `entry_content`). Non-fatal index update
  errors are logged and persisted on the `Completed` job without marking a
  succeeded storage transfer as `Failed`.

### WebDAV and SFTP conditional write contracts (2026-12-31)

- `WebDAV` streaming `Fail`/`Skip` writers now send `If-None-Match: *` and `MOVE`
  requests send `Overwrite: F` via OpenDAL `if_not_exists`. Because OpenDAL's
  `webdav_copy` hardcodes `Overwrite: T`, non-overwrite `WebDAV` `COPY` requests
  now issue RFC 4918 `COPY` with `Overwrite: F` directly (preserving percent-encoded
  root/path segments and mapping `412`/`401`/`403`/`404` explicitly).
- `SFTP` streaming `Fail`/`Skip` writers now fail fast for existing targets and
  pass OpenDAL `if_not_exists` (`OpenFlags::EXCLUDE`).
- Both adapters keep `create_no_replace = false` and stay blocked for managed
  placement pending live server/endpoint validation. Added loopback `WebDAV`
  wire tests for `PUT`, `COPY`, and `MOVE` race preservation.

### S3 conditional write contracts (2026-12-31)

- S3 streaming `Fail`/`Skip` writers and native copies now request commit-time
  create-if-absent conditions, including multipart completion. Explicit overwrite
  remains intentional. Added loopback race/conflict and multipart cleanup tests.
- OpenDAL writers attempt upload abort after failed commit and report both errors
  if cleanup fails. S3 managed placement stays blocked pending endpoint validation;
  other cloud conditional-create contracts remain open.

### Legacy move source checks (2026-12-31)

- Cross-provider moves now capture source identity/version metadata before copy,
  then re-stat, fully re-hash and re-stat the source after durable destination
  verification. Changed sources, read/stat failures and cancellation prevent
  deletion. Same-size edits with restored timestamps are covered by regression.
- This costs an extra source read and narrows concurrent-edit exposure. Atomic
  conditional removal remains unresolved; managed placement stays copy-only.

### Reviewed copy placement (2026-12-31)

- Added non-destructive Manage Copies preflight to explorer details/context menus,
  indexed search results, and `manage-copies` CLI. Preview checks source metadata,
  destination conflicts, existing parents, write/stat capabilities and reported
  capacity, including known pending transfers. Unknown capacity is disclosed.
- Explicit confirmation rechecks the complete plan and atomically queues up to
  32 copy jobs through the existing durable scheduler. Existing files and source
  content are retained; queueing does not execute transfers automatically.
- Placement jobs persist a full BLAKE3 source-content precondition. The streaming
  writer aborts before commit if selected content changed, even when ordinary
  verification is disabled. Short/extended streams also abort before commit;
  stream abort failures are reported alongside the primary error.
- Kept the CLI dispatcher on the heap to avoid a Windows debug startup stack
  overflow as command workflows grow. Added regression and end-to-end coverage.
- Fixed a local streaming writer race with an atomic no-replace hard-link commit.
  Added a backward-compatible provider capability; managed placement fails closed
  for adapters without a verified no-replace writer contract.

### File intelligence remediation (2026-12-31)

- Invalidate cached checksums during metadata rescans when size, modification time,
  or entry kind changes, or when size/time is unknown. Algorithm and digest are
  replaced together; incomplete pairs reject the entire batch before writing.
- Added SQLite migration 0004 for persistent, explicitly verified BLAKE3 content
  identities and indexed file locations. Cached per-file copy lookup works
  offline and separates previously verified copies from unverified size matches.
- Added explorer context-menu/details and search-result duplicate actions, with
  separately requested, cancellable full-file verification and cloud-read cost
  disclosure. Added `copies <path>` / `copies --entry-id <id>` CLI commands;
  `--verify` is required to read file contents.
- Added end-to-end local/CLI/restart tests and a Criterion cached-copy benchmark
  using the existing workspace dev dependency. No production dependency added.

### Phase 5 — Native Desktop UI (`Iced`) (2026-12-30)

- Added `apps/desktop` (`drivequilt-desktop`) using `iced 0.14.0` (`MIT`, `tokio` feature) and `rfd 0.18.0` (`MIT`) — zero Electron, Node.js, or bundled WebView (`16.52 MiB` stripped release binary).
- Implemented non-blocking Tokio async backend bridge (`src/backend.rs`), Elm-architecture state machine (`src/state.rs`), Light/Dark Slate+Indigo theme (`src/theme.rs`), formatting helpers (`src/format.rs`), and 5 views: **Storage Dashboard**, **Unified File Explorer** (with offline SQLite fallback & two-step delete confirmation), **Global Search** (FTS5 paginated), **Transfer Manager**, and **Accounts & Settings**.
- Verified `46/46` tests (`cargo nextest`), `clippy -D warnings`, `doc -D warnings`, `cargo deny check`, `cargo audit` (`0` vulnerabilities / 631 crates; 6 allowed non-CVE transitive warnings documented).
- Added `docs/PHASE_5_REPORT.md` and `docs/PHASE_6_EXECUTION_PLAN.md`.

### Phase 4 — Persistent Transfer Engine & Durable Job Scheduler (2026-12-30)

- Added `drivequilt_transfer` crate reusing `drivequilt_metadata`'s `transfer_jobs` SQLite table, `drivequilt_storage` streaming/BLAKE3 primitives, `backon 1.7.1` (`Apache-2.0`, jittered exponential backoff), and `indicatif 0.18.6` (`MIT`, CLI progress bars).
- Extended `drivequilt_metadata` (`src/transfers.rs`) with atomic `enqueue`, `claim_next`, `update`, `recover_interrupted`, `control` (`pause`/`resume`/`cancel`/`retry`), `clear_finished`, `get`, and `list`.
- Implemented bounded global + deadlock-free sorted per-provider semaphore worker pool, startup crash recovery, and strict non-destructive cross-provider `move` (`copy` → verify `BLAKE3` → persist `expected_hash` in SQLite → delete source).
- Extended `drivequilt` CLI with `move` and `transfer list|enqueue|run|pause|resume|cancel|retry|clear`.
- Verified `43/43` tests (`cargo nextest`), `clippy -D warnings`, `doc -D warnings`, `cargo deny check`, `cargo audit` (`0` vulnerabilities / 395 crates), and stripped release binary (`10.26 MiB`).
- Added `docs/PHASE_4_REPORT.md` and `docs/PHASE_5_EXECUTION_PLAN.md`.

### Phase 3 — Unified Namespace, SQLite WAL & FTS5 Metadata Search (2026-12-30)

- Added `drivequilt_metadata` crate: `rusqlite 0.44.0` (`bundled-full` + `cache`, `default-features = false`), dedicated single-writer WAL actor + concurrent read-only readers, versioned forward-only migrations (`0001_initial.sql`), strict partial unique indexes for nullable Google Drive `native_id`, atomic FTS5 trigger sync, `PRAGMA quick_check(1)` corruption quarantine/recovery, and Spacedrive-inspired tiered indexer (`Shallow`, `Content` fast partial/full `blake3` fingerprint, `Deep` reserved) with `index_runs` checkpointing.
- Added `drivequilt_search` crate: structured query parser (`ext:`, `account:`, `kind:`, `size:`, `offline:`, `trashed:`, quoted phrases, safe FTS5 escaping) and paginated flat-memory search engine with bounded BM25 ranking (`RANK_CANDIDATE_WINDOW = 2_000`).
- Extended `drivequilt` CLI with `--db`, `index`, `search`, and `stats`.
- Benchmarked at **10,000 / 100,000 / 1,000,000** records in isolated release processes: 1M ingested at `21,882 rows/s` (`394.83 MiB` DB, `12.56 ms` fast open, `76.97 MiB` query Peak RSS); bounded BM25 tuning cut broad 100k-hit p95 latency **12×–24×** (`225–285 ms` → **`10.7–23.1 ms`**, selective **`0.31 ms`**).
- Verified `38/38` tests (`cargo nextest`), `clippy -D warnings`, `doc -D warnings`, `cargo deny check`, `cargo audit` (`0` vulnerabilities / 388 crates).
- Investigated Git object-format mismatch (`origin` = `sha256` empty repo vs local `sha1`), created verified backup bundle, and verified lossless dry-run `fast-export`/`fast-import` (15/15 commits, `fsck --strict` exit `0`) without modifying the active repo.
- Added `docs/PHASE_3_REPORT.md`, `docs/performance/PHASE_3_BENCHMARKS.md`, and `docs/PHASE_4_EXECUTION_PLAN.md`.

### Phase 2 — Real Cloud Storage Integration (2026-12-30)

- Added `drivequilt_auth` crate: typed `CredentialId`, `GoogleDriveScope` (`drive.file` default / `drive` opt-in), `OAuthClientConfig`, redacted `AuthTokenSet`, `AuthState`, `CredentialStore` (`OsKeyringStore` via `keyring 4.2.0` + `InMemoryCredentialStore`), PKCE `S256` + CSPRNG `state` + loopback listener (`127.0.0.1:0`), single-flight `TokenManager`, and `rpassword` secret prompting.
- Extended `drivequilt_core` with `QuotaStatus` (`Available | Unlimited | Unknown`) and `QuotaInfo.{status, retrieved_at}`.
- Extended `drivequilt_storage` with `network.rs` retry/backoff/`Retry-After`/rate-limit policy, `GoogleDriveProvider` (Drive REST API v3 with multi-account support, `about.get` shared quota, pagination, duplicate ambiguity refusal, `VirtualDocument` handling, soft-delete trash, range read, multipart upload, single `401` refresh retry, `429` backoff), `WebDavProvider` (OpenDAL `0.60.0` `services-webdav` + explicit `opendal::install_default()` rustls transport, HTTPS-mandatory default, Alpha Cloud v7.0 `/dav/` support), and secret-free TOML config `schema_version = 2` (reads `v1`).
- Extended `drivequilt` CLI with `auth configure`, `auth status`, `provider add-gdrive`, `provider add-webdav`, `provider login`, `provider reconnect`, `provider logout`, `provider quota`, `provider health`, and `storage summary`.
- Added Phase 1 regression suite (`regression.rs`), `axum` mock-network integration suite (`cloud_mock_tests.rs`), and Criterion mock-cloud benchmark suite (`cloud_bench.rs`).
- Verified `30/30` tests (`cargo test` & `cargo nextest`), `clippy -D warnings`, `doc -D warnings`, `cargo deny check` (added `CDLA-Permissive-2.0` for `webpki-root-certs`), `cargo audit` (`0` vulnerabilities; `3` Linux-only transitive `zbus` unmaintained warnings), and `0` secret-scan hits.
- Added `docs/PHASE_2_REPORT.md`, `docs/PHASE_3_EXECUTION_PLAN.md`, `docs/providers/GOOGLE_DRIVE_SETUP.md`, `docs/providers/WEBDAV_SETUP.md`, `docs/security/OAUTH_VERIFICATION_PLAN.md`, and `docs/performance/PHASE_2_BENCHMARKS.md`.
- Real live Google Drive / Alpha Cloud tests remain pending owner credentials; no live results were fabricated.

### Phase 1 — Core Storage Engine & CLI (2026-12-30)

- Finalized approved dual **`MIT OR Apache-2.0`** license (`LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`).
- Implemented `drivequilt_core`: strongly typed IDs (`ProviderId`, `AccountId`, `FileId`, `DirId`), validated `VirtualPath` and `ProviderPath` with Windows reserved-name and traversal protection, metadata/capability/quota/health types, structured `DriveQuiltError` taxonomy, and transfer options.
- Implemented `drivequilt_storage`: capability-based `StorageProvider` / `StorageWriter` traits, Apache `OpenDAL 0.60.0` adapters (`LocalFsProvider` with atomic staging + symlink-escape guard, `MemoryProvider` with prefix-based virtual dirs), thread-safe `StorageRegistry`, bounded-memory streaming transfer engine with BLAKE3 verification and cancellation, and secret-free TOML config store.
- Implemented `drivequilt_testkit`: reusable single-provider and cross-provider contract suites plus `FaultInjectingProvider`.
- Implemented `drivequilt` CLI (`version`, `provider add-local/list/remove/info`, `ls`, `stat`, `mkdir`, `upload`, `download`, `copy`, `rename`, `delete --yes`, `doctor`) with `--json`, `--config`, exit codes, and `stderr` progress reporting.
- Added compiled-binary CLI integration tests, property tests (`proptest`), and Criterion benchmark suite (`storage_bench`).
- Added `docs/PHASE_1_REPORT.md`, `docs/PHASE_2_EXECUTION_PLAN.md`, `docs/engineering/CLI_REFERENCE.md`, and `docs/performance/PHASE_1_BENCHMARKS.md`.

### Phase 0 — Foundation & Architecture (2026-12-30)

- Initialized Git repository on `main` (local only; no remote configured or pushed).
- Audited Windows and WSL Ubuntu 24.04 development environments and Cargo utilities.
- Verified live `crates.io` metadata, licenses, MSRVs, and upstream compatibility for candidate dependencies.
- Verified upstream Rustyard `CONTRIBUTING.md` manifest schema and Verified Build requirements (`actions/attest-build-provenance`).
- Scaffolded minimal Cargo workspace (`drivequilt_core`, `drivequilt_storage`, `drivequilt_testkit`, `apps/cli`) with Rust 2024 edition and MSRV `1.95`.
- Configured `rustfmt.toml`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `.editorconfig`, `.gitignore`, and GitHub Actions workflow definitions (CI, Security, Release template).
- Authored complete product, architecture, engineering, security, provider, performance, design, testing, release, and ADR documentation under `docs/`.
- Created `AGENTS.md`, `docs/PHASE_0_REPORT.md`, and `docs/PHASE_1_EXECUTION_PLAN.md`.
- No product features, GUI screens, real-account OAuth flows, or cloud resources were implemented or created.
