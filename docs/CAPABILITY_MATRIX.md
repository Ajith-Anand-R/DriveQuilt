# DriveQuilt Upstream Engine Capability Matrix

This document maps every capability of DriveQuilt's vendored and imported upstream
engines to its actual runtime status, desktop UI access, and verified test status.

> **Legend:** `Integrated` = active at runtime + UI accessible · `Adapter` = active in
> Rust crate API (callable) · `Excluded` = intentionally excluded (license/git-dep) ·
> `Deferred` = postponed by owner decision.

---

## 1. RustyFiles (`gelenmedya/rustyfiles` @ `03ba0a3b`, MIT)

| Capability | Upstream Crate/Module | DriveQuilt Adapter | Desktop UI Access | Status |
| --- | --- | --- | --- | --- |
| High-speed multi-file copy (`CopyFile2` + folder spread + journal) | `rf-win-ops::fastcopy` | `drivequilt_native_ops::copy_batch` | Transfers / Copy manager | Integrated |
| Warm same-volume single-file copy (< 2 GiB, no callback) | `CopyFileExW` (`std::fs::copy`) | `drivequilt_native_ops::copy_file` (adaptive) | Transfers / Copy manager | Integrated |
| Cross-volume move with `BLAKE3` verify before source delete | `fastcopy` + `blake3` | `drivequilt_native_ops::move_path` | Transfers / Move | Integrated |
| Same-volume instant rename (`MoveFileExW`) | `fastcopy` | `drivequilt_native_ops::move_path` | Explorer Rename / Move | Integrated |
| Parallel permanent delete (reparse-safe, read-only clear) | `rf-win-ops::fastdelete` | `drivequilt_native_ops::delete_permanent` | Explorer Delete modal | Integrated |
| Native Recycle Bin move (`$I`/`$R` + shell fallback `permanent=false`) | `rf-win-ops::fastrecycle` | `drivequilt_native_ops::move_to_recycle_bin` | Explorer Delete modal | Integrated |
| Native Recycle Bin list & restore (no silent overwrite) | `rf-win-ops::recycle::parse_info_record` | `drivequilt_native_ops::{list_recycle_bin, restore_recycle_item}` | Explorer **Recycle Bin** modal | Integrated |
| Fast directory listing (local single-pass + UNC/junction fallback) | `rf-win-ops::listing` | `drivequilt_native_ops::list_dir` | Explorer & Storage | Integrated |
| Exact `\\?\` long-path handling | `rf-win-ops::wide` | `drivequilt_native_ops::win::wide` | All local file ops | Integrated |
| Natural filename sorting (`file2 < file10`) | `rf-core-lite::sort` | `drivequilt_core::natural_cmp` | Explorer Name sort | Integrated |
| Bulk rename (find/replace, regex, pattern, case, prefix/suffix, swap-safe plan, undo) | `rf-core-lite::rename` | `drivequilt_native_ops::rename` | Explorer **Bulk Rename** modal + `Undo` (`Ctrl+Z`) | Integrated |
| Squarified treemap layout & drill-down | `rf-core-lite::treemap` | `drivequilt_storage_analysis::squarify` | Analytics interactive clickable folder treemap (`AnalyzePath`) | Integrated |
| Archive browse / list (ZIP, 7z, tar, tar.gz/zst/xz/bz2, ISO, UDF) | `rf-archive` | `drivequilt_archive::list_archive` | Explorer **Browse Archive** modal | Integrated |
| Archive extract (Zip Slip checks, cooperative cancel) | `rf-archive` | `drivequilt_archive::extract_archive` | Explorer **Extract Here** | Integrated |
| Archive create (ZIP, 7z, tar.zst) | `rf-archive` | `drivequilt_archive::create_archive` | Explorer **Zip / 7z / tar.zst** selection buttons | Integrated |
| Archive editing (add file, mkdir, delete entry) | `rf-archive::edit` | `drivequilt_archive::{add_files_to_archive, create_folder_in_archive, delete_archive_entries}` | Explorer **Archive Browser & Editor** modal | Integrated |
| RAR / CBR decoding (`rarchive`, git-only dep) | `rf-archive/no_rarchive.rs` | Explicit error returned | Disabled (clear error) | Excluded (`deny.toml` `allow-git = []`) |
| File hashing (`BLAKE3`) & checksum verification | `drivequilt_native_ops::blake3_file` / `rf-win-ops::hash` | `native_backend::compute_local_blake3_hash` | Explorer Details **Compute BLAKE3** button | Integrated |
| Disk usage / folder size cache / duplicates | `rf-win-ops::{diskusage, foldersize, duplicates}` | Re-exported in `drivequilt_native_ops` | API ready (Explorer **Analyze Folder Size** + **Duplicates** view use `BLAKE3`) | Adapter |
| Windows file owner & ACL properties (read-only) | `rf-win-ops::security::read` | `drivequilt_native_ops::upstream_security::read` | Explorer Details panel (**Owner** & **Access (ACL)**) | Integrated |
| GUI context menu, drag-drop, SendTo, shell namespace, media converter | `rf-win` excluded modules | Explicit-error stubs | Intentionally excluded | Excluded |

## 2. Glint (`shadijhade/glint` @ `fec9eff0`, MIT)

| Capability | Upstream Crate/Module | DriveQuilt Adapter | Desktop UI Access | Status |
| --- | --- | --- | --- | --- |
| Search query parser (`ext:`, `size:`, `dm:`, `tag:`, `label:`, `has:`) | `glint-query` | `drivequilt_search` & `drivequilt_native_index` re-exports | Search bar & `search_glint` | Integrated |
| Typo-tolerant edit budget (`0..=3: 0`, `4..=7: 1`, `8+: 2`) | `glint-query::edits` | `drivequilt_search::{score_filename, typo_edit_budget}` | Search **Typo-Tolerant** toggle | Integrated |
| Compact in-memory `Tree` index | `glint-index::tree::Tree` | `FileIndex::to_glint_tree` / `search_glint` | Analytics Glint badge & index | Integrated |
| Persistent index snapshot save/load & startup reconciliation | `glint-index::snapshot` | `FileIndex::{save_glint_snapshot, load_glint_snapshot}` + `load_startup_glint_snapshots` | Background startup validation, corrupt cleanup, Analytics persistence | Integrated |
| NTFS MFT / USN journal record parsers | `glint-index::{record, usn}` | Re-exported + `drivequilt_native_index::{mft, usn}` | Admin NTFS fast path / non-admin walk fallback | Integrated |
| Bounded folder visit history | `glint-index::history` (concept + `FolderHistory`) | `drivequilt_native_index::FolderHistory` | Recent Files **Recently Visited Folders** chips + Explorer recording | Integrated |
| Growth tracking / shadow / store / WTF-8 | `glint-index::{growth, shadow, store, wtf8}` | Re-exported in `drivequilt_native_index` | API ready | Adapter |
| Elevated Windows Service / Named Pipe IPC / Self-Updater | `glint-index` excluded | Excluded per security & no-self-update rules | Intentionally excluded | Excluded |

## 3. Spacedrive (`spacedriveapp/spacedrive` @ `3abbaaa8`, Apache-2.0)

| Capability | Upstream Crate | DriveQuilt Integration | Desktop UI Access | Status |
| --- | --- | --- | --- | --- |
| Continuous real-time filesystem watching (`FsWatcher`) | `vendor/sd-fs-watcher` | `apps/desktop/src/watcher.rs` background runtime thread | Statusbar `Watcher: live (N ev)` + auto-refresh Explorer | Integrated |
| Clean `unwatch()` / `stop()` on folder switch & exit | `vendor/sd-fs-watcher` | `watcher::set_watched_dir` + `watcher::shutdown()` in `main.rs` | Automatic lifecycle | Integrated |

## 4. OpenDAL & Portable Recycle Bin

| Capability | Source | DriveQuilt Integration | Status |
| --- | --- | --- | --- |
| Cloud storage (S3, B2, OneDrive, Dropbox, WebDAV, SFTP, FTP, HTTP, Local, Memory) | `opendal 0.60.0` (Apache-2.0) | `drivequilt_storage`, `drivequilt_transfer`, `drivequilt_pool`, `drivequilt_sync`, `drivequilt_stream` | Integrated |
| Cross-platform non-Windows Recycle Bin | `trash 5.4.2` (MIT) | `drivequilt_native_ops::move_to_recycle_bin` (`#[cfg(not(windows))]`) | Integrated (compile-gated) |

## 5. Evaluation of Additional Projects (Req #8)

| Project | License | Verdict | Rationale |
| --- | --- | --- | --- |
| **Czkawka** | MIT | **Not vendored (redundant)** | Full `czkawka_core` pulls git deps (`audia`/`vidia`) and heavy media decoding libs. Exact duplicate detection is already covered by DriveQuilt's cross-provider `BLAKE3` **Duplicates** view (`drivequilt_metadata` + `drivequilt_transfer`) and vendored `rf-win-ops::duplicates`. |
| **Rclone** | MIT (Go) | **Integrated (Loopback RC, ADR-0010)** | Supervised, lazy, loopback-only (`127.0.0.1`) `rclone rcd` bridge with per-session CSPRNG Basic Auth, `--config NUL|/dev/null` (zero plaintext files), `.no_proxy()`, and full `StorageProvider` contract in `drivequilt_storage::rclone`. Unlocks 70+ cloud backends + `sync/copy`, `sync/sync`, and `operations/check`. Build script pinned to `v1.75.2` (`scripts/build_rclone.{ps1,sh}`). |
| **FreeFileSync** | GPL-3.0 | **Excluded** | License incompatible with `MIT OR Apache-2.0`. |
| **Arke** | AGPL-3.0 | **Excluded** | License incompatible with `MIT OR Apache-2.0`. |
| **Cryptomator** | GPL-3.0 (Java) | **Excluded** | License & runtime incompatible; DriveQuilt provides native Rust `drivequilt_crypto` (Argon2id + ChaCha20-Poly1305). |
| **9Drive** | Apache-2.0 | **Reference only** | Self-hosted web backend; not a reusable desktop engine. |
| **Tele2Drive** | Custom Portuguese | **Excluded** | License incompatible; unofficial Telegram storage violates provider policy. |

## 6. Classification of All 24 Original Upstream Test Failures

| Crate | Prior Failing Count | Current Status | Exact Root Cause & Classification |
| --- | ---: | --- | --- |
| `vendor/sd-fs-watcher` | 3 | **FIXED (36/36 pass)** | Fixed Windows `\\?\` `canonicalize()` mismatch in `a_shallow_watch_delivers_events_for_immediate_children` and added `USERPROFILE` fallback to `HOME` in `test_file_deletion_events` / `test_file_modify_then_delete`. |
| `vendor/rf-archive` | 20 | **Fixtures restored (20 files); 20 classified as excluded `rarchive`** | All 20 MIT `rars`-generated test fixture files (`tests/data/volumes/*`, `generated/*`, `rar4-enc.rar`) are now restored verbatim. All 20 remaining failures strictly exercise the excluded git-only `rarchive` RAR/solid-7z/zip fast-paths (which fail cleanly with `"RAR archive support is excluded"`). Zero non-`rarchive` bugs remain. |
| `vendor/rf-win-ops` | 1 | **1 classified as excluded GUI `dnd`** | `fileops::tests::a_name_with_a_dot_or_a_space_at_its_end_never_means_the_item_beside_it` passes all rename/bin/attr checks and fails strictly at line 1730 asserting excluded GUI stub `crate::dnd::data_object` returns `Ok`. |
| `vendor/glint-index` | 0 | **314/314 pass (10 ignored)** | Full `fuzz/` metadata present. |
| `vendor/glint-query` | 0 | **35/35 pass** | — |
| `vendor/glint-num` | 0 | **3/3 pass** | — |
| `vendor/rf-core-lite` | 0 | **210/210 pass** | — |

## 7. Automatic Backup, Recovery & RustyFiles Community Add-on (2026-12-31)

| Capability | Module / Script | Status | Notes |
| --- | --- | --- | --- |
| Immutable content-addressed versioned backups (`BLAKE3`) | `drivequilt_sync::recovery` | **Integrated & Proven** | Stores blobs under `<archive_prefix>/versions/<shard>/<blake3>`; unchanged files deduplicate automatically; v1/v2/v3 verified independently recoverable. |
| Preserve previous remote version on backup push | `drivequilt_sync::engine` | **Integrated** | Archives existing remote file into immutable version store before updating live mirror path. |
| In-process `sd-fs-watcher` → `BackupScheduler` + reconnects | `apps/desktop/src/backup_service.rs` | **Integrated** | Watches enabled pairs recursively, detects overdue schedules on startup, and queues checks on offline→online destination reconnect. |
| Dedicated **Protection** launch mode (`--mode protection`) | `apps/desktop/src/views/protection.rs` | **Integrated (GUI Verified)** | Live Windows launch verified (`Title='DriveQuilt — Protection'`, `Responding=True`). Includes pause/resume toggle and **60-second Quick Protect wizard**. |
| RustyFiles `look.json` v1 live appearance follower | `apps/desktop/src/addon_look.rs` | **Integrated & Tested** | Reads `RUSTYFILES_LOOK` or `<exe>/../../look.json`, ignores unknown keys, retains last good snapshot on error. Live atomic `.tmp` → rename swap verified. |
| Single-instance lock & `--uninstall` cleanup | `apps/desktop/src/single_instance.rs` | **Integrated (Live Verified)** | Second launch exits `0` while primary runs; `--uninstall` stops primary cleanly and exits `0` while preserving `dataDir`. |
| RustyFiles add-on ZIP packager & CI workflow | `scripts/package_addon.ps1`, `.github/workflows/addon-release.yml` | **Verified Locally** | Top-level `drivequilt.exe` ZIP (core + optional `-IncludeRclone` sidecar bundle) verified via local `local-addons.json`, repeat launch, `0.1.0 → 0.1.1` upgrade survival, and clean Windows sidecar `rclone.exe` auto-discovery. Public CI tag release required before catalogue PR. |
| Live source-run dev auto-rebuild (`cargo-watch`) | `scripts/dev_watch.ps1` | **Ready** | `cargo-watch v8.5.3` installed; supports Explorer, `-Protection`, and `-Release`. |
| Lightweight default renderer (`tiny-skia`) | `Cargo.toml`, `apps/desktop/Cargo.toml` | **Integrated & Measured** | Default `iced` renderer uses `tiny-skia` (`gpu = ["iced/wgpu"]` opt-in); cut idle WS from `189.24 MiB` → `48.27 MiB` (`51.59–53.32 MiB` with tray). |
| Windows system tray icon (opt-in `close_to_tray`) | `apps/desktop/src/tray.rs` | **Integrated & Compiled** | Zero-`unsafe` `tray-icon 0.29.0` helper (`thread_local!` for `!Send` UI handles); supports keep-running-on-close, pause/resume protection, status, open window, and full exit. |
| GUI `rclone` account setup & reconnect modals | `apps/desktop/src/rclone_backend.rs`, `apps/desktop/src/views/storage.rs` | **Integrated & Compiled** | Dynamic backend discovery, account creation, **Reconnect** modal, and removal with OS keyring secret handling (`std::mem::take` clearing in state). Live cloud credentials still required (`DQ-011`). |
| Backup failure-case & scale test suite | `crates/drivequilt_sync/tests/failure_cases.rs` | **Verified (5/5 pass)** | Covers cancelled backup recovery, unwritable destination preservation, removable drive disconnect/retry/reconnect, concurrent edits preserving previous snapshot, and 200-file snapshot/prune/restore. |
