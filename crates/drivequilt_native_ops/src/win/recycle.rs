//! Thin adapter directly over vendored `rf_win_ops::{fastrecycle, recycle}` (`RustyFiles`, MIT).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rf_win_ops::fileops::Tracker;

use crate::error::{NativeOpError, NativeOpResult};
use crate::types::{RecycleItem, RecycleReport, filetime_to_unix_ms};
use crate::win::wide::exact;

/// Moves `paths` into the Windows Recycle Bin via vendored `rf_win_ops::fastrecycle::recycle`
/// (fast direct `$I`/`$R` NTFS writes with automatic Shell fallback when required).
pub(crate) fn move_to_recycle_bin(paths: &[PathBuf]) -> RecycleReport {
    if paths.is_empty() {
        return RecycleReport::default();
    }
    let tracker = Arc::new(Tracker::new(
        Box::new(|_, _, _| {}),
        Arc::new(AtomicBool::new(false)),
    ));
    let remaining = rf_win_ops::fastrecycle::recycle(paths, &tracker);
    let mut report = RecycleReport::default();

    // Any items `fastrecycle` chose not to handle directly go through safe Recycle Bin shell fallback
    // (`permanent = false` strictly preserves recoverability).
    if !remaining.is_empty() {
        let mut fallback_ok = Vec::new();
        for p in &remaining {
            if let Ok(true) = rf_win_ops::fileops::delete(p_slice(p), false) {
                fallback_ok.push(p.clone());
            } else {
                report
                    .failures
                    .push((p.clone(), "could not move item to Recycle Bin".to_owned()));
            }
        }
        report.recycled.extend(fallback_ok);
    }

    let failed_set: std::collections::HashSet<&PathBuf> =
        report.failures.iter().map(|(p, _)| p).collect();
    for p in paths {
        if !failed_set.contains(p) && !report.recycled.contains(p) {
            report.recycled.push(p.clone());
        }
    }
    report
}

fn p_slice(p: &PathBuf) -> &[PathBuf] {
    std::slice::from_ref(p)
}

/// Lists recoverable items in `<drive>\$Recycle.Bin` using vendored `rf_win_ops::recycle::parse_info_record`.
pub(crate) fn list_recycle_bin(drive_root: &Path) -> NativeOpResult<Vec<RecycleItem>> {
    let bin_root = drive_root.join("$Recycle.Bin");
    if !bin_root.exists() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let rd = std::fs::read_dir(&bin_root).map_err(|e| {
        NativeOpError::from_io(format!("read {}", bin_root.display()), &bin_root, e)
    })?;
    for sid_entry in rd.flatten() {
        let sid_dir = sid_entry.path();
        let Ok(inner) = std::fs::read_dir(&sid_dir) else {
            continue;
        };
        for e in inner.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(key) = name.strip_prefix("$I") else {
                continue;
            };
            let info_path = e.path();
            let data_path = sid_dir.join(format!("$R{key}"));
            if !data_path.exists() {
                continue;
            }
            let mut bytes = Vec::new();
            if std::fs::File::open(&info_path)
                .and_then(|mut f| f.read_to_end(&mut bytes))
                .is_err()
            {
                continue;
            }
            if let Some(rec) = rf_win_ops::recycle::parse_info_record(&bytes) {
                items.push(RecycleItem {
                    info_path,
                    data_path,
                    original_path: PathBuf::from(rec.original),
                    size_bytes: rec.size,
                    deleted_at_ms: filetime_to_unix_ms(rec.deleted),
                });
            }
        }
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.deleted_at_ms));
    Ok(items)
}

/// Restores a recycled item back to its original path (never silently overwrites).
pub(crate) fn restore_item(item: &RecycleItem) -> NativeOpResult<PathBuf> {
    if !item.data_path.exists() {
        return Err(NativeOpError::NotFound {
            path: item.data_path.clone(),
        });
    }
    if std::fs::symlink_metadata(exact(&item.original_path)).is_ok() {
        return Err(NativeOpError::AlreadyExists {
            path: item.original_path.clone(),
        });
    }
    if let Some(parent) = item.original_path.parent() {
        std::fs::create_dir_all(exact(parent)).map_err(|e| {
            NativeOpError::from_io(format!("create parent {}", parent.display()), parent, e)
        })?;
    }
    std::fs::rename(exact(&item.data_path), exact(&item.original_path)).map_err(|e| {
        NativeOpError::from_io(
            format!("restore {}", item.original_path.display()),
            &item.original_path,
            e,
        )
    })?;
    let _ = std::fs::remove_file(&item.info_path);
    Ok(item.original_path.clone())
}

/// Permanently deletes a single recycled item (`$R` payload and `$I` metadata record).
pub(crate) fn delete_item_permanent(item: &RecycleItem) -> NativeOpResult<()> {
    let mut targets = Vec::new();
    if item.data_path.exists() {
        targets.push(item.data_path.clone());
    }
    if item.info_path.exists() {
        targets.push(item.info_path.clone());
    }
    if targets.is_empty() {
        return Ok(());
    }
    let report = crate::win::fastdelete::delete_permanent(
        &targets,
        &crate::types::OpControl::default(),
        0,
        None,
    );
    if let Some((p, msg)) = report.failures.into_iter().next() {
        return Err(NativeOpError::from_io(
            format!("permanently delete recycled item: {msg}"),
            &p,
            std::io::Error::other(msg),
        ));
    }
    Ok(())
}

/// Empties all recoverable items from the Windows Recycle Bin on `drive_root` using fast parallel deletion.
pub(crate) fn empty_recycle_bin(drive_root: &Path) -> NativeOpResult<usize> {
    let items = list_recycle_bin(drive_root)?;
    let count = items.len();
    if items.is_empty() {
        return Ok(0);
    }
    let mut targets = Vec::with_capacity(items.len() * 2);
    for item in items {
        if item.data_path.exists() {
            targets.push(item.data_path);
        }
        if item.info_path.exists() {
            targets.push(item.info_path);
        }
    }
    let report = crate::win::fastdelete::delete_permanent(
        &targets,
        &crate::types::OpControl::default(),
        0,
        None,
    );
    if let Some((p, msg)) = report.failures.into_iter().next() {
        return Err(NativeOpError::from_io(
            format!("empty Recycle Bin: {msg}"),
            &p,
            std::io::Error::other(msg),
        ));
    }
    Ok(count)
}
