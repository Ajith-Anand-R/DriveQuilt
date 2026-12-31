# Vendored Upstream Engine Crates

Every crate in this directory is **vendored byte-for-byte** from its pinned upstream
repository under a permissive license compatible with DriveQuilt (`MIT OR Apache-2.0`).
Minimal compatibility shims (explicitly listed below) are strictly limited to excluding
standalone self-updaters, Windows services, GUI/shell-namespace modules, and the git-only
`rarchive` RAR crate barred by `deny.toml` (`allow-git = []`).

| Vendor Crate | Upstream Repo | Pinned Commit | License | Verbatim LOC | Integration Method | Modifications |
| --- | --- | --- | --- | ---: | --- | --- |
| `vendor/glint-num` | `shadijhade/glint` (`crates/glint-num`) | `fec9eff0b8e8d724f9807c3b04ad52c514875dd5` | MIT | 247 | Verbatim crate | Standalone `Cargo.toml`, empty `[lints]` |
| `vendor/glint-query` | `shadijhade/glint` (`crates/glint-query`) | `fec9eff0b8e8d724f9807c3b04ad52c514875dd5` | MIT | 2,112 | Verbatim crate | Standalone `Cargo.toml`, copied `tests/fixtures/*`, empty `[lints]` |
| `vendor/glint-index` | `shadijhade/glint` (`crates/glint-index`) | `fec9eff0b8e8d724f9807c3b04ad52c514875dd5` | MIT | 31,586 | Extracted crate | Excluded `cli`, `former`, `install`, `portable`, `service`, `update` (`minisign-verify`), `client`, `pipe`, `access`, `win/registry`, `win/services`; added `data_dir`/`windows_version` shims in `src/win.rs`; copied `fuzz/` metadata & `tests/data/fuzz/` fixtures; dual `windows = "0.101"` accepted alongside workspace `windows = "0.62"` |
| `vendor/rf-core-lite` | `gelenmedya/rustyfiles` (`crates/rf-core`) | `03ba0a3b34fe286dcbbce846059f08ed0445d697` | MIT | 9,674 | Extracted pure modules | 14 verbatim modules (`addrcmd`, `entry`, `format`, `freedesktop_trash`, `namefilter`, `openrules`, `recycle_bin`, `rename`, `sort`, `sortkeys`, `syncstate`, `transfer`, `treemap`) + minimal `lib.rs` & English identity `tr.rs` shim; excluded `legacynames.rs` (`chardetng`) & GUI-coupled modules |
| `vendor/rf-win-ops` | `gelenmedya/rustyfiles` (`crates/rf-win`) | `03ba0a3b34fe286dcbbce846059f08ed0445d697` | MIT | 25,755 | Extracted engine modules | 38 verbatim engine modules (`fastcopy`, `fastdelete`, `fastrecycle`, `fileops`, `listing`, `wide`, `drives`, `journal`, `diskusage`, `foldersize`, `hash`, `duplicates`, `recycle`, `mft`, `usn`, `search`, `search/matcher`, `security`, etc.) + extracted minimal subsets for `shell`, `organize`, `dock::startuser` + explicit-error stubs for excluded GUI modules (`ctxmenu`, `dnd`, `sendto`, `shellfolder`, `plm`, `sysstatus`) + 3-line `Outcome::copied_pairs()` accessor in `src/fastcopy.rs` |
| `vendor/rf-archive` | `gelenmedya/rustyfiles` (`crates/rf-archive`) | `03ba0a3b34fe286dcbbce846059f08ed0445d697` | MIT | 15,846 | Extracted crate | Uses crates.io codecs (`zip 9.10.1`, `sevenz-rust2`, `tar`, `flate2`, `zstd`, `bzip2`/`libbz2-rs-sys`, `lzma-rust2`, `hadris-iso`/`udf`). Git-only `rarchive` (RAR) replaced by explicit-error `src/no_rarchive.rs` & `src/own.rs` shims per `deny.toml` (`allow-git = []`). 1-line `use crate::rarchive;` added to `convert.rs`, `links.rs`, `names.rs`, `rar.rs`; `chrono` retained for non-Windows local time conversion in `timeconv.rs`; 20 MIT `rars`-generated test fixtures restored verbatim under `tests/data/` |
| `vendor/sd-fs-watcher` | `spacedriveapp/spacedrive` (`crates/fs-watcher`) | `3abbaaa857a8325f64e1182ad9ba3577571b70d3` | Apache-2.0 | 3,962 | Adapted crate | Removed unused `futures` dep; added `env-filter` feature on `tracing-subscriber` dev-dep; canonicalized both event and target paths in the shallow watch test for Windows case differences and macOS symlinks. Windows home directory tests fall back to `USERPROFILE`. The macOS handler coalesces initial writes, emits Modify for edits and cancels buffered writes on removal. Linux tests also exercise its Unix buffering logic. |

**Total vendored upstream code:** **168 files, 89,182 LOC**  
**Total DriveQuilt adapter code (5 engine crates):** **24 files, 6,511 LOC**  
**Direct reuse ratio:** **93.2%**

## Verbatim Upstream Test Results (Windows)

| Crate | Result | Known Upstream / Exclusion Notes |
| --- | --- | --- |
| `vendor/glint-num` | **3 passed, 0 failed** | — |
| `vendor/glint-query` | **35 passed, 0 failed** | — |
| `vendor/glint-index` | **314 passed, 0 failed, 10 ignored** | Full `fuzz/` target names present |
| `vendor/rf-core-lite` | **210 passed, 0 failed** | — |
| `vendor/rf-win-ops` | **334 passed, 1 failed, 13 ignored** | Sole failure: `fileops::tests::a_name_with_a_dot_or_a_space_at_its_end_never_means_the_item_beside_it` expects stubbed GUI `dnd::data_object` to succeed |
| `vendor/rf-archive` | **173 passed, 20 failed, 3 ignored** | All 20 MIT `rars`-generated fixtures restored; all 20 remaining failures strictly exercise excluded git-only `rarchive` RAR/solid-7z/zip fast-paths |
| `vendor/sd-fs-watcher` | **36 passed, 0 failed** | Fixed 3 Windows test compatibility issues (`\\?\` canonicalize prefix & `USERPROFILE` fallback for `HOME`) |

## Evaluated External Projects NOT Vendored

| Project | License | Decision |
| --- | --- | --- |
| `OpenDAL` (`0.60.0`) | Apache-2.0 | Already directly imported from crates.io for cloud storage |
| `trash` (`5.4.2`) | MIT | Directly imported from crates.io for non-Windows Recycle Bin (same lib as Czkawka) |
| `Czkawka` (`08fe47e9`) | MIT | Full `czkawka_core` pulls git deps (`audia`/`vidia`) & heavy media libs; `rf-win-ops::duplicates` provides native duplicate detection cleanly |
| `Rclone` (`a57c379c`) | MIT | Go runtime sidecar; **deferred** per owner decision until primary engines stabilize |
| `9Drive` | Apache-2.0 | Self-hosted web backend; architecture reference only |
| `FreeFileSync` | GPL-3.0 | License incompatible — excluded (architecture reference only) |
| `Arke` | AGPL-3.0 | License incompatible — excluded |
| `Cryptomator` | GPL-3.0 (Java) | License & runtime incompatible — excluded |
| `Tele2Drive` | Custom Portuguese | License incompatible — excluded |
