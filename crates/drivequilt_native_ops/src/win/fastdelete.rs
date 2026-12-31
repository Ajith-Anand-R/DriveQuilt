//! Parallel permanent delete (Shift+Delete) for Windows.
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-win/src/fastdelete.rs`).
//!
//! - Deletes files in parallel across worker threads.
//! - Removes reparse points (symlinks and junctions) as links without entering their targets.
//! - Clears read-only attributes when needed.
//! - Removes emptied directories deepest-first.
//! - Supports cooperative pause, cancel, and progress reporting.
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::types::{DeleteReport, OpControl, OpProgress, ProgressFn, attrs};
use crate::win::wide::exact;

fn is_reparse(m: &std::fs::Metadata) -> bool {
    m.file_attributes() & attrs::REPARSE_POINT != 0
}

fn dir_attr(m: &std::fs::Metadata) -> bool {
    m.file_attributes() & attrs::DIRECTORY != 0
}

fn remove_file_clearing_readonly(p: &Path) -> std::io::Result<()> {
    let ep = exact(p);
    match std::fs::remove_file(&ep) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut perm = std::fs::symlink_metadata(&ep)?.permissions();
            if !perm.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            std::fs::set_permissions(&ep, perm)?;
            std::fs::remove_file(&ep)
        }
        other => other,
    }
}

fn remove_link_or_dir(p: &Path) -> std::io::Result<()> {
    let ep = exact(p);
    std::fs::remove_dir(&ep).or_else(|e| {
        let mut perm = std::fs::symlink_metadata(&ep)?.permissions();
        if !perm.readonly() {
            return Err(e);
        }
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&ep, perm)?;
        std::fs::remove_dir(&ep)
    })
}

fn walk_no_follow(
    root: &Path,
    files: &mut Vec<PathBuf>,
    links: &mut Vec<PathBuf>,
    dirs: &mut Vec<PathBuf>,
    control: &OpControl,
) -> std::io::Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if !control.wait_if_paused() {
            return Ok(());
        }
        for e in std::fs::read_dir(exact(&d))? {
            if !control.wait_if_paused() {
                return Ok(());
            }
            let e = e?;
            let m = e.metadata()?;
            let p = d.join(e.file_name());
            if is_reparse(&m) {
                if dir_attr(&m) {
                    links.push(p);
                } else {
                    files.push(p);
                }
            } else if m.is_dir() {
                stack.push(p);
            } else {
                files.push(p);
            }
        }
        dirs.push(d);
    }
    Ok(())
}

/// Permanently deletes `paths` in parallel using exact long paths without following links.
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

    for p in paths {
        if !control.wait_if_paused() {
            report.cancelled = true;
            return report;
        }
        let m = match std::fs::symlink_metadata(exact(p)) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                report.failures.push((p.clone(), e.to_string()));
                continue;
            }
        };
        if is_reparse(&m) {
            if dir_attr(&m) {
                links.push(p.clone());
            } else {
                files.push(p.clone());
            }
        } else if m.is_dir() {
            let (mut f, mut l, mut d) = (Vec::new(), Vec::new(), Vec::new());
            if let Err(e) = walk_no_follow(p, &mut f, &mut l, &mut d, control) {
                report.failures.push((p.clone(), e.to_string()));
                continue;
            }
            if control.is_cancelled() {
                report.cancelled = true;
                return report;
            }
            files.extend(f);
            links.extend(l);
            dirs.extend(d);
        } else {
            files.push(p.clone());
        }
    }

    let total_items = files.len() + links.len() + dirs.len();
    let next = AtomicUsize::new(0);
    let deleted_files = AtomicUsize::new(0);
    let failures: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
    let workers = if threads > 0 {
        threads
    } else {
        std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8))
    }
    .min(files.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    if !control.wait_if_paused() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(f) = files.get(i) else { break };
                    match remove_file_clearing_readonly(f) {
                        Ok(()) => {
                            let d = deleted_files.fetch_add(1, Ordering::Relaxed) + 1;
                            if let Some(cb) = progress
                                && (d.is_multiple_of(128) || d == files.len())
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

    // Remove folder links/junctions first (as links only).
    for l in links {
        if !control.wait_if_paused() {
            report.cancelled = true;
            return report;
        }
        match remove_link_or_dir(&l) {
            Ok(()) => report.dirs_deleted += 1,
            Err(e) => report.failures.push((l, e.to_string())),
        }
    }

    // Remove emptied directories deepest-first.
    for d in dirs.into_iter().rev() {
        if !control.wait_if_paused() {
            report.cancelled = true;
            return report;
        }
        match remove_link_or_dir(&d) {
            Ok(()) => report.dirs_deleted += 1,
            Err(e) => report.failures.push((d, e.to_string())),
        }
    }

    if let Ok(mut guard) = failures.lock() {
        report.failures.append(&mut *guard);
    }
    report
}
