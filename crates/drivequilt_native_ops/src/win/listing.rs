//! Fast Win32 directory enumeration via `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`).
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-win/src/listing.rs`).
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

use std::ffi::c_void;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BAD_NETPATH, ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME,
    ERROR_NO_MORE_FILES, ERROR_NOT_READY, ERROR_PATH_NOT_FOUND, FILETIME, GetLastError,
};
use windows::Win32::Storage::FileSystem::{
    FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchLimitToDirectories,
    FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

use crate::error::{NativeOpError, NativeOpResult};
use crate::types::{NativeEntry, NativeEntryKind, attrs, filetime_to_unix_ms};
use crate::win::wide::{from_wide, long_path, wide};

type SetPlaceholderMode = unsafe extern "system" fn(i8) -> i8;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> Option<SetPlaceholderMode>;
}

/// RAII guard exposing Cloud Files placeholders (e.g., `OneDrive` Files On-Demand) on this thread.
struct SeePlaceholders(i8);

fn placeholder_fn() -> Option<SetPlaceholderMode> {
    static FN: OnceLock<Option<SetPlaceholderMode>> = OnceLock::new();
    *FN.get_or_init(|| {
        let ntdll = wide("ntdll.dll");
        // SAFETY: `ntdll.dll` is always mapped in Windows processes, both names are NUL-terminated,
        // and `RtlSetThreadPlaceholderCompatibilityMode` takes and returns an `i8` by value.
        unsafe {
            let module = GetModuleHandleW(ntdll.as_ptr());
            if module.is_null() {
                None
            } else {
                GetProcAddress(
                    module,
                    c"RtlSetThreadPlaceholderCompatibilityMode".as_ptr().cast(),
                )
            }
        }
    })
}

impl SeePlaceholders {
    fn new() -> Self {
        const PHCM_EXPOSE_PLACEHOLDERS: i8 = 2;
        // SAFETY: function pointer is resolved from ntdll.dll and mutates only calling thread state.
        let prev = placeholder_fn().map_or(-1, |f| unsafe { f(PHCM_EXPOSE_PLACEHOLDERS) });
        Self(prev)
    }
}

impl Drop for SeePlaceholders {
    fn drop(&mut self) {
        if self.0 >= 0
            && let Some(f) = placeholder_fn()
        {
            // SAFETY: restores the exact previous mode returned by `RtlSetThreadPlaceholderCompatibilityMode`.
            unsafe {
                let _ = f(self.0);
            }
        }
    }
}

fn map_win32_error(code: u32, path: &Path) -> NativeOpError {
    if code == ERROR_ACCESS_DENIED.0 {
        NativeOpError::AccessDenied {
            path: path.to_path_buf(),
        }
    } else if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
        NativeOpError::NotFound {
            path: path.to_path_buf(),
        }
    } else if code == ERROR_INVALID_NAME.0 {
        NativeOpError::InvalidName {
            reason: format!("invalid path: {}", path.display()),
        }
    } else if code == ERROR_NOT_READY.0 {
        NativeOpError::OsCode {
            context: format!("drive not ready: {}", path.display()),
            code,
        }
    } else if code == ERROR_BAD_NETPATH.0 {
        NativeOpError::OsCode {
            context: format!("network path not found: {}", path.display()),
            code,
        }
    } else {
        NativeOpError::OsCode {
            context: format!("list directory {}", path.display()),
            code,
        }
    }
}

fn filetime_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn to_entry(data: &WIN32_FIND_DATAW) -> Option<NativeEntry> {
    // ASCII fast-path avoids temporary UTF-16 String allocation for the common case.
    let len = data
        .cFileName
        .iter()
        .position(|&u| u == 0 || u > 0x7F)
        .unwrap_or(data.cFileName.len());
    let name = if data.cFileName.get(len).is_none_or(|&u| u == 0) {
        if len == 0 {
            return None;
        }
        let mut s = String::with_capacity(len);
        for &u in &data.cFileName[..len] {
            if let Ok(b) = u8::try_from(u) {
                s.push(b as char);
            }
        }
        s
    } else {
        from_wide(&data.cFileName)
    };
    if name == "." || name == ".." || name.is_empty() {
        return None;
    }

    let raw_attrs = data.dwFileAttributes;
    let is_reparse = raw_attrs & attrs::REPARSE_POINT != 0;
    let is_dir = raw_attrs & attrs::DIRECTORY != 0;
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
    let is_cloud_placeholder =
        raw_attrs & (attrs::OFFLINE | attrs::RECALL_ON_OPEN | attrs::RECALL_ON_DATA_ACCESS) != 0;

    Some(NativeEntry {
        name,
        kind,
        size_bytes,
        modified_ms: filetime_to_unix_ms(filetime_u64(data.ftLastWriteTime)),
        created_ms: filetime_to_unix_ms(filetime_u64(data.ftCreationTime)),
        attributes: raw_attrs,
        is_reparse,
        is_cloud_placeholder,
    })
}

/// Enumerates `dir` via `FindFirstFileExW` with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH`.
pub(crate) fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    match list_dir_inner(dir, batch_size, cancelled, on_batch) {
        Err(NativeOpError::AccessDenied { .. }) => {
            // Mirror RustyFiles #2047: legacy junctions (e.g., Application Data) may deny listing
            // through the junction while allowing listing of the target.
            if let Ok(target) = std::fs::read_link(dir) {
                let resolved = if target.is_absolute() {
                    target
                } else {
                    dir.parent()
                        .map_or_else(|| target.clone(), |p| p.join(&target))
                };
                if resolved != dir && resolved.is_dir() {
                    return list_dir_inner(&resolved, batch_size, cancelled, on_batch);
                }
            }
            Err(NativeOpError::AccessDenied {
                path: dir.to_path_buf(),
            })
        }
        other => other,
    }
}

fn list_dir_inner(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<NativeEntry>),
) -> NativeOpResult<usize> {
    let _see = SeePlaceholders::new();
    let pattern = long_path(&dir.join("*"));
    let mut data = WIN32_FIND_DATAW::default();

    // SAFETY: `pattern` is NUL-terminated UTF-16 and `data` is a valid mutable `WIN32_FIND_DATAW`.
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
        // SAFETY: retrieves thread-local Win32 error code immediately after failed call.
        let code = unsafe { GetLastError().0 };
        map_win32_error(code, dir)
    })?;

    let cap = batch_size.clamp(64, 4096);
    let mut batch = Vec::with_capacity(cap);
    let mut total = 0usize;

    let result = loop {
        if cancelled() {
            break Err(NativeOpError::Cancelled);
        }
        if let Some(entry) = to_entry(&data) {
            batch.push(entry);
            if batch.len() >= cap {
                total += batch.len();
                on_batch(std::mem::replace(&mut batch, Vec::with_capacity(cap)));
                if cancelled() {
                    break Err(NativeOpError::Cancelled);
                }
            }
        }
        // SAFETY: `handle` is a valid search handle from `FindFirstFileExW`; `data` is valid.
        if let Err(err) = unsafe { FindNextFileW(handle, &raw mut data) } {
            let code = err.code().0.cast_unsigned() & 0xFFFF;
            if code == ERROR_NO_MORE_FILES.0 {
                break Ok(());
            }
            break Err(map_win32_error(code, dir));
        }
    };

    // SAFETY: `handle` is owned exclusively by this function and closed exactly once.
    unsafe {
        let _ = FindClose(handle);
    }

    if !batch.is_empty() && result.is_ok() {
        total += batch.len();
        on_batch(batch);
    }
    result.map(|()| total)
}

/// Fast metadata lookup via `FindFirstFileExW` (does not follow symlinks).
pub(crate) fn stat_entry(path: &Path) -> NativeOpResult<Option<NativeEntry>> {
    let _see = SeePlaceholders::new();
    let name_os = path.file_name().ok_or_else(|| NativeOpError::InvalidName {
        reason: format!("cannot stat path without leaf name: {}", path.display()),
    })?;
    let name = name_os.to_string_lossy();
    if name.contains(['*', '?']) {
        return Err(NativeOpError::InvalidName {
            reason: format!("wildcard in path: {}", path.display()),
        });
    }
    let pattern = long_path(path);
    let mut data = WIN32_FIND_DATAW::default();

    // SAFETY: `pattern` is NUL-terminated UTF-16 and `data` is valid mutable output storage.
    let Ok(handle) = (unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            std::ptr::from_mut(&mut data).cast(),
            FindExSearchNameMatch,
            None,
            windows::Win32::Storage::FileSystem::FIND_FIRST_EX_FLAGS::default(),
        )
    }) else {
        // SAFETY: thread-local error immediately follows failed Win32 call.
        let code = unsafe { GetLastError().0 };
        if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
            return Ok(None);
        }
        return Err(map_win32_error(code, path));
    };

    // SAFETY: `handle` is closed exactly once after reading `data`.
    unsafe {
        let _ = FindClose(handle);
    }
    Ok(to_entry(&data))
}

/// Checks if `dir` contains at least one subdirectory (stops at the first match).
pub(crate) fn has_subfolder(dir: &Path) -> Option<bool> {
    let pattern = long_path(&dir.join("*"));
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `pattern` is NUL-terminated UTF-16 and `data` is valid mutable storage.
    let handle = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            std::ptr::from_mut(&mut data).cast(),
            FindExSearchLimitToDirectories,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    }
    .ok()?;

    let mut found = false;
    loop {
        if data.dwFileAttributes & attrs::DIRECTORY != 0 {
            let name = from_wide(&data.cFileName);
            if name != "." && name != ".." {
                found = true;
                break;
            }
        }
        // SAFETY: `handle` is valid and `data` is valid mutable storage.
        if unsafe { FindNextFileW(handle, &raw mut data) }.is_err() {
            break;
        }
    }

    // SAFETY: `handle` is closed once before returning.
    unsafe {
        let _ = FindClose(handle);
    }
    Some(found)
}
