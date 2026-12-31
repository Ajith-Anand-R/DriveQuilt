//! Audited Win32 logical volume discovery (`GetLogicalDrives`, `GetDriveTypeW`,
//! `GetVolumeInformationW`, `GetDiskFreeSpaceExW`).

use std::path::PathBuf;

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_core::PCWSTR;

use crate::types::{VolumeInfo, VolumeKind};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

/// Enumerates mounted Windows logical drives with type, label, filesystem, and space stats.
///
/// Executes in < 1 ms without spawning subprocesses. Skips empty optical/floppy slots whose
/// capacity cannot be queried unless they are fixed or remote drives.
pub(crate) fn list_volumes() -> Vec<VolumeInfo> {
    // SAFETY: `GetLogicalDrives` takes no arguments and returns a bitmask of valid drive letters.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1u32 << i)) == 0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation)]
        let letter = (b'A' + (i as u8)) as char;
        let root_str = format!("{letter}:\\");
        let wide: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();

        // SAFETY: `wide` is a valid NUL-terminated UTF-16 drive root string (e.g. `"C:\\"`).
        let drive_type = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        let kind = match drive_type {
            DRIVE_FIXED => VolumeKind::Fixed,
            DRIVE_REMOVABLE => VolumeKind::Removable,
            DRIVE_REMOTE => VolumeKind::Remote,
            DRIVE_CDROM => VolumeKind::Optical,
            DRIVE_RAMDISK => VolumeKind::RamDisk,
            _ => VolumeKind::Unknown,
        };

        let mut vol_name_buf = [0u16; 261];
        let mut fs_name_buf = [0u16; 261];
        // SAFETY: Both output buffers are stack-allocated with exact lengths passed alongside
        // their mutable pointers; `wide` is a valid NUL-terminated UTF-16 path.
        let vol_ok = unsafe {
            GetVolumeInformationW(
                PCWSTR(wide.as_ptr()),
                Some(&mut vol_name_buf),
                None,
                None,
                None,
                Some(&mut fs_name_buf),
            )
            .is_ok()
        };

        let raw_label = if vol_ok {
            utf16_z_to_string(&vol_name_buf)
        } else {
            String::new()
        };
        let fs_name = if vol_ok {
            let s = utf16_z_to_string(&fs_name_buf);
            (!s.is_empty()).then_some(s)
        } else {
            None
        };

        let mut free_caller = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        // SAFETY: `wide` is NUL-terminated UTF-16 and all three output pointers reference valid
        // stack-allocated `u64` locals.
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&raw mut free_caller),
                Some(&raw mut total),
                Some(&raw mut total_free),
            )
            .is_ok()
        };

        // Skip unready removable/optical drives with no media inserted.
        if !space_ok && matches!(kind, VolumeKind::Optical) {
            continue;
        }
        if !vol_ok && !space_ok && matches!(kind, VolumeKind::Removable) {
            continue;
        }

        let display_label = if raw_label.is_empty() {
            match kind {
                VolumeKind::Fixed => format!("Local Disk ({letter}:)"),
                VolumeKind::Removable => format!("Removable Disk ({letter}:)"),
                VolumeKind::Remote => format!("Network Drive ({letter}:)"),
                VolumeKind::Optical => format!("Optical Drive ({letter}:)"),
                VolumeKind::RamDisk => format!("RAM Disk ({letter}:)"),
                VolumeKind::Unknown => format!("Drive ({letter}:)"),
            }
        } else {
            format!("{raw_label} ({letter}:)")
        };

        out.push(VolumeInfo {
            root: PathBuf::from(root_str),
            label: display_label,
            fs_name,
            kind,
            total_bytes: space_ok.then_some(total),
            free_bytes: space_ok.then_some(free_caller),
        });
    }
    out
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_owned()
}
