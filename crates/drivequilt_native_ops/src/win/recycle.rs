//! Windows native Recycle Bin integration (move to bin, list `$I`/`$R` entries, restore).
//!
//! Uses `SHFileOperationW` with `FO_DELETE | FOF_ALLOWUNDO` for safe recoverable deletes,
//! and reads Windows Vista+ `$I` version 2 metadata records for listing and restoration.

use std::io::Read;
use std::path::{Path, PathBuf};

use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
    SHFileOperationW,
};
use windows::core::PCWSTR;

use crate::error::{NativeOpError, NativeOpResult};
use crate::types::{RecycleItem, RecycleReport, filetime_to_unix_ms};
use crate::win::wide::{double_nul_list, exact};

/// Moves `paths` into the Windows Recycle Bin.
pub(crate) fn move_to_recycle_bin(paths: &[PathBuf]) -> RecycleReport {
    if paths.is_empty() {
        return RecycleReport::default();
    }
    let mut report = RecycleReport::default();

    // Send items one by one only if a batch call fails, so partial failures are accurately reported.
    let from_buf = double_nul_list(paths);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from_buf.as_ptr()),
        fFlags: u16::try_from(
            FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0,
        )
        .unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `from_buf` is double-NUL-terminated UTF-16 and lives for the entire synchronous call.
    let rc = unsafe { SHFileOperationW(&raw mut op) };
    if rc == 0 && !op.fAnyOperationsAborted.as_bool() {
        report.recycled.extend_from_slice(paths);
        return report;
    }

    // Retry individually to isolate which items succeeded vs failed.
    for path in paths {
        let single_buf = double_nul_list(std::slice::from_ref(path));
        let mut single_op = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: PCWSTR(single_buf.as_ptr()),
            fFlags: u16::try_from(
                FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0,
            )
            .unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: `single_buf` is double-NUL-terminated UTF-16 and lives for the entire call.
        let single_rc = unsafe { SHFileOperationW(&raw mut single_op) };
        if single_rc == 0 && !single_op.fAnyOperationsAborted.as_bool() {
            report.recycled.push(path.clone());
        } else {
            report.failures.push((
                path.clone(),
                format!("Recycle Bin operation failed (code {single_rc})"),
            ));
        }
    }
    report
}

/// Parses a Windows `$I` metadata record (version 1 or version 2).
fn parse_i_record(path: &Path) -> Option<(u64, Option<i64>, PathBuf)> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let size = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let deleted_ft = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let raw_name = match version {
        2 => {
            let char_len =
                usize::try_from(u32::from_le_bytes(bytes[24..28].try_into().ok()?)).ok()?;
            let byte_len = char_len.checked_mul(2)?;
            let slice = bytes.get(28..28 + byte_len)?;
            decode_utf16_le(slice)
        }
        1 => {
            let slice = bytes.get(24..bytes.len())?;
            decode_utf16_le(slice)
        }
        _ => return None,
    };
    let trimmed = raw_name.trim_end_matches('\0');
    if trimmed.is_empty() {
        return None;
    }
    Some((
        size,
        filetime_to_unix_ms(deleted_ft),
        PathBuf::from(trimmed),
    ))
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

/// Lists recoverable items inside `<drive>\$Recycle.Bin\<SID>` for accessible SIDs.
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
        // Other users' SID folders return AccessDenied — skip gracefully.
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
            if let Some((size_bytes, deleted_at_ms, original_path)) = parse_i_record(&info_path) {
                items.push(RecycleItem {
                    info_path,
                    data_path,
                    original_path,
                    size_bytes,
                    deleted_at_ms,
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
    if item.original_path.exists() {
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
