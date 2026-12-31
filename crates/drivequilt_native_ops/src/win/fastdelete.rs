//! Thin adapter directly over vendored `rf_win_ops::fastdelete` (`RustyFiles`, MIT).

use std::path::PathBuf;
use std::sync::Arc;

use rf_win_ops::fileops::Tracker;

use crate::types::{DeleteReport, OpControl, OpProgress, ProgressFn};

/// Permanently deletes files and directory trees via vendored `rf_win_ops::fastdelete::delete_without_shell`.
///
/// Links and junctions are removed as links (never traversed). Read-only flags are cleared only
/// when necessary. Returns accurate counts and any items that failed so callers never mistake
/// a partial failure for success.
pub(crate) fn delete_permanent(
    paths: &[PathBuf],
    control: &OpControl,
    threads: usize,
    progress: Option<ProgressFn<'_>>,
) -> DeleteReport {
    if paths.is_empty() {
        return DeleteReport::default();
    }

    let eff_threads = if threads > 0 {
        threads.clamp(1, 16)
    } else {
        rf_win_ops::fastdelete::threads_for(paths)
    };

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(control.is_cancelled()));
    if control.is_cancelled() {
        return DeleteReport {
            cancelled: true,
            ..DeleteReport::default()
        };
    }

    let progress_cb: Box<dyn Fn(u32, u32, Option<String>) + Send + Sync> = Box::new(|_, _, _| {});

    // Count items under target paths before deletion so DeleteReport reflects accurate counts.
    let mut planned_files = 0usize;
    let mut planned_dirs = 0usize;
    for p in paths {
        let (f, d) = count_tree(p);
        planned_files += f;
        planned_dirs += d;
    }

    let tracker = Arc::new(Tracker::new(progress_cb, cancel));
    tracker
        .paused
        .store(control.is_paused(), std::sync::atomic::Ordering::Relaxed);

    let res =
        rf_win_ops::fastdelete::delete_without_shell(paths, Arc::clone(&tracker), eff_threads);

    let mut report = DeleteReport::default();
    if control.is_cancelled() || tracker.cancel.load(std::sync::atomic::Ordering::Acquire) {
        report.cancelled = true;
    }

    if let Ok(failures) = tracker.failures.lock() {
        for (hr, path_opt) in failures.iter() {
            let p = path_opt.clone().unwrap_or_else(|| paths[0].clone());
            report
                .failures
                .push((p, format!("delete failed (HRESULT 0x{:08X})", hr.0)));
        }
    }

    match res {
        Ok(true) => {
            for p in paths {
                if p.exists() && !report.failures.iter().any(|(fp, _)| fp == p) {
                    report
                        .failures
                        .push((p.clone(), "item still exists after delete".to_owned()));
                }
            }
            if report.failures.is_empty() {
                report.files_deleted = planned_files;
                report.dirs_deleted = planned_dirs;
                if let Some(cb) = progress {
                    cb(OpProgress {
                        phase: "deleting",
                        bytes_done: 0,
                        bytes_total: 0,
                        items_done: report.files_deleted + report.dirs_deleted,
                        items_total: planned_files + planned_dirs,
                        current_item: None,
                    });
                }
            } else {
                // Report remaining shortfall conservatively.
                let mut rem_f = 0usize;
                let mut rem_d = 0usize;
                for p in paths {
                    let (f, d) = count_tree(p);
                    rem_f += f;
                    rem_d += d;
                }
                report.files_deleted = planned_files.saturating_sub(rem_f);
                report.dirs_deleted = planned_dirs.saturating_sub(rem_d);
            }
        }
        Ok(false) => {
            report.cancelled = true;
        }
        Err(e) => {
            report.failures.push((paths[0].clone(), format!("{e:#}")));
        }
    }

    report
}

fn count_tree(root: &std::path::Path) -> (usize, usize) {
    use std::os::windows::fs::MetadataExt;
    let mut files = 0usize;
    let mut dirs = 0usize;
    let Ok(meta) = std::fs::symlink_metadata(crate::win::wide::exact(root)) else {
        return (0, 0);
    };
    let attrs = meta.file_attributes();
    let is_reparse = attrs & crate::types::attrs::REPARSE_POINT != 0;
    let is_dir = attrs & crate::types::attrs::DIRECTORY != 0;
    if is_reparse || !is_dir {
        return (1, 0);
    }
    dirs += 1;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let _ = rf_win_ops::listing::list_dir(&dir, 1024, &|| false, &mut |batch| {
            for e in batch {
                let reparse = e.attrs & crate::types::attrs::REPARSE_POINT != 0;
                if matches!(e.kind, rf_core::EntryKind::Dir) && !reparse {
                    dirs += 1;
                    stack.push(dir.join(e.name.as_ref()));
                } else {
                    files += 1;
                }
            }
        });
    }
    (files, dirs)
}
