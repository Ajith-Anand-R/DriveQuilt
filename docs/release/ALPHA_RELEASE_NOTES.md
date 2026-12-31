# DriveQuilt `0.1.0-alpha.5` — Windows Public Alpha Release Notes

**Status:** Internal / Public Alpha Candidate (**unsigned Windows x64 binaries**)  
**License:** `MIT OR Apache-2.0` (vendored engines: MIT & Apache-2.0; see `THIRD_PARTY_NOTICES.md`)

## Highlights

- **Native Windows Performance (Vendored RustyFiles `rf-win-ops` + `rf-archive`):**
  - Multi-file copy (`2.12×` median speedup on 10,000 small files), parallel permanent delete (`1.84×` median on 10,000 files; `1.37 s` median on 20,000 files), adaptive large-file copy (`1.04×` median on 256 MiB), and instant same-volume moves (`1.06 ms` median).
  - Native Windows Recycle Bin move, list, and conflict-safe restore (no silent overwrites).
  - Read-only Windows file Owner & ACL inspection inside Explorer Details.
  - Archive browse, Zip-Slip-safe extract, multi-format creation (`ZIP`, `7z`, `tar.zst`), and editing (`Add`, `Mkdir`, `Delete`).
- **Search, Indexing & Storage Intelligence (Vendored Glint + Spacedrive):**
  - Persistent Glint snapshot validation/loading at startup (with corrupt snapshot cleanup and **0.000 s** idle CPU delta after launch; `~31 MiB` flat working set).
  - Interactive treemap drill-down, largest files, type distribution, and real storage growth history.
  - Continuous event-driven Spacedrive `FsWatcher` lifecycle (`Notify`-based zero-CPU idle wait).
  - Pure-Rust content search and typo-tolerant filename ranking.
- **Universal Explorer & Cloud Storage (Apache OpenDAL 0.60):**
  - Single- and **dual-pane side-by-side browsing** (`Ctrl+Shift+D`, `F6`) with independent tabs, history, sorting, virtualized scrolling, and symmetric cross-pane Copy/Move auto-starting the durable transfer queue.
  - Persisted Favorites, in-app Clipboard (`Ctrl+C`/`X`/`V`), Bulk Rename + Undo (`Ctrl+Z`), on-demand `BLAKE3` checksums, verified Duplicates view, encrypted Vault (`Argon2id` + `ChaCha20-Poly1305`), Storage Pools, and Sync & Backup deletion guards.
- **Windows Distribution:**
  - Compiled **Inno Setup 6.7.3** per-user installer (`DriveQuilt-0.1.0-alpha.5-x64-Setup.exe`, **16.70 MiB**, no admin rights required).
  - Portable ZIP (`DriveQuilt-0.1.0-alpha.5-x86_64-pc-windows-msvc-portable.zip`) with all 7 vendored licenses and `SHA256SUMS.txt`.

## Known Limitations

- **Unsigned binaries:** No Authenticode code-signing certificate is configured; Windows SmartScreen may warn on first run. Verify SHA-256 checksums before running.
- **Live cloud & removable drive verification pending:** Automated suites verify local filesystems, mock cloud providers, S3/WebDAV conditional writes, and streaming 1 GiB Google Drive resumable uploads. Live two-account Google Drive and physical cross-volume USB tests must still be executed interactively using [REAL_WORLD_ACCEPTANCE_GUIDE.md](../testing/REAL_WORLD_ACCEPTANCE_GUIDE.md).
- **Raw NTFS MFT/USN fast indexing** requires Windows elevation; non-admin sessions automatically fall back to fast native parallel walking.
- **100k flat directory enumeration** (`38.8 ms` median) is slightly slower than raw `std::fs::read_dir` (`32.8 ms` median) due to UTF-8 metadata struct allocation.
- **Excluded / deferred features:** RAR/CBR decoding (`rarchive` git-only dep), Rclone sidecar, and Linux/macOS runtime verification in this release pass.
- **Inno Setup licensing note:** Compiled using Inno Setup 6.7.3 (`Non-commercial use only`); commercial redistribution requires an Inno Setup commercial license.

## Bug Reporting

Please use [bug_report.md](../../.github/ISSUE_TEMPLATE/bug_report.md) and **never** attach OAuth tokens, passwords, or personal file contents.
