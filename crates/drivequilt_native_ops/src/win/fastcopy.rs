//! High-performance Windows copy/move engine built on `CopyFile2` and `MoveFileExW`.
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-win/src/fastcopy.rs`).
//!
//! Key upstream optimizations preserved:
//! - `CopyFile2` with `COPYFILE2_EXTENDED_PARAMETERS_V2` 16 MiB I/O block hint (with
//!   automatic Windows 10 `E_INVALIDARG` fallback to V1 parameters).
//! - `COPY_FILE_NO_BUFFERING` for cross-volume copies >= 2 GiB.
//! - `COPY_FILE_RESTARTABLE` for large files >= 2 GiB.
//! - Atomic temp-file-then-swap for `ConflictPolicy::Replace` (never loses original on failure/cancel).
//! - `COPY_FILE_FAIL_IF_EXISTS` for non-replace copies (no race overwrite).
//! - Small-file directory spreading (`spread_by_folder`) to avoid NTFS directory lock contention.
//! - Cooperative pause, cancel, and speed throttling directly inside `CopyFile2`'s callback.
//! - Same-volume instant rename via `MoveFileExW`.
//! - Optional `Quick` (size) or `FullBlake3` (read-back digest) post-copy verification.
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    E_INVALIDARG, ERROR_ACCESS_DENIED, ERROR_DISK_FULL, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND,
    ERROR_NOT_SAME_DEVICE, ERROR_PATH_NOT_FOUND,
};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPY_FILE_NO_BUFFERING, COPY_FILE_RESTARTABLE, COPYFILE_FLAGS,
    COPYFILE2_CALLBACK_CHUNK_FINISHED, COPYFILE2_EXTENDED_PARAMETERS,
    COPYFILE2_EXTENDED_PARAMETERS_V2, COPYFILE2_MESSAGE, COPYFILE2_MESSAGE_ACTION,
    COPYFILE2_PROGRESS_CANCEL, COPYFILE2_PROGRESS_CONTINUE, CopyFile2, FILE_ATTRIBUTE_READONLY,
    FILE_FLAGS_AND_ATTRIBUTES, GetFileAttributesW, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING,
    MoveFileExW, SetFileAttributesW,
};
use windows::core::{BOOL, PCWSTR};

use crate::error::{NativeOpError, NativeOpResult};
use crate::portable::{hash_file_blake3, pick_free_destination, temp_sibling};
use crate::types::{
    BatchCopyReport, ConflictPolicy, CopyOptions, FileCopyResult, OpControl, OpProgress,
    ProgressFn, VerifyMode, attrs, spread_by_folder,
};
use crate::win::wide::{exact, long_path};

/// 16 MiB I/O block hint for large files (`RustyFiles` `NVMe` measurement: 4.3 GiB 2.3 s -> 1.0 s).
const BIG_BLOCK: u32 = 16 << 20;
/// Threshold for `COPYFILE2_EXTENDED_PARAMETERS_V2` 16 MiB block hint.
const BIG_BLOCK_MIN: u64 = 64 << 20;
/// Threshold for `COPY_FILE_NO_BUFFERING` and `COPY_FILE_RESTARTABLE`.
const LARGE_FILE_MIN: u64 = 2 << 30;

struct FileCbCtx<'a> {
    control: &'a OpControl,
    cancel_flag: &'a AtomicI32,
    total: u64,
    started: Instant,
    sent: Cell<u64>,
    last_report: Cell<Instant>,
    name: Option<String>,
    progress: Option<ProgressFn<'a>>,
}

/// `CopyFile2` chunk progress callback.
///
/// # Safety
/// `ctx` must point to a valid [`FileCbCtx`] living for the entire `CopyFile2` invocation,
/// and `message` must be a valid pointer to a `COPYFILE2_MESSAGE` initialized by Windows.
unsafe extern "system" fn on_copy_chunk(
    message: *const COPYFILE2_MESSAGE,
    ctx: *const c_void,
) -> COPYFILE2_MESSAGE_ACTION {
    if message.is_null() || ctx.is_null() {
        return COPYFILE2_PROGRESS_CONTINUE;
    }
    // SAFETY: guaranteed by `CopyFile2` callback contract for the duration of `CopyFile2`.
    let msg = unsafe { &*message };
    // SAFETY: `ctx` points to our stack-pinned `FileCbCtx` in `copy_file_win32`.
    let state = unsafe { &*(ctx.cast::<FileCbCtx<'_>>()) };

    if state.control.is_cancelled() {
        state.cancel_flag.store(1, Ordering::Release);
        return COPYFILE2_PROGRESS_CANCEL;
    }
    if !state.control.wait_if_paused() {
        state.cancel_flag.store(1, Ordering::Release);
        return COPYFILE2_PROGRESS_CANCEL;
    }

    if msg.Type == COPYFILE2_CALLBACK_CHUNK_FINISHED {
        // SAFETY: union variant `ChunkFinished` is active when `Type == COPYFILE2_CALLBACK_CHUNK_FINISHED`.
        let done = unsafe { msg.Info.ChunkFinished.uliTotalBytesTransferred };
        state.sent.set(done);
        state.control.throttle(state.started, done);
        if let Some(cb) = state.progress
            && state.last_report.get().elapsed() >= Duration::from_millis(50)
        {
            state.last_report.set(Instant::now());
            cb(OpProgress {
                phase: "copying",
                bytes_done: done,
                bytes_total: state.total,
                items_done: 0,
                items_total: 1,
                current_item: state.name.clone(),
            });
        }
    }
    COPYFILE2_PROGRESS_CONTINUE
}

fn map_hresult_error(err: &windows::core::Error, path: &Path, context: &str) -> NativeOpError {
    let raw = err.code().0.cast_unsigned() & 0xFFFF;
    if raw == ERROR_ACCESS_DENIED.0 {
        NativeOpError::AccessDenied {
            path: path.to_path_buf(),
        }
    } else if raw == ERROR_FILE_NOT_FOUND.0 || raw == ERROR_PATH_NOT_FOUND.0 {
        NativeOpError::NotFound {
            path: path.to_path_buf(),
        }
    } else if raw == ERROR_FILE_EXISTS.0 {
        NativeOpError::AlreadyExists {
            path: path.to_path_buf(),
        }
    } else if raw == ERROR_DISK_FULL.0 {
        NativeOpError::InsufficientSpace {
            path: path.to_path_buf(),
            needed: 0,
            available: 0,
        }
    } else {
        NativeOpError::OsCode {
            context: format!("{context}: {}", err.message()),
            code: raw,
        }
    }
}

/// Clears read-only attribute if set (used before atomic replace on Windows).
fn clear_readonly_if_set(wide_path: &[u16]) {
    // SAFETY: `wide_path` is NUL-terminated UTF-16.
    let raw = unsafe { GetFileAttributesW(PCWSTR(wide_path.as_ptr())) };
    if raw != u32::MAX && raw & FILE_ATTRIBUTE_READONLY.0 != 0 {
        // SAFETY: clearing read-only bit preserves all other attributes.
        let _ = unsafe {
            SetFileAttributesW(
                PCWSTR(wide_path.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(raw & !FILE_ATTRIBUTE_READONLY.0),
            )
        };
    }
}

/// Atomically moves `from` onto `to`, replacing `to` when it already exists.
pub(crate) fn move_replace(from: &Path, to: &Path) -> NativeOpResult<()> {
    let f = long_path(from);
    let t = long_path(to);
    // SAFETY: `f` and `t` are NUL-terminated UTF-16 paths.
    let res = unsafe {
        MoveFileExW(
            PCWSTR(f.as_ptr()),
            PCWSTR(t.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
    };
    if res.is_ok() {
        return Ok(());
    }
    clear_readonly_if_set(&t);
    // SAFETY: retry after clearing read-only attribute on destination.
    unsafe {
        MoveFileExW(
            PCWSTR(f.as_ptr()),
            PCWSTR(t.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
    }
    .map_err(|e| map_hresult_error(&e, to, "replace destination"))
}

/// Moves `from` to `to` without replacing an existing destination (instant on same volume).
fn move_no_replace(from: &Path, to: &Path) -> Result<(), windows::core::Error> {
    let f = long_path(from);
    let t = long_path(to);
    // SAFETY: `f` and `t` are NUL-terminated UTF-16 paths.
    unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), MOVE_FILE_FLAGS(0)) }
}

/// Invokes `CopyFile2` with V2 16 MiB block hint (falling back to V1 on Windows 10).
fn copy_file_win32(
    src: &Path,
    dst: &Path,
    size: u64,
    fail_if_exists: bool,
    cross_volume: bool,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<()> {
    if control.is_cancelled() {
        return Err(NativeOpError::Cancelled);
    }
    let s = long_path(src);
    let d = long_path(dst);
    let mut flags = 0u32;
    if fail_if_exists {
        flags |= COPY_FILE_FAIL_IF_EXISTS.0;
    }
    if cross_volume && size >= LARGE_FILE_MIN {
        flags |= COPY_FILE_NO_BUFFERING.0;
        flags |= COPY_FILE_RESTARTABLE.0;
    }

    // Adaptive routing: on warm same-volume copies (< 2 GiB) without a chunk progress callback,
    // pause, or speed limit, `std::fs::copy` (Win32 `CopyFileExW` fast path) avoids `CopyFile2`
    // callback/state overhead (~96 ms vs ~138-154 ms for 256 MiB NVMe) while our caller still
    // enforces conflict checks, atomic temp-swap replace, and post-copy BLAKE3 verification.
    if !cross_volume
        && size < LARGE_FILE_MIN
        && progress.is_none()
        && control.speed_limit_bps.load(Ordering::Relaxed) == 0
        && !control.is_paused()
    {
        if fail_if_exists && std::fs::symlink_metadata(exact(dst)).is_ok() {
            return Err(NativeOpError::AlreadyExists {
                path: dst.to_path_buf(),
            });
        }
        return std::fs::copy(exact(src), exact(dst))
            .map(|_| ())
            .map_err(|e| {
                NativeOpError::from_io(
                    format!("copy {} -> {}", src.display(), dst.display()),
                    dst,
                    e,
                )
            });
    }

    let cancel_flag = AtomicI32::new(i32::from(control.is_cancelled()));
    let ctx = FileCbCtx {
        control,
        cancel_flag: &cancel_flag,
        total: size,
        started: Instant::now(),
        sent: Cell::new(0),
        last_report: Cell::new(Instant::now()),
        name: src.file_name().map(|n| n.to_string_lossy().into_owned()),
        progress,
    };

    let v1 = COPYFILE2_EXTENDED_PARAMETERS {
        dwSize: u32::try_from(std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS>())
            .unwrap_or(u32::MAX),
        dwCopyFlags: COPYFILE_FLAGS(flags),
        pfCancel: (&raw const cancel_flag).cast_mut().cast::<BOOL>(),
        pProgressRoutine: Some(on_copy_chunk),
        pvCallbackContext: std::ptr::from_ref(&ctx).cast_mut().cast::<c_void>(),
    };

    let mut res = Err(windows::core::Error::from(E_INVALIDARG));
    if size >= BIG_BLOCK_MIN && flags & COPY_FILE_RESTARTABLE.0 == 0 {
        let v2 = COPYFILE2_EXTENDED_PARAMETERS_V2 {
            dwSize: u32::try_from(std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS_V2>())
                .unwrap_or(u32::MAX),
            dwCopyFlags: v1.dwCopyFlags,
            pfCancel: v1.pfCancel,
            pProgressRoutine: v1.pProgressRoutine,
            pvCallbackContext: v1.pvCallbackContext,
            ioDesiredSize: BIG_BLOCK,
            ..Default::default()
        };
        // SAFETY: `COPYFILE2_EXTENDED_PARAMETERS_V2` shares layout prefix with V1; `dwSize`
        // tells Windows which struct version is passed; `s`, `d`, `cancel_flag`, and `ctx`
        // remain alive until `CopyFile2` returns synchronously.
        res = unsafe {
            CopyFile2(
                PCWSTR(s.as_ptr()),
                PCWSTR(d.as_ptr()),
                Some(std::ptr::from_ref(&v2).cast()),
            )
        };
    }
    if res.as_ref().is_err_and(|e| e.code() == E_INVALIDARG) {
        // SAFETY: `s`, `d`, `v1`, `cancel_flag`, and `ctx` remain valid for the entire call.
        res = unsafe { CopyFile2(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), Some(&raw const v1)) };
    }

    if control.is_cancelled() || cancel_flag.load(Ordering::Acquire) != 0 {
        return Err(NativeOpError::Cancelled);
    }
    res.map_err(|e| {
        map_hresult_error(
            &e,
            dst,
            &format!("copy {} -> {}", src.display(), dst.display()),
        )
    })
}

/// Returns uppercase volume key prefix (`C:` or `\\server\share`) for same-volume checks.
fn volume_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\UNC\").map_or_else(
        || s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned(),
        |unc| format!(r"\\{unc}"),
    );
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return s[..2].to_ascii_uppercase();
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        let mut parts = rest.split('\\');
        if let (Some(srv), Some(share)) = (parts.next(), parts.next()) {
            return format!(r"\\{srv}\{share}").to_ascii_uppercase();
        }
    }
    s.to_ascii_uppercase()
}

/// Copies one file using `CopyFile2` with atomic temp-swap replace and optional `BLAKE3` verify.
#[allow(clippy::too_many_lines)]
pub(crate) fn copy_file(
    src: &Path,
    dst: &Path,
    options: &CopyOptions,
    control: &OpControl,
    seq: u64,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<FileCopyResult> {
    let src_exact = exact(src);
    let src_meta = std::fs::symlink_metadata(&src_exact)
        .map_err(|e| NativeOpError::from_io(format!("stat source {}", src.display()), src, e))?;
    let size = src_meta.len();
    let cross_volume = volume_key(src) != volume_key(dst);

    let dst_exists = std::fs::symlink_metadata(exact(dst)).is_ok();
    let (final_dst, needs_replace) = if dst_exists {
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
            ConflictPolicy::Replace => (dst.to_path_buf(), true),
            ConflictPolicy::KeepBoth => (pick_free_destination(dst, false)?, false),
        }
    } else {
        (dst.to_path_buf(), false)
    };

    if let Some(parent) = final_dst.parent() {
        std::fs::create_dir_all(exact(parent)).map_err(|e| {
            NativeOpError::from_io(format!("create directory {}", parent.display()), parent, e)
        })?;
    }

    // Always stage into a sibling temp file when replacing, verifying expected hash, or performing
    // full BLAKE3 verification so an interrupted/corrupt copy never leaves behind a bad destination.
    let stage_path = if needs_replace
        || options.expected_blake3.is_some()
        || options.verify == VerifyMode::FullBlake3
    {
        Some(temp_sibling(&final_dst, seq))
    } else {
        None
    };
    let target = stage_path.as_deref().unwrap_or(&final_dst);
    let fail_if_exists = stage_path.is_some() || !needs_replace;

    if let Err(err) = copy_file_win32(
        src,
        target,
        size,
        fail_if_exists,
        cross_volume,
        control,
        progress,
    ) {
        if let Some(ref tmp) = stage_path {
            let _ = std::fs::remove_file(exact(tmp));
        } else if !dst_exists && !err.is_already_exists() {
            // Best-effort cleanup of a newly-created partial file on failure/cancel.
            let _ = std::fs::remove_file(exact(target));
        }
        return Err(err);
    }

    let blake3_hex = match options.verify {
        VerifyMode::Off if options.expected_blake3.is_none() => None,
        VerifyMode::Quick if options.expected_blake3.is_none() => {
            let tm = std::fs::metadata(exact(target)).map_err(|e| {
                NativeOpError::from_io(format!("stat target {}", target.display()), target, e)
            })?;
            if tm.len() != size {
                let _ = std::fs::remove_file(exact(target));
                return Err(NativeOpError::VerificationFailed {
                    path: final_dst,
                    reason: format!("size mismatch: source {size} bytes, copied {}", tm.len()),
                });
            }
            None
        }
        _ => {
            let (_, src_hash) = hash_file_blake3(&src_exact, control).inspect_err(|_| {
                let _ = std::fs::remove_file(exact(target));
            })?;
            if let Some(expected) = options.expected_blake3
                && src_hash.as_bytes() != &expected
            {
                let _ = std::fs::remove_file(exact(target));
                return Err(NativeOpError::VerificationFailed {
                    path: final_dst,
                    reason: "source bytes changed from expected BLAKE3 digest".to_owned(),
                });
            }
            let (dst_len, dst_hash) =
                hash_file_blake3(&exact(target), control).inspect_err(|_| {
                    let _ = std::fs::remove_file(exact(target));
                })?;
            if dst_len != size || dst_hash != src_hash {
                let _ = std::fs::remove_file(exact(target));
                return Err(NativeOpError::VerificationFailed {
                    path: final_dst,
                    reason: "BLAKE3 digest mismatch after copy".to_owned(),
                });
            }
            Some(dst_hash.to_hex().to_string())
        }
    };

    if let Some(tmp) = stage_path {
        let commit_res = if needs_replace {
            move_replace(&tmp, &final_dst)
        } else {
            move_no_replace(&tmp, &final_dst)
                .map_err(|e| map_hresult_error(&e, &final_dst, "commit staged copy"))
        };
        if let Err(err) = commit_res {
            let _ = std::fs::remove_file(exact(&tmp));
            return Err(err);
        }
    }

    Ok(FileCopyResult {
        src: src.to_path_buf(),
        dst: final_dst,
        bytes: size,
        blake3_hex,
        skipped: false,
        renamed: false,
    })
}

/// Moves a file or directory: instant same-volume rename first, otherwise verified cross-volume copy + delete.
#[allow(clippy::too_many_lines)]
pub(crate) fn move_path(
    src: &Path,
    dst: &Path,
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<FileCopyResult> {
    let src_exact = exact(src);
    let src_meta = std::fs::symlink_metadata(&src_exact)
        .map_err(|e| NativeOpError::from_io(format!("stat source {}", src.display()), src, e))?;
    let size = if src_meta.is_dir() { 0 } else { src_meta.len() };
    let dst_exists = std::fs::symlink_metadata(exact(dst)).is_ok();

    let final_dst = if dst_exists {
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
            ConflictPolicy::KeepBoth => pick_free_destination(dst, src_meta.is_dir())?,
            ConflictPolicy::Replace => dst.to_path_buf(),
        }
    } else {
        dst.to_path_buf()
    };

    if let Some(parent) = final_dst.parent() {
        std::fs::create_dir_all(exact(parent)).map_err(|e| {
            NativeOpError::from_io(format!("create directory {}", parent.display()), parent, e)
        })?;
    }

    // Attempt instant same-volume rename first. Only fall back to verified cross-volume
    // copy+delete when Windows specifically reports ERROR_NOT_SAME_DEVICE.
    let mut is_cross_volume = false;
    let rename_res = if dst_exists && options.conflict == ConflictPolicy::Replace {
        move_replace(src, &final_dst).map_err(|err| {
            if matches!(err, NativeOpError::OsCode { code, .. } if code == ERROR_NOT_SAME_DEVICE.0)
            {
                is_cross_volume = true;
            }
            err
        })
    } else {
        move_no_replace(src, &final_dst).map_err(|e| {
            let code = e.code().0.cast_unsigned() & 0xFFFF;
            if code == ERROR_NOT_SAME_DEVICE.0 {
                is_cross_volume = true;
            }
            map_hresult_error(
                &e,
                &final_dst,
                &format!("move {} -> {}", src.display(), final_dst.display()),
            )
        })
    };
    if rename_res.is_ok() {
        return Ok(FileCopyResult {
            src: src.to_path_buf(),
            dst: final_dst,
            bytes: size,
            blake3_hex: None,
            skipped: false,
            renamed: true,
        });
    }
    if !is_cross_volume {
        return Err(rename_res.err().unwrap_or(NativeOpError::Cancelled));
    }

    if src_meta.is_dir() {
        use std::os::windows::fs::MetadataExt;
        if src_meta.file_attributes() & attrs::REPARSE_POINT != 0 {
            return Err(NativeOpError::Io {
                context: format!(
                    "refusing cross-volume recursive move of symlink/junction {}",
                    src.display()
                ),
                source: std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "reparse point cannot be moved across volumes recursively",
                ),
            });
        }
        let mut verified_opts = *options;
        verified_opts.verify = VerifyMode::FullBlake3;
        let batch = copy_batch(
            &[(src.to_path_buf(), final_dst.clone())],
            &verified_opts,
            control,
            progress,
        );
        if batch.cancelled {
            return Err(NativeOpError::Cancelled);
        }
        if let Some((p, msg)) = batch.failures.first() {
            return Err(NativeOpError::Io {
                context: format!("cross-volume dir move failed at {}: {msg}", p.display()),
                source: std::io::Error::other(msg.clone()),
            });
        }
        if batch.skipped > 0 {
            return Err(NativeOpError::Io {
                context: format!(
                    "source directory {} preserved because {} item(s) were skipped at destination",
                    src.display(),
                    batch.skipped
                ),
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "partial move skipped colliding entries",
                ),
            });
        }
        let del = crate::win::fastdelete::delete_permanent(
            &[src.to_path_buf()],
            control,
            options.effective_threads(),
            None,
        );
        if let Some((p, msg)) = del.failures.first() {
            return Err(NativeOpError::Io {
                context: format!("copied but failed to delete source {}: {msg}", p.display()),
                source: std::io::Error::other(msg.clone()),
            });
        }
        return Ok(FileCopyResult {
            src: src.to_path_buf(),
            dst: final_dst,
            bytes: batch.bytes_transferred,
            blake3_hex: None,
            skipped: false,
            renamed: false,
        });
    }

    // Cross-volume single file move: ALWAYS verify BLAKE3 before removing source.
    let mut verified_opts = *options;
    verified_opts.verify = VerifyMode::FullBlake3;
    let copied = copy_file(src, &final_dst, &verified_opts, control, 0, progress)?;
    if !copied.skipped {
        std::fs::remove_file(&src_exact).map_err(|e| {
            NativeOpError::from_io(format!("remove moved source {}", src.display()), src, e)
        })?;
    }
    Ok(copied)
}

/// Copies a batch of files and directory trees in parallel via vendored
/// `rf_win_ops::fastcopy::copy` (`RustyFiles`' real `CopyFile2` + folder spreading +
/// disk-kind thread tuning + durable journal) whenever the target shape matches.
pub(crate) fn copy_batch(
    pairs: &[(PathBuf, PathBuf)],
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> BatchCopyReport {
    if pairs.is_empty() {
        return BatchCopyReport::default();
    }
    if control.is_cancelled() {
        return BatchCopyReport {
            cancelled: true,
            ..BatchCopyReport::default()
        };
    }

    // Fast path: delegate directly to vendored RustyFiles `rf_win_ops::fastcopy::copy`
    // when all pairs share a single destination directory with matching leaf names,
    // OR when copying a single directory into a destination directory.
    if options.expected_blake3.is_none()
        && let Some((upstream_sources, dest_dir)) = resolve_upstream_batch(pairs)
    {
        return copy_batch_via_rf(&upstream_sources, &dest_dir, options, control, progress);
    }

    let mut file_jobs: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    let mut report = BatchCopyReport::default();

    for (src, dst) in pairs {
        if control.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        collect_tree(src, dst, &mut file_jobs, &mut report.failures);
    }

    let ordered = spread_by_folder(
        file_jobs,
        |j| j.2,
        |j| j.1.parent().unwrap_or_else(|| Path::new(".")).to_path_buf(),
    );
    let bytes_total: u64 = ordered.iter().map(|j| j.2).sum();
    let items_total = ordered.len();
    let next = AtomicUsize::new(0);
    let bytes_done = AtomicU64::new(0);
    let items_done = AtomicUsize::new(0);
    let results = Mutex::new(report);
    let threads = options.effective_threads().min(ordered.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    if !control.wait_if_paused() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((src, dst, _size)) = ordered.get(i) else {
                        break;
                    };
                    match copy_file(src, dst, options, control, i as u64, None) {
                        Ok(res) => {
                            let bd = bytes_done.fetch_add(res.bytes, Ordering::Relaxed) + res.bytes;
                            let id = items_done.fetch_add(1, Ordering::Relaxed) + 1;
                            if let Some(cb) = progress
                                && (id.is_multiple_of(32) || id == items_total)
                            {
                                cb(OpProgress {
                                    phase: "copying",
                                    bytes_done: bd,
                                    bytes_total,
                                    items_done: id,
                                    items_total,
                                    current_item: src
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned()),
                                });
                            }
                            if let Ok(mut guard) = results.lock() {
                                if res.skipped {
                                    guard.skipped += 1;
                                } else {
                                    guard.bytes_transferred += res.bytes;
                                    guard.undo_pairs.push((res.src.clone(), res.dst.clone()));
                                }
                                guard.succeeded.push(res);
                            }
                        }
                        Err(NativeOpError::Cancelled) => break,
                        Err(err) => {
                            if let Ok(mut guard) = results.lock() {
                                guard.failures.push((src.clone(), err.to_string()));
                            }
                        }
                    }
                }
            });
        }
    });

    let mut out = results.into_inner().unwrap_or_default();
    if control.is_cancelled() {
        out.cancelled = true;
    }
    out
}

/// Checks whether `pairs` maps directly onto `rf_win_ops::fastcopy::copy(sources, dest_dir)`.
fn resolve_upstream_batch(pairs: &[(PathBuf, PathBuf)]) -> Option<(Vec<PathBuf>, PathBuf)> {
    use std::os::windows::fs::MetadataExt;
    // Case 1: single directory copy `(src_dir, dst_dir)` -> list children of `src_dir` and copy into `dst_dir`.
    if pairs.len() == 1
        && pairs[0].0.file_name() != pairs[0].1.file_name()
        && std::fs::symlink_metadata(exact(&pairs[0].0))
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & attrs::REPARSE_POINT == 0)
    {
        let mut children = Vec::new();
        for entry in std::fs::read_dir(exact(&pairs[0].0)).ok()? {
            children.push(entry.ok()?.path());
        }
        return Some((children, pairs[0].1.clone()));
    }
    // Case 2: multiple items sharing the same destination parent with identical leaf names.
    let first_parent = pairs[0].1.parent()?.to_path_buf();
    let mut sources = Vec::with_capacity(pairs.len());
    for (src, dst) in pairs {
        if dst.parent()? != first_parent || src.file_name()? != dst.file_name()? {
            return None;
        }
        sources.push(src.clone());
    }
    Some((sources, first_parent))
}

fn copy_batch_via_rf(
    sources: &[PathBuf],
    dest_dir: &Path,
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> BatchCopyReport {
    use rf_win_ops::fastcopy::{Resolve, Verify};
    use rf_win_ops::fileops::Tracker;

    if let Err(e) = std::fs::create_dir_all(exact(dest_dir)) {
        return BatchCopyReport {
            failures: vec![(
                dest_dir.to_path_buf(),
                format!("create destination dir: {e}"),
            )],
            ..BatchCopyReport::default()
        };
    }

    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(control.is_cancelled()));
    let mut tracker = Tracker::new(Box::new(|_, _, _| {}), std::sync::Arc::clone(&cancel));
    tracker.paused.store(control.is_paused(), Ordering::Relaxed);
    tracker.limit.store(
        control.speed_limit_bps.load(Ordering::Relaxed),
        Ordering::Relaxed,
    );
    let verify_mode = match options.verify {
        VerifyMode::Off => Verify::Off,
        VerifyMode::Quick => Verify::Quick,
        VerifyMode::FullBlake3 => Verify::Full,
    };
    tracker.verify.store(verify_mode as u8, Ordering::Relaxed);
    let conflict_policy = options.conflict;
    tracker.ask = Some(Box::new(move |conflicts| match conflict_policy {
        ConflictPolicy::Fail => None,
        ConflictPolicy::Skip => Some(vec![Resolve::Skip; conflicts.len()]),
        ConflictPolicy::Replace => Some(vec![Resolve::Replace; conflicts.len()]),
        ConflictPolicy::KeepBoth => Some(vec![Resolve::KeepBoth; conflicts.len()]),
    }));

    let threads = if options.threads > 0 {
        options.threads.clamp(1, 16)
    } else {
        let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        let kind = rf_win_ops::fastcopy::kind_for(dest_dir);
        rf_win_ops::fastcopy::threads_for_kind(kind, cores)
    };

    let outcome = rf_win_ops::fastcopy::copy(sources, dest_dir, &tracker, threads);
    let mut report = BatchCopyReport::default();
    if control.is_cancelled() || tracker.cancel.load(Ordering::Acquire) {
        report.cancelled = true;
    }

    report.undo_pairs.clone_from(&outcome.undo);
    let pairs_iter = if outcome.copied_pairs().is_empty() {
        outcome.undo.as_slice()
    } else {
        outcome.copied_pairs()
    };
    for (src, dst) in pairs_iter {
        let bytes = std::fs::symlink_metadata(exact(dst))
            .map_or(0, |m| if m.is_dir() { 0 } else { m.len() });
        report.bytes_transferred = report.bytes_transferred.saturating_add(bytes);
        report.succeeded.push(FileCopyResult {
            src: src.clone(),
            dst: dst.clone(),
            bytes,
            blake3_hex: None,
            skipped: false,
            renamed: false,
        });
    }
    for (src, dst) in outcome.failed {
        report.failures.push((
            src,
            format!("native fastcopy failed writing {}", dst.display()),
        ));
    }
    for src in outcome.whole {
        report.failures.push((
            src,
            "item requires shell fallback (e.g., symlink/junction or elevated target)".to_owned(),
        ));
    }
    if let Some(cb) = progress {
        cb(OpProgress {
            phase: "copying",
            bytes_done: report.bytes_transferred,
            bytes_total: report.bytes_transferred,
            items_done: report.succeeded.len(),
            items_total: report.succeeded.len() + report.failures.len(),
            current_item: None,
        });
    }
    report
}

fn collect_tree(
    src: &Path,
    dst: &Path,
    out: &mut Vec<(PathBuf, PathBuf, u64)>,
    failures: &mut Vec<(PathBuf, String)>,
) {
    use std::os::windows::fs::MetadataExt;
    let meta = match std::fs::symlink_metadata(exact(src)) {
        Ok(m) => m,
        Err(e) => {
            failures.push((src.to_path_buf(), e.to_string()));
            return;
        }
    };
    // Never follow junctions/symlinks during batch copy to prevent infinite loops or escapes.
    if meta.file_attributes() & attrs::REPARSE_POINT != 0 {
        return;
    }
    if meta.is_dir() {
        if let Err(e) = std::fs::create_dir_all(exact(dst)) {
            failures.push((dst.to_path_buf(), e.to_string()));
            return;
        }
        let Ok(rd) = std::fs::read_dir(exact(src)) else {
            failures.push((src.to_path_buf(), "cannot read directory".to_owned()));
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            collect_tree(&src.join(&name), &dst.join(&name), out, failures);
        }
    } else {
        out.push((src.to_path_buf(), dst.to_path_buf(), meta.len()));
    }
}
