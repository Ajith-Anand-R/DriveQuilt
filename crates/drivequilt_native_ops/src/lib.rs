//! Isolated high-performance native file operation engine for `DriveQuilt`.
//!
//! Performance-critical Windows implementations (`CopyFile2` unbuffered/restartable/atomic-replace,
//! `FindFirstFileExW` large-fetch enumeration, parallel permanent delete, native Recycle Bin,
//! and bulk rename) are selectively adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles`
//! @ `03ba0a3b34fe286dcbbce846059f08ed0445d697`).
//!
//! All `unsafe` Win32 calls live strictly inside `src/win/` behind safe public functions.
//! On non-Windows platforms, matching portable implementations fulfill the exact same API.

pub mod error;
mod portable;
pub mod rename;
pub mod types;

#[cfg(windows)]
mod win;

pub use rf_core::rename as upstream_rename;
#[cfg(windows)]
pub use rf_win_ops::{
    diskusage, duplicates, fastcopy as upstream_fastcopy, fastdelete as upstream_fastdelete,
    fastrecycle as upstream_fastrecycle, foldersize, hash as upstream_hash,
    journal as upstream_journal, listing as upstream_listing, security as upstream_security,
    wide as upstream_wide,
};

use std::path::{Path, PathBuf};

pub use error::{NativeOpError, NativeOpResult};
pub use rename::{
    CaseKind, RenameError, RenameItem, RenameMode, RenameSpec, RenameStep, apply_bulk_rename,
    compute as compute_bulk_rename, free_name, is_device_name, plan_swaps, split_ext, tidy_name,
    undo_bulk_rename, validate as validate_filename,
};
pub use types::{
    BatchCopyReport, ConflictPolicy, CopyOptions, DeleteReport, FileCopyResult, NativeEntry,
    NativeEntryKind, OpControl, OpProgress, ProgressFn, RecycleItem, RecycleReport, RenameUndoPair,
    VerifyMode, VolumeInfo, VolumeKind, attrs, filetime_to_unix_ms, spread_by_folder,
    system_time_to_unix_ms,
};

/// Returns the active backend name (`"windows-native"` or `"portable"`).
#[must_use]
pub const fn backend_name() -> &'static str {
    #[cfg(windows)]
    {
        "windows-native"
    }
    #[cfg(not(windows))]
    {
        "portable"
    }
}

/// Fast directory enumeration streaming entries in batches.
///
/// On Windows, uses `FindFirstFileExW` with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH`
/// plus long-path `\\?\` prefixing and placeholder visibility.
pub fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    #[cfg(windows)]
    {
        win::listing::list_dir(dir, batch_size, cancelled, on_batch)
    }
    #[cfg(not(windows))]
    {
        portable::list_dir(dir, batch_size, cancelled, on_batch)
    }
}

/// Fast convenience wrapper collecting all entries in `dir` into a `Vec`.
pub fn list_dir_all(dir: &Path) -> NativeOpResult<Vec<NativeEntry>> {
    let mut out = Vec::new();
    list_dir(dir, 1024, &|| false, &mut |mut batch| {
        out.append(&mut batch);
    })?;
    Ok(out)
}

/// Retrieves metadata for a single path without following symlinks.
pub fn stat_entry(path: &Path) -> NativeOpResult<Option<NativeEntry>> {
    #[cfg(windows)]
    {
        win::listing::stat_entry(path)
    }
    #[cfg(not(windows))]
    {
        portable::stat_entry(path)
    }
}

/// Returns `true` when `dir` is known to contain at least one subdirectory.
#[must_use]
pub fn has_subfolder(dir: &Path) -> Option<bool> {
    #[cfg(windows)]
    {
        win::listing::has_subfolder(dir)
    }
    #[cfg(not(windows))]
    {
        let rd = std::fs::read_dir(dir).ok()?;
        for e in rd.flatten() {
            if e.file_type().ok().is_some_and(|ft| ft.is_dir()) {
                return Some(true);
            }
        }
        Some(false)
    }
}

/// Copies a single file using the native engine (`CopyFile2` on Windows) with conflict handling,
/// atomic temp-swap replace, progress, cooperative cancel/pause, and optional `BLAKE3` verification.
pub fn copy_file(
    src: &Path,
    dst: &Path,
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<FileCopyResult> {
    #[cfg(windows)]
    {
        win::fastcopy::copy_file(src, dst, options, control, 0, progress)
    }
    #[cfg(not(windows))]
    {
        portable::copy_file_portable(src, dst, options, control, 0, progress)
    }
}

/// Copies a batch of files or directories in parallel with small-file folder spreading.
pub fn copy_batch(
    pairs: &[(PathBuf, PathBuf)],
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> BatchCopyReport {
    #[cfg(windows)]
    {
        win::fastcopy::copy_batch(pairs, options, control, progress)
    }
    #[cfg(not(windows))]
    {
        portable::copy_batch(pairs, options, control, progress)
    }
}

/// Moves a single file or directory: instant same-volume rename when possible,
/// otherwise verified copy followed by source deletion only after verification succeeds.
pub fn move_path(
    src: &Path,
    dst: &Path,
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<FileCopyResult> {
    #[cfg(windows)]
    {
        win::fastcopy::move_path(src, dst, options, control, progress)
    }
    #[cfg(not(windows))]
    {
        let meta = std::fs::symlink_metadata(src)
            .map_err(|e| NativeOpError::from_io(format!("stat {}", src.display()), src, e))?;
        if dst.exists() {
            match options.conflict {
                ConflictPolicy::Fail => {
                    return Err(NativeOpError::AlreadyExists {
                        path: dst.to_path_buf(),
                    });
                }
                ConflictPolicy::Skip => {
                    return Ok(FileCopyResult {
                        src: src.to_path_buf(),
                        dst: dst.to_path_buf(),
                        bytes: 0,
                        blake3_hex: None,
                        skipped: true,
                        renamed: false,
                    });
                }
                ConflictPolicy::KeepBoth => {
                    let target = portable::pick_free_destination(dst, meta.is_dir())?;
                    std::fs::rename(src, &target).map_err(|e| {
                        NativeOpError::from_io(format!("move {}", src.display()), src, e)
                    })?;
                    return Ok(FileCopyResult {
                        src: src.to_path_buf(),
                        dst: target,
                        bytes: meta.len(),
                        blake3_hex: None,
                        skipped: false,
                        renamed: true,
                    });
                }
                ConflictPolicy::Replace => {}
            }
        }
        if std::fs::rename(src, dst).is_ok() {
            return Ok(FileCopyResult {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                bytes: meta.len(),
                blake3_hex: None,
                skipped: false,
                renamed: true,
            });
        }
        let mut verified_opts = *options;
        verified_opts.verify = VerifyMode::FullBlake3;
        let copied = portable::copy_file_portable(src, dst, &verified_opts, control, 0, progress)?;
        if !copied.skipped {
            std::fs::remove_file(src).map_err(|e| {
                NativeOpError::from_io(format!("remove moved source {}", src.display()), src, e)
            })?;
        }
        Ok(copied)
    }
}

/// Low-level rename honoring Windows exact long paths (used by swap-safe bulk rename).
pub(crate) fn rename_raw(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::fs::rename(win::wide::exact(from), win::wide::exact(to))
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(from, to)
    }
}

/// Permanently deletes files and directory trees in parallel without following symlinks/junctions.
pub fn delete_permanent(
    paths: &[PathBuf],
    control: &OpControl,
    threads: usize,
    progress: Option<ProgressFn<'_>>,
) -> DeleteReport {
    #[cfg(windows)]
    {
        win::fastdelete::delete_permanent(paths, control, threads, progress)
    }
    #[cfg(not(windows))]
    {
        portable::delete_permanent(paths, control, threads, progress)
    }
}

/// Moves items to the OS Recycle Bin (`rf_win_ops::fastrecycle` on Windows; MIT `trash` crate elsewhere).
pub fn move_to_recycle_bin(paths: &[PathBuf]) -> NativeOpResult<RecycleReport> {
    #[cfg(windows)]
    {
        Ok(win::recycle::move_to_recycle_bin(paths))
    }
    #[cfg(not(windows))]
    {
        let mut report = RecycleReport::default();
        if paths.is_empty() {
            return Ok(report);
        }
        match trash::delete_all(paths) {
            Ok(()) => report.recycled.extend_from_slice(paths),
            Err(e) => {
                for p in paths {
                    report
                        .failures
                        .push((p.clone(), format!("trash failed: {e}")));
                }
            }
        }
        Ok(report)
    }
}

/// Lists recoverable items currently in the Windows Recycle Bin for the volume containing `drive`.
pub fn list_recycle_bin(drive_root: &Path) -> NativeOpResult<Vec<RecycleItem>> {
    #[cfg(windows)]
    {
        win::recycle::list_recycle_bin(drive_root)
    }
    #[cfg(not(windows))]
    {
        let _ = drive_root;
        Err(NativeOpError::Unsupported {
            feature: "Recycle Bin listing (available on Windows)".to_owned(),
        })
    }
}

/// Restores a previously recycled item back to its original path (without overwriting existing files).
pub fn restore_recycle_item(item: &RecycleItem) -> NativeOpResult<PathBuf> {
    #[cfg(windows)]
    {
        win::recycle::restore_item(item)
    }
    #[cfg(not(windows))]
    {
        let _ = item;
        Err(NativeOpError::Unsupported {
            feature: "Recycle Bin restore (available on Windows)".to_owned(),
        })
    }
}

/// Permanently deletes a single item from the OS Recycle Bin (fast parallel engine on Windows).
pub fn delete_recycle_item_permanent(item: &RecycleItem) -> NativeOpResult<()> {
    #[cfg(windows)]
    {
        win::recycle::delete_item_permanent(item)
    }
    #[cfg(not(windows))]
    {
        let _ = item;
        Err(NativeOpError::Unsupported {
            feature: "Recycle Bin permanent delete (available on Windows)".to_owned(),
        })
    }
}

/// Empties all recoverable items in the OS Recycle Bin for the drive containing `drive_root`.
pub fn empty_recycle_bin(drive_root: &Path) -> NativeOpResult<usize> {
    #[cfg(windows)]
    {
        win::recycle::empty_recycle_bin(drive_root)
    }
    #[cfg(not(windows))]
    {
        let _ = drive_root;
        Err(NativeOpError::Unsupported {
            feature: "Empty Recycle Bin (available on Windows)".to_owned(),
        })
    }
}

/// Discovers mounted OS storage volumes (fixed drives, removable media, mapped network shares)
/// without spawning subprocesses or requiring manual connection setup.
#[must_use]
pub fn list_volumes() -> Vec<VolumeInfo> {
    #[cfg(windows)]
    {
        win::volumes::list_volumes()
    }
    #[cfg(not(windows))]
    {
        portable::list_volumes()
    }
}

/// Computes a `BLAKE3` digest for `path` with cooperative pause and cancellation.
pub fn blake3_file(path: &Path, control: &OpControl) -> NativeOpResult<(u64, String)> {
    let (len, hash) = portable::hash_file_blake3(path, control)?;
    Ok((len, hash.to_hex().to_string()))
}
