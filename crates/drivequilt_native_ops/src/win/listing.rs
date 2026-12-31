//! Thin adapter directly over vendored `rf_win_ops::listing` (`RustyFiles`, MIT).

use std::path::Path;

use rf_win_ops::listing::ListError;

use crate::error::{NativeOpError, NativeOpResult};
use crate::types::{NativeEntry, NativeEntryKind};

fn map_entry(e: &rf_core::Entry) -> NativeEntry {
    let is_reparse = e.attrs & crate::types::attrs::REPARSE_POINT != 0;
    let kind = if is_reparse {
        NativeEntryKind::Symlink
    } else {
        match e.kind {
            rf_core::EntryKind::Dir => NativeEntryKind::Directory,
            rf_core::EntryKind::File => NativeEntryKind::File,
        }
    };
    let is_cloud_placeholder = e.attrs
        & (crate::types::attrs::OFFLINE
            | crate::types::attrs::RECALL_ON_OPEN
            | crate::types::attrs::RECALL_ON_DATA_ACCESS)
        != 0;
    NativeEntry {
        name: e.name.to_string(),
        kind,
        size_bytes: e.size,
        modified_ms: Some(e.modified_ms).filter(|&v| v != 0),
        created_ms: Some(e.created_ms).filter(|&v| v != 0),
        attributes: e.attrs,
        is_reparse,
        is_cloud_placeholder,
    }
}

fn map_list_error(err: &ListError, path: &Path) -> NativeOpError {
    match err {
        ListError::NotFound => NativeOpError::NotFound {
            path: path.to_path_buf(),
        },
        ListError::AccessDenied => NativeOpError::AccessDenied {
            path: path.to_path_buf(),
        },
        ListError::InvalidName => NativeOpError::InvalidName {
            reason: format!("invalid path: {}", path.display()),
        },
        ListError::Cancelled => NativeOpError::Cancelled,
        ListError::NotReady => NativeOpError::OsCode {
            context: format!("drive not ready: {}", path.display()),
            code: 21,
        },
        ListError::NoMedia => NativeOpError::OsCode {
            context: format!("no media in drive: {}", path.display()),
            code: 1112,
        },
        ListError::NetworkPath | ListError::ServerSilent => NativeOpError::OsCode {
            context: format!("network path unreachable: {}", path.display()),
            code: 53,
        },
        ListError::Os(code) => NativeOpError::OsCode {
            context: format!("list directory {}", path.display()),
            code: *code,
        },
    }
}

/// Enumerates `dir` directly through vendored `rf_win_ops::listing::list_dir`.
pub(crate) fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    rf_win_ops::listing::list_dir(dir, batch_size, cancelled, &mut |batch| {
        on_batch(batch.iter().map(map_entry).collect());
    })
    .map_err(|e| map_list_error(&e, dir))
}

/// Retrieves metadata for `path` directly through vendored `rf_win_ops::listing::stat_entry`.
pub(crate) fn stat_entry(path: &Path) -> NativeOpResult<Option<NativeEntry>> {
    let parent = path.parent().ok_or_else(|| NativeOpError::InvalidName {
        reason: format!("cannot stat path without parent: {}", path.display()),
    })?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| NativeOpError::InvalidName {
            reason: format!("cannot stat path without leaf name: {}", path.display()),
        })?;
    rf_win_ops::listing::stat_entry(parent, &name)
        .map(|opt| opt.as_ref().map(map_entry))
        .map_err(|e| map_list_error(&e, path))
}

/// Checks if `dir` has a subdirectory directly through vendored `rf_win_ops::listing::has_subfolder`.
pub(crate) fn has_subfolder(dir: &Path) -> Option<bool> {
    rf_win_ops::listing::has_subfolder(dir)
}
