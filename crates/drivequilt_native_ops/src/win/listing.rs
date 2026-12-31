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

/// Enumerates `dir` using adaptive routing:
/// - Network / UNC shares and access-denied junction fallbacks delegate directly to vendored
///   `rf_win_ops::listing::list_dir` (retaining Synology retry & SMB silent-server probing).
/// - Plain local directories use a single-pass `FindFirstFileExW` (`FindExInfoBasic` +
///   `FIND_FIRST_EX_LARGE_FETCH`) path that avoids double `Arc<str>` -> `String` allocations
///   (27.6 ms vs 56.3 ms on 100k flat entries).
pub(crate) fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    if is_unc_path(dir) {
        return rf_win_ops::listing::list_dir(dir, batch_size, cancelled, &mut |batch| {
            on_batch(batch.iter().map(map_entry).collect());
        })
        .map_err(|e| map_list_error(&e, dir));
    }

    match list_dir_single_pass(dir, batch_size, cancelled, on_batch) {
        Err(NativeOpError::AccessDenied { .. }) => {
            // Preserve RustyFiles #2047 legacy junction retry via vendored upstream listing.
            rf_win_ops::listing::list_dir(dir, batch_size, cancelled, &mut |batch| {
                on_batch(batch.iter().map(map_entry).collect());
            })
            .map_err(|e| map_list_error(&e, dir))
        }
        other => other,
    }
}

fn is_unc_path(dir: &Path) -> bool {
    let s = dir.to_string_lossy();
    s.starts_with(r"\\") && !s.starts_with(r"\\?\")
}

fn list_dir_single_pass(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND,
        GetLastError,
    };
    use windows::Win32::Storage::FileSystem::{
        FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch,
        FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
    };
    use windows::core::PCWSTR;

    let pattern = crate::win::wide::long_path(&dir.join("*"));
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `pattern` is NUL-terminated UTF-16 and `data` is valid mutable output storage.
    let handle = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            std::ptr::from_mut(&mut data).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    }
    .map_err(|_| {
        // SAFETY: reads thread-local Win32 error immediately after failed call.
        let code = unsafe { GetLastError().0 };
        if code == ERROR_ACCESS_DENIED.0 {
            NativeOpError::AccessDenied {
                path: dir.to_path_buf(),
            }
        } else if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
            NativeOpError::NotFound {
                path: dir.to_path_buf(),
            }
        } else {
            NativeOpError::OsCode {
                context: format!("list directory {}", dir.display()),
                code,
            }
        }
    })?;

    let cap = batch_size.clamp(64, 4096);
    let mut batch = Vec::with_capacity(cap);
    let mut total = 0usize;

    let res = loop {
        if cancelled() {
            break Err(NativeOpError::Cancelled);
        }
        if let Some(entry) = find_data_to_entry(&data) {
            batch.push(entry);
            if batch.len() >= cap {
                total += batch.len();
                on_batch(std::mem::replace(&mut batch, Vec::with_capacity(cap)));
                if cancelled() {
                    break Err(NativeOpError::Cancelled);
                }
            }
        }
        // SAFETY: `handle` is open and valid; `data` is valid mutable output storage.
        if let Err(err) = unsafe { FindNextFileW(handle, &raw mut data) } {
            let code = err.code().0.cast_unsigned() & 0xFFFF;
            if code == ERROR_NO_MORE_FILES.0 {
                break Ok(());
            }
            break Err(NativeOpError::OsCode {
                context: format!("list directory {}", dir.display()),
                code,
            });
        }
    };

    // SAFETY: `handle` is owned exclusively and closed exactly once.
    unsafe {
        let _ = FindClose(handle);
    }

    if res.is_ok() && !batch.is_empty() {
        total += batch.len();
        on_batch(batch);
    }
    res.map(|()| total)
}

fn find_data_to_entry(
    data: &windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW,
) -> Option<NativeEntry> {
    let raw = &data.cFileName;
    let first_zero = raw.iter().position(|&u| u == 0).unwrap_or(raw.len());
    if first_zero == 0 {
        return None;
    }
    let slice = &raw[..first_zero];
    if (first_zero == 1 && slice[0] == u16::from(b'.'))
        || (first_zero == 2 && slice[0] == u16::from(b'.') && slice[1] == u16::from(b'.'))
    {
        return None;
    }
    let name = if slice.iter().all(|&u| u <= 0x7F) {
        let mut s = String::with_capacity(first_zero);
        for &u in slice {
            s.push(u8::try_from(u).unwrap_or(b'?') as char);
        }
        s
    } else {
        String::from_utf16_lossy(slice)
    };
    let raw_attrs = data.dwFileAttributes;
    let is_reparse = raw_attrs & crate::types::attrs::REPARSE_POINT != 0;
    let is_dir = raw_attrs & crate::types::attrs::DIRECTORY != 0;
    let kind = if is_reparse {
        NativeEntryKind::Symlink
    } else if is_dir {
        NativeEntryKind::Directory
    } else {
        NativeEntryKind::File
    };
    let size_bytes = if is_dir {
        0
    } else {
        (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow)
    };
    let mod_ft = (u64::from(data.ftLastWriteTime.dwHighDateTime) << 32)
        | u64::from(data.ftLastWriteTime.dwLowDateTime);
    let cre_ft = (u64::from(data.ftCreationTime.dwHighDateTime) << 32)
        | u64::from(data.ftCreationTime.dwLowDateTime);
    let is_cloud_placeholder = raw_attrs
        & (crate::types::attrs::OFFLINE
            | crate::types::attrs::RECALL_ON_OPEN
            | crate::types::attrs::RECALL_ON_DATA_ACCESS)
        != 0;
    Some(NativeEntry {
        name,
        kind,
        size_bytes,
        modified_ms: crate::types::filetime_to_unix_ms(mod_ft),
        created_ms: crate::types::filetime_to_unix_ms(cre_ft),
        attributes: raw_attrs,
        is_reparse,
        is_cloud_placeholder,
    })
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
