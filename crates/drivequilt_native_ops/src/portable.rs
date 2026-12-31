//! Cross-platform portable fallback implementations (also used by non-Windows targets).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::error::{NativeOpError, NativeOpResult};
use crate::rename::free_name;
#[cfg(not(windows))]
use crate::types::{
    BatchCopyReport, ConflictPolicy, CopyOptions, DeleteReport, FileCopyResult, NativeEntry,
    NativeEntryKind, OpControl, OpProgress, ProgressFn, VerifyMode, attrs, system_time_to_unix_ms,
};
#[cfg(windows)]
use crate::types::{
    BatchCopyReport, ConflictPolicy, CopyOptions, DeleteReport, FileCopyResult, NativeEntryKind,
    OpControl, OpProgress, ProgressFn, VerifyMode, attrs, system_time_to_unix_ms,
};

const COPY_BUF_SIZE: usize = 1024 * 1024; // 1 MiB streaming buffer

/// Portable directory listing using `std::fs::read_dir`.
#[cfg(not(windows))]
pub(crate) fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| NativeOpError::from_io(format!("list directory {}", dir.display()), dir, e))?;
    let mut batch = Vec::with_capacity(batch_size.clamp(64, 4096));
    let mut total = 0usize;
    for entry_res in rd {
        if cancelled() {
            return Err(NativeOpError::Cancelled);
        }
        let entry = entry_res.map_err(|e| {
            NativeOpError::from_io(format!("read directory entry {}", dir.display()), dir, e)
        })?;
        let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| {
            NativeOpError::from_io(format!("stat {}", entry.path().display()), entry.path(), e)
        })?;
        batch.push(meta_to_entry(
            entry.file_name().to_string_lossy().into_owned(),
            &meta,
        ));
        if batch.len() >= batch_size.max(1) {
            total += batch.len();
            on_batch(std::mem::replace(
                &mut batch,
                Vec::with_capacity(batch_size.clamp(64, 4096)),
            ));
        }
    }
    if !batch.is_empty() {
        total += batch.len();
        on_batch(batch);
    }
    Ok(total)
}

/// Portable single-entry metadata lookup.
#[cfg(not(windows))]
pub(crate) fn stat_entry(path: &Path) -> NativeOpResult<Option<NativeEntry>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            Ok(Some(meta_to_entry(name, &meta)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(NativeOpError::from_io(
            format!("stat {}", path.display()),
            path,
            e,
        )),
    }
}

/// Converts `std::fs::Metadata` to [`NativeEntry`].
#[cfg(not(windows))]
fn meta_to_entry(name: String, meta: &std::fs::Metadata) -> NativeEntry {
    let ft = meta.file_type();
    let is_reparse = ft.is_symlink();
    let kind = if is_reparse {
        NativeEntryKind::Symlink
    } else if ft.is_dir() {
        NativeEntryKind::Directory
    } else {
        NativeEntryKind::File
    };
    let mut attributes = 0u32;
    if kind == NativeEntryKind::Directory {
        attributes |= attrs::DIRECTORY;
    }
    if is_reparse {
        attributes |= attrs::REPARSE_POINT;
    }
    if meta.permissions().readonly() {
        attributes |= attrs::READONLY;
    }
    if name.starts_with('.') {
        attributes |= attrs::HIDDEN;
    }
    NativeEntry {
        name,
        kind,
        size_bytes: if kind == NativeEntryKind::File {
            meta.len()
        } else {
            0
        },
        modified_ms: meta.modified().ok().and_then(system_time_to_unix_ms),
        created_ms: meta.created().ok().and_then(system_time_to_unix_ms),
        attributes,
        is_reparse,
        is_cloud_placeholder: false,
    }
}

/// Computes `BLAKE3` hash of a file on disk using buffered streaming reads.
pub(crate) fn hash_file_blake3(
    path: &Path,
    control: &OpControl,
) -> NativeOpResult<(u64, blake3::Hash)> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| NativeOpError::from_io(format!("open {}", path.display()), path, e))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        if !control.wait_if_paused() {
            return Err(NativeOpError::Cancelled);
        }
        let n = file
            .read(&mut buf)
            .map_err(|e| NativeOpError::from_io(format!("read {}", path.display()), path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, hasher.finalize()))
}

/// Resolves destination collision under `KeepBoth`.
pub(crate) fn pick_free_destination(dst: &Path, is_dir: bool) -> NativeOpResult<PathBuf> {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| NativeOpError::InvalidName {
            reason: format!("destination has no filename: {}", dst.display()),
        })?;
    let chosen = free_name(&name, is_dir, |cand| parent.join(cand).exists()).ok_or_else(|| {
        NativeOpError::AlreadyExists {
            path: dst.to_path_buf(),
        }
    })?;
    Ok(parent.join(chosen))
}

/// Generates a sibling temporary filename for atomic replace.
pub(crate) fn temp_sibling(dst: &Path, seq: u64) -> PathBuf {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let name = dst
        .file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
    parent.join(format!(".{name}.{}.{seq}.dqpart", std::process::id()))
}

/// Portable single-file copy with atomic temp-swap replace, progress, pause, cancel, and verification.
#[allow(dead_code, clippy::too_many_lines)]
pub(crate) fn copy_file_portable(
    src: &Path,
    dst: &Path,
    options: &CopyOptions,
    control: &OpControl,
    seq: u64,
    progress: Option<ProgressFn<'_>>,
) -> NativeOpResult<FileCopyResult> {
    let src_meta = std::fs::symlink_metadata(src)
        .map_err(|e| NativeOpError::from_io(format!("stat source {}", src.display()), src, e))?;
    let total_size = src_meta.len();
    let dst_exists = std::fs::symlink_metadata(dst).is_ok();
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
            ConflictPolicy::Replace => dst.to_path_buf(),
            ConflictPolicy::KeepBoth => pick_free_destination(dst, false)?,
        }
    } else {
        dst.to_path_buf()
    };

    if let Some(parent) = final_dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            NativeOpError::from_io(format!("create directory {}", parent.display()), parent, e)
        })?;
    }

    let tmp = temp_sibling(&final_dst, seq);
    let mut reader = std::fs::File::open(src)
        .map_err(|e| NativeOpError::from_io(format!("open source {}", src.display()), src, e))?;
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| {
            NativeOpError::from_io(format!("create staging {}", tmp.display()), &tmp, e)
        })?;

    let mut hasher = (options.verify == VerifyMode::FullBlake3
        || options.expected_blake3.is_some())
    .then(blake3::Hasher::new);
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut done = 0u64;
    let started = Instant::now();
    let mut last_report = Instant::now();

    let copy_res = (|| -> NativeOpResult<()> {
        loop {
            if !control.wait_if_paused() {
                return Err(NativeOpError::Cancelled);
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| NativeOpError::from_io(format!("read {}", src.display()), src, e))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| NativeOpError::from_io(format!("write {}", tmp.display()), &tmp, e))?;
            if let Some(ref mut h) = hasher {
                h.update(&buf[..n]);
            }
            done = done.saturating_add(n as u64);
            control.throttle(started, done);
            if let Some(cb) = progress
                && last_report.elapsed() >= Duration::from_millis(50)
            {
                last_report = Instant::now();
                cb(OpProgress {
                    phase: "copying",
                    bytes_done: done,
                    bytes_total: total_size,
                    items_done: 0,
                    items_total: 1,
                    current_item: src.file_name().map(|n| n.to_string_lossy().into_owned()),
                });
            }
        }
        writer
            .sync_all()
            .map_err(|e| NativeOpError::from_io(format!("sync {}", tmp.display()), &tmp, e))?;
        Ok(())
    })();

    drop(writer);
    if let Err(err) = copy_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }

    let src_digest = hasher.map(|h| h.finalize());
    if let (Some(expected), Some(actual)) = (options.expected_blake3, src_digest)
        && actual.as_bytes() != &expected
    {
        let _ = std::fs::remove_file(&tmp);
        return Err(NativeOpError::VerificationFailed {
            path: final_dst,
            reason: "source bytes did not match expected BLAKE3 digest".to_owned(),
        });
    }

    // Verify staged file before swapping into place.
    let blake3_hex = match options.verify {
        VerifyMode::Off => None,
        VerifyMode::Quick => {
            let tm = std::fs::metadata(&tmp).map_err(|e| {
                NativeOpError::from_io(format!("stat staging {}", tmp.display()), &tmp, e)
            })?;
            if tm.len() != done {
                let _ = std::fs::remove_file(&tmp);
                return Err(NativeOpError::VerificationFailed {
                    path: final_dst,
                    reason: format!("size mismatch: copied {done} bytes, staged {}", tm.len()),
                });
            }
            None
        }
        VerifyMode::FullBlake3 => {
            let (dst_len, dst_hash) = hash_file_blake3(&tmp, control).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })?;
            if dst_len != done || src_digest.is_some_and(|s| s != dst_hash) {
                let _ = std::fs::remove_file(&tmp);
                return Err(NativeOpError::VerificationFailed {
                    path: final_dst,
                    reason: "destination BLAKE3 digest mismatch".to_owned(),
                });
            }
            Some(dst_hash.to_hex().to_string())
        }
    };

    // Atomic commit into place.
    let rename_res = if options.conflict == ConflictPolicy::Replace {
        #[cfg(windows)]
        {
            crate::win::fastcopy::move_replace(&tmp, &final_dst)
        }
        #[cfg(not(windows))]
        {
            std::fs::rename(&tmp, &final_dst).map_err(|e| {
                NativeOpError::from_io(
                    format!("commit {} -> {}", tmp.display(), final_dst.display()),
                    &final_dst,
                    e,
                )
            })
        }
    } else {
        std::fs::hard_link(&tmp, &final_dst)
            .map_err(|e| {
                NativeOpError::from_io(
                    format!("commit no-replace {}", final_dst.display()),
                    &final_dst,
                    e,
                )
            })
            .map(|()| {
                let _ = std::fs::remove_file(&tmp);
            })
    };
    if let Err(err) = rename_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }

    Ok(FileCopyResult {
        src: src.to_path_buf(),
        dst: final_dst,
        bytes: done,
        blake3_hex,
        skipped: false,
        renamed: false,
    })
}

/// Portable parallel permanent delete (reparse-point safe, deepest-first folders).
#[cfg(not(windows))]
pub(crate) fn delete_permanent(
    paths: &[PathBuf],
    control: &OpControl,
    threads: usize,
    progress: Option<ProgressFn<'_>>,
) -> DeleteReport {
    let mut files = Vec::new();
    let mut links = Vec::new();
    let mut dirs = Vec::new();
    let mut report = DeleteReport::default();

    for root in paths {
        if control.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        let Ok(meta) = std::fs::symlink_metadata(root) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            links.push(root.clone());
        } else if meta.is_dir() {
            let mut stack = vec![root.clone()];
            while let Some(d) = stack.pop() {
                if control.is_cancelled() {
                    report.cancelled = true;
                    return report;
                }
                let Ok(rd) = std::fs::read_dir(&d) else {
                    report
                        .failures
                        .push((d, "cannot read directory".to_owned()));
                    continue;
                };
                for e in rd.flatten() {
                    let p = e.path();
                    if let Ok(m) = std::fs::symlink_metadata(&p) {
                        if m.file_type().is_symlink() {
                            links.push(p);
                        } else if m.is_dir() {
                            stack.push(p);
                        } else {
                            files.push(p);
                        }
                    }
                }
                dirs.push(d);
            }
        } else {
            files.push(root.clone());
        }
    }

    let total_items = files.len() + links.len() + dirs.len();
    let next = AtomicUsize::new(0);
    let deleted_files = AtomicUsize::new(0);
    let failures: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
    let workers = threads.clamp(1, files.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    if !control.wait_if_paused() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(f) = files.get(i) else { break };
                    match std::fs::remove_file(f) {
                        Ok(()) => {
                            let d = deleted_files.fetch_add(1, Ordering::Relaxed) + 1;
                            if let Some(cb) = progress
                                && d.is_multiple_of(128)
                            {
                                cb(OpProgress {
                                    phase: "deleting",
                                    bytes_done: 0,
                                    bytes_total: 0,
                                    items_done: d,
                                    items_total: total_items,
                                    current_item: f
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned()),
                                });
                            }
                        }
                        Err(e) => {
                            if let Ok(mut guard) = failures.lock() {
                                guard.push((f.clone(), e.to_string()));
                            }
                        }
                    }
                }
            });
        }
    });

    report.files_deleted = deleted_files.load(Ordering::Relaxed);
    if control.is_cancelled() {
        report.cancelled = true;
        return report;
    }

    for l in links {
        if control.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        match std::fs::remove_file(&l).or_else(|_| std::fs::remove_dir(&l)) {
            Ok(()) => report.dirs_deleted += 1,
            Err(e) => report.failures.push((l, e.to_string())),
        }
    }
    for d in dirs.into_iter().rev() {
        if control.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        match std::fs::remove_dir(&d) {
            Ok(()) => report.dirs_deleted += 1,
            Err(e) => report.failures.push((d, e.to_string())),
        }
    }
    if let Ok(mut guard) = failures.lock() {
        report.failures.append(&mut *guard);
    }
    report
}

/// Portable batch directory/file copy using [`copy_file_portable`] with small-file folder spreading.
#[cfg(not(windows))]
pub(crate) fn copy_batch(
    pairs: &[(PathBuf, PathBuf)],
    options: &CopyOptions,
    control: &OpControl,
    progress: Option<ProgressFn<'_>>,
) -> BatchCopyReport {
    let mut file_jobs: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    let mut report = BatchCopyReport::default();

    for (src, dst) in pairs {
        if control.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        collect_copy_tree(src, dst, &mut file_jobs, &mut report.failures);
    }

    let ordered = crate::types::spread_by_folder(
        file_jobs,
        |j| j.2,
        |j| j.1.parent().unwrap_or_else(|| Path::new(".")).to_path_buf(),
    );
    let bytes_total: u64 = ordered.iter().map(|j| j.2).sum();
    let items_total = ordered.len();
    let next = AtomicUsize::new(0);
    let bytes_done = AtomicU64::new(0);
    let items_done = AtomicUsize::new(0);
    let results: Mutex<BatchCopyReport> = Mutex::new(report);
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
                    match copy_file_portable(src, dst, options, control, i as u64, None) {
                        Ok(res) => {
                            let bd = bytes_done.fetch_add(res.bytes, Ordering::Relaxed) + res.bytes;
                            let id = items_done.fetch_add(1, Ordering::Relaxed) + 1;
                            if let Some(cb) = progress
                                && (id.is_multiple_of(16) || id == items_total)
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

#[allow(dead_code)]
fn collect_copy_tree(
    src: &Path,
    dst: &Path,
    out: &mut Vec<(PathBuf, PathBuf, u64)>,
    failures: &mut Vec<(PathBuf, String)>,
) {
    let meta = match std::fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => {
            failures.push((src.to_path_buf(), e.to_string()));
            return;
        }
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        if let Err(e) = std::fs::create_dir_all(dst) {
            failures.push((dst.to_path_buf(), e.to_string()));
            return;
        }
        let Ok(rd) = std::fs::read_dir(src) else {
            failures.push((src.to_path_buf(), "cannot read directory".to_owned()));
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            collect_copy_tree(&src.join(&name), &dst.join(&name), out, failures);
        }
    } else {
        out.push((src.to_path_buf(), dst.to_path_buf(), meta.len()));
    }
}

/// Portable volume discovery for Linux/macOS targets.
#[cfg(not(windows))]
pub(crate) fn list_volumes() -> Vec<crate::types::VolumeInfo> {
    use crate::types::{VolumeInfo, VolumeKind};
    let mut out = vec![VolumeInfo {
        root: PathBuf::from("/"),
        label: "Root Filesystem (/)".to_owned(),
        fs_name: None,
        kind: VolumeKind::Fixed,
        total_bytes: None,
        free_bytes: None,
    }];
    for mount_root in ["/Volumes", "/media", "/mnt"] {
        let base = Path::new(mount_root);
        let Ok(rd) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                out.push(VolumeInfo {
                    root: p,
                    label: name,
                    fs_name: None,
                    kind: VolumeKind::Removable,
                    total_bytes: None,
                    free_bytes: None,
                });
            }
        }
    }
    out
}

/// Keeps `AtomicU64` import used cleanly on Windows builds.
#[allow(dead_code)]
fn _touch_unused() {
    let _ = AtomicU64::new(0).load(Ordering::Relaxed);
    let _ = AtomicUsize::new(0).load(Ordering::Relaxed);
    let _ = Mutex::new(());
    let _ = attrs::DIRECTORY;
    let _ = NativeEntryKind::File;
    let _ = system_time_to_unix_ms(std::time::UNIX_EPOCH);
    let _ = BatchCopyReport::default();
    let _ = DeleteReport::default();
}
