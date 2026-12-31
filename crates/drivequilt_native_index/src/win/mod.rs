//! Isolated Windows NTFS volume handle, `FSCTL_ENUM_USN_DATA`, and `FSCTL_READ_USN_JOURNAL`.
//!
//! All `unsafe` Win32 calls in `drivequilt_native_index` live strictly inside this module.
//! Failures such as `ERROR_ACCESS_DENIED` return clean descriptive `Err(String)` messages
//! so callers seamlessly fall back to parallel native directory walking without elevation.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_HANDLE_EOF, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0,
    READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows::core::PCWSTR;

use crate::index::{IndexedEntry, UsnCursor};
use crate::usn::{UsnRecord, parse_page_counted};

const GENERIC_READ: u32 = 0x8000_0000;
const USN_PAGE_BYTES: usize = 64 * 1024;
const MAX_NTFS_RECORDS_PER_CALL: usize = 2_000_000;

/// RAII wrapper ensuring Win32 volume handles are closed exactly once.
struct OwnedVolumeHandle(HANDLE);

impl Drop for OwnedVolumeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: handle is owned exclusively by this guard and closed exactly once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn volume_device_path(root: &Path) -> Option<String> {
    let s = root.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(format!(r"\\.\{}:", (b[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

fn open_volume(root: &Path) -> Result<OwnedVolumeHandle, String> {
    let dev = volume_device_path(root)
        .ok_or_else(|| format!("not a local drive root: {}", root.display()))?;
    let wide: Vec<u16> = dev.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is NUL-terminated UTF-16 and lives across the synchronous `CreateFileW` call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map_err(|e| {
        let code = e.code().0.cast_unsigned() & 0xFFFF;
        if code == ERROR_ACCESS_DENIED.0 {
            "Administrator permission required for direct NTFS USN/MFT access; using fast native walk instead".to_owned()
        } else {
            format!("Cannot open NTFS volume {dev}: {}", e.message())
        }
    })?;
    Ok(OwnedVolumeHandle(handle))
}

fn query_journal(handle: HANDLE) -> Result<USN_JOURNAL_DATA_V0, String> {
    let mut data = USN_JOURNAL_DATA_V0::default();
    let mut returned = 0u32;
    // SAFETY: `data` is valid mutable output storage and `handle` is synchronous and open.
    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            None,
            0,
            Some(std::ptr::from_mut(&mut data).cast::<c_void>()),
            u32::try_from(std::mem::size_of::<USN_JOURNAL_DATA_V0>()).unwrap_or(0),
            Some(&raw mut returned),
            None,
        )
    }
    .map_err(|e| format!("FSCTL_QUERY_USN_JOURNAL failed: {}", e.message()))?;
    Ok(data)
}

/// Enumerates all entries on an NTFS volume via `FSCTL_ENUM_USN_DATA` (instant MFT/USN scan).
pub(crate) fn build_ntfs_index(
    root: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<IndexedEntry>, Option<UsnCursor>, u64), String> {
    let vol = open_volume(root)?;
    let journal = query_journal(vol.0)?;
    let cursor = Some(UsnCursor {
        journal_id: journal.UsnJournalID,
        next_usn: journal.NextUsn,
    });

    let mut med = MFT_ENUM_DATA_V0 {
        StartFileReferenceNumber: 0,
        LowUsn: 0,
        HighUsn: journal.NextUsn,
    };
    let mut buf = vec![0u8; USN_PAGE_BYTES];
    let mut entries = Vec::with_capacity(65_536);

    loop {
        if cancelled() {
            return Err("NTFS indexing cancelled".to_owned());
        }
        let mut returned = 0u32;
        // SAFETY: `med` and `buf` are valid buffers for synchronous `FSCTL_ENUM_USN_DATA`.
        let res = unsafe {
            DeviceIoControl(
                vol.0,
                FSCTL_ENUM_USN_DATA,
                Some(std::ptr::from_ref(&med).cast::<c_void>()),
                u32::try_from(std::mem::size_of::<MFT_ENUM_DATA_V0>()).unwrap_or(0),
                Some(buf.as_mut_ptr().cast::<c_void>()),
                u32::try_from(buf.len()).unwrap_or(0),
                Some(&raw mut returned),
                None,
            )
        };
        if let Err(err) = res {
            let code = err.code().0.cast_unsigned() & 0xFFFF;
            if code == ERROR_HANDLE_EOF.0 {
                break;
            }
            return Err(format!("FSCTL_ENUM_USN_DATA failed: {}", err.message()));
        }
        let n = returned as usize;
        if n < 8 {
            break;
        }
        let Some((next_ref, records, _lost)) = parse_page_counted(&buf[..n]) else {
            break;
        };
        med.StartFileReferenceNumber = next_ref.cast_unsigned();
        for rec in records {
            if entries.len() >= MAX_NTFS_RECORDS_PER_CALL {
                break;
            }
            let ext = if rec.is_dir() {
                String::new()
            } else {
                match rec.name.rfind('.') {
                    Some(i) if i > 0 && i + 1 < rec.name.len() => rec.name[i + 1..].to_lowercase(),
                    _ => String::new(),
                }
            };
            let is_dir = rec.is_dir();
            let id = rec.file_id();
            let parent_id = rec.parent_id();
            let parent_norm = if parent_id == 5 { 0 } else { parent_id };
            entries.push(IndexedEntry {
                id,
                parent_id: parent_norm,
                name_lower: rec.name.to_lowercase(),
                name: rec.name,
                is_dir,
                size_bytes: 0,
                modified_ms: None,
                extension: ext,
            });
        }
        if entries.len() >= MAX_NTFS_RECORDS_PER_CALL {
            break;
        }
    }

    Ok((entries, cursor, 0))
}

/// Reads incremental USN records since `cursor`.
pub(crate) fn read_usn_since(
    root: &Path,
    cursor: UsnCursor,
) -> Result<(UsnCursor, Vec<UsnRecord>), String> {
    let vol = open_volume(root)?;
    let journal = query_journal(vol.0)?;
    if journal.UsnJournalID != cursor.journal_id {
        return Err("USN journal ID changed; full re-index required".to_owned());
    }

    let mut req = READ_USN_JOURNAL_DATA_V0 {
        StartUsn: cursor.next_usn,
        ReasonMask: crate::usn::REASON_FILE_CREATE
            | crate::usn::REASON_FILE_DELETE
            | crate::usn::REASON_RENAME_NEW_NAME
            | crate::usn::REASON_CLOSE,
        ReturnOnlyOnClose: 0,
        Timeout: 0,
        BytesToWaitFor: 0,
        UsnJournalID: cursor.journal_id,
    };
    let mut buf = vec![0u8; USN_PAGE_BYTES];
    let mut out = Vec::new();
    let mut next_usn = cursor.next_usn;

    loop {
        let mut returned = 0u32;
        // SAFETY: `req` and `buf` are valid buffers for synchronous `FSCTL_READ_USN_JOURNAL`.
        let res = unsafe {
            DeviceIoControl(
                vol.0,
                FSCTL_READ_USN_JOURNAL,
                Some(std::ptr::from_ref(&req).cast::<c_void>()),
                u32::try_from(std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>()).unwrap_or(0),
                Some(buf.as_mut_ptr().cast::<c_void>()),
                u32::try_from(buf.len()).unwrap_or(0),
                Some(&raw mut returned),
                None,
            )
        };
        if let Err(err) = res {
            let code = err.code().0.cast_unsigned() & 0xFFFF;
            if code == ERROR_HANDLE_EOF.0 {
                break;
            }
            return Err(format!("FSCTL_READ_USN_JOURNAL failed: {}", err.message()));
        }
        let n = returned as usize;
        if n <= 8 {
            break;
        }
        let Some((page_next, records, _)) = parse_page_counted(&buf[..n]) else {
            break;
        };
        let empty = records.is_empty();
        out.extend(records);
        if page_next <= next_usn || empty {
            next_usn = page_next;
            break;
        }
        next_usn = page_next;
        req.StartUsn = page_next;
    }

    Ok((
        UsnCursor {
            journal_id: cursor.journal_id,
            next_usn,
        },
        out,
    ))
}
