# ADR-0011: Isolated Native Platform Engines (RustyFiles & Glint Source Reuse)

- **Status:** Accepted (Owner Authorized, 2026-12-31)
- **Date:** 2026-12-31
- **Supersedes / Extends:** [ADR-0001](ADR_0001_RUST.md), [ADR-0005](ADR_0005_SEARCH_ENGINE.md), [ADR-0008](ADR_0008_CROSS_PLATFORM_STRATEGY.md)

## Context

DriveQuilt's existing workspace enforces `#![forbid(unsafe_code)]` globally and performs local filesystem operations through Apache OpenDAL (`services-fs`) and metadata indexing through sequential directory walks into SQLite. While clean and portable, this cannot match native Windows performance for:

- Bulk file copying (10,000+ small files, multi-gigabyte large files, unbuffered I/O, directory-lock spreading).
- Same-volume moves and parallel permanent deletion (20,000+ files).
- Fast directory enumeration (`FindFirstFileExW` with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH`).
- Native Windows Recycle Bin deletion and restoration.
- Sub-second NTFS Master File Table (MFT) indexing, USN change journal incremental updates, and instant in-memory filename search.
- Storage intelligence (squarified treemaps, parallel folder size calculation, largest-file discovery, extension distribution).

Upstream MIT-licensed Rust projects — **RustyFiles** (`gelenmedya/rustyfiles` @ `03ba0a3b34fe286dcbbce846059f08ed0445d697`) and **Glint** (`shadijhade/glint` @ `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`) — already contain audited, production-tested implementations of these exact engines.

## Decisions

1. **Preserve the safe Rust workspace architecture.**
   All existing workspace crates (`drivequilt_core`, `drivequilt_auth`, `drivequilt_storage`, `drivequilt_metadata`, `drivequilt_search`, `drivequilt_transfer`, `drivequilt_pool`, `drivequilt_sync`, `drivequilt_stream`, `drivequilt_crypto`, `drivequilt_desktop`, `drivequilt_cli`) retain `unsafe_code = "forbid"`.

2. **Isolate strictly necessary `unsafe` Rust inside dedicated native platform crates.**
   Only `drivequilt_native_ops` and `drivequilt_native_index` opt out of workspace-wide `forbid` and instead enforce:
   - `unsafe_code = "deny"` at crate root.
   - `unsafe_op_in_unsafe_fn = "deny"`.
   - `clippy::undocumented_unsafe_blocks = "deny"`.
   - `clippy::missing_safety_doc = "deny"`.
   - Narrow `#[allow(unsafe_code)]` solely on `src/win/` submodules wrapping OS syscalls.

3. **Keep all `unsafe` implementations behind safe public interfaces.**
   Callers receive ordinary safe Rust types, `Result` errors, progress callbacks, and cooperative cancellation handles. All raw handles use RAII drop guards (`OwnedHandle` / custom wrappers).

4. **Preserve cross-platform compilation via conditional compilation.**
   Every Windows-specific module is gated behind `#[cfg(windows)]`. Matching `#[cfg(not(windows))]` portable implementations fulfill the exact same public traits and function signatures on Linux and macOS.

5. **Prioritize Windows native optimization without requiring elevation.**
   MFT/USN APIs gracefully detect `ERROR_ACCESS_DENIED` or non-NTFS volumes and fall back automatically to fast portable directory walking (`FindFirstFileExW` on Windows, `std::fs::read_dir` elsewhere). DriveQuilt never requires the desktop application to run as administrator.

6. **Preserve Apache OpenDAL for all remote and cloud storage.**
   Google Drive, OneDrive, Dropbox, Alpha Cloud, WebDAV, S3, SFTP, FTP, and HTTP remain strictly behind `drivequilt_storage` and OpenDAL `0.60.0`. `LocalFsProvider` keeps its root-containment and symlink-escape guards while delegating hot-path local operations to `drivequilt_native_ops`.

7. **Extract only required engine modules; exclude unrelated upstream applications.**
   Media conversion, GPUI rendering, shell-window replacement, startup managers, remote shells, visual effects, self-updaters, and non-permissive/git-only dependencies are explicitly excluded.

8. **Handle `windows` crate versions cleanly.**
   RustyFiles uses `windows = "0.62"` and Glint uses `windows = "0.101"`. Both can coexist in Cargo if required, or native modules can share `windows = "0.62"` cleanly behind safe boundary adapters so zero `windows::*` types leak across crate boundaries. We prefer unifying our two new native crates on `windows = "0.62"` (already compatible with Cargo and crates.io) while documenting the exact bindings used.

9. **Use native Rust libraries instead of external CLI tools (`rg`, `fd`, `pdu`).**
   Users must not install external developer tools. Content search uses pure-Rust `memchr` scanning; fast finding uses our native index or parallel walker; disk usage uses `drivequilt_storage_analysis` with `rayon`.

10. **Gate heavy archive codecs behind optional Cargo features.**
    `drivequilt_archive` enables lightweight `zip` support by default and places `tar-gz`, `zstd`, and `sevenz` behind optional features. Git-only RAR codecs (`rarchive`) are excluded to satisfy `deny.toml` (`allow-git = []`).

## Consequences

- **Positive:** Native Windows I/O speed (`CopyFile2`, `FindFirstFileExW`, parallel delete, Recycle Bin), instant in-memory NTFS/USN indexing where permitted, zero external tool dependencies, real squarified treemaps, pure-Rust content search, and preserved remote cloud architecture.
- **Negative:** Two dedicated crates contain audited Win32 FFI (`src/win/`), adding `windows` (with narrow feature flags), `rayon`, `memchr`, and optional archive dependencies. Binary size, compile time, and memory overhead are measured explicitly in benchmarks.
- **Safety:** `drivequilt_core` and all business/UI crates remain 100% safe Rust. Every native mutation preserves DriveQuilt's root-containment, symlink-escape, conflict-preservation, and BLAKE3 verification invariants.
