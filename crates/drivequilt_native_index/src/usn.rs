//! Pure, bounds-checked NTFS USN change journal record parser (`USN_RECORD_V2` and `V3`).
//!
//! Adapted from MIT-licensed Glint (`shadijhade/glint` @
//! `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`, `crates/glint-index/src/usn.rs`).
//!
//! Copyright (c) 2025-2026 Shadi Sadi — MIT License.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use crate::le::{i64_at, u16_at, u32_at, u64_at};

/// File or directory created (`USN_REASON_FILE_CREATE`).
pub const REASON_FILE_CREATE: u32 = 0x0000_0100;
/// File or directory deleted (`USN_REASON_FILE_DELETE`).
pub const REASON_FILE_DELETE: u32 = 0x0000_0200;
/// Name before a rename (`USN_REASON_RENAME_OLD_NAME`).
pub const REASON_RENAME_OLD_NAME: u32 = 0x0000_1000;
/// Name after a rename (`USN_REASON_RENAME_NEW_NAME`).
pub const REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;
/// Hard link changed (`USN_REASON_HARD_LINK_CHANGE`).
pub const REASON_HARD_LINK_CHANGE: u32 = 0x0001_0000;
/// Final handle closed (`USN_REASON_CLOSE`).
pub const REASON_CLOSE: u32 = 0x8000_0000;
/// File attribute directory bit (`FILE_ATTRIBUTE_DIRECTORY`).
pub const ATTR_DIRECTORY: u32 = 0x0010;

/// One parsed USN journal entry from `FSCTL_READ_USN_JOURNAL` or `FSCTL_ENUM_USN_DATA`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsnRecord {
    /// Update sequence number position in the journal.
    pub usn: i64,
    /// NTFS file reference number (low 48 bits identify the MFT record).
    pub file_ref: u64,
    /// Parent directory file reference number.
    pub parent_ref: u64,
    /// Timestamp as Windows `FILETIME`.
    pub timestamp_ft: i64,
    /// Accumulated `USN_REASON_*` flags.
    pub reason: u32,
    /// `FILE_ATTRIBUTE_*` flags.
    pub attributes: u32,
    /// Entry base filename (without parent directory).
    pub name: String,
}

impl UsnRecord {
    /// Extracts the 48-bit MFT record number for the entry.
    #[must_use]
    pub const fn file_id(&self) -> u64 {
        self.file_ref & 0x0000_FFFF_FFFF_FFFF
    }

    /// Extracts the 48-bit MFT record number for the parent folder.
    #[must_use]
    pub const fn parent_id(&self) -> u64 {
        self.parent_ref & 0x0000_FFFF_FFFF_FFFF
    }

    /// Returns `true` if this entry represents a directory.
    #[must_use]
    pub const fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
}

fn parse_record(r: &[u8]) -> Option<UsnRecord> {
    let major = u16_at(r, 4)?;
    let (file_ref, parent_ref, rest) = match major {
        2 => (u64_at(r, 8)?, u64_at(r, 16)?, 24),
        3 => (u64_at(r, 8)?, u64_at(r, 24)?, 40),
        _ => return None,
    };
    let name_len = usize::from(u16_at(r, rest + 32)?);
    let name_off = usize::from(u16_at(r, rest + 34)?);
    let name_bytes = r.get(name_off..name_off.checked_add(name_len)?)?;
    let units: Vec<u16> = name_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    Some(UsnRecord {
        usn: i64_at(r, rest)?,
        timestamp_ft: i64_at(r, rest + 8)?,
        reason: u32_at(r, rest + 16)?,
        attributes: u32_at(r, rest + 28)?,
        file_ref,
        parent_ref,
        name: String::from_utf16_lossy(&units),
    })
}

/// Parses one page returned by `FSCTL_READ_USN_JOURNAL` or `FSCTL_ENUM_USN_DATA`.
///
/// Returns `(next_usn, records, malformed_count)`.
#[must_use]
pub fn parse_page_counted(page: &[u8]) -> Option<(i64, Vec<UsnRecord>, usize)> {
    let next_usn = i64_at(page, 0)?;
    let mut records = Vec::new();
    let mut lost = 0usize;
    let mut at = 8usize;
    while let Some(len) = u32_at(page, at) {
        let len = len as usize;
        if len < 8 {
            lost += 1;
            break;
        }
        let Some(end) = at.checked_add(len) else {
            lost += 1;
            break;
        };
        let Some(raw) = page.get(at..end) else {
            lost += 1;
            break;
        };
        match parse_record(raw) {
            Some(rec) => records.push(rec),
            None => lost += 1,
        }
        at = end;
    }
    Some((next_usn, records, lost))
}

/// Returns unique touched MFT record numbers from a batch of USN records.
#[must_use]
pub fn touched_file_ids(records: &[UsnRecord]) -> Vec<u64> {
    let mut seen = HashSet::with_capacity(records.len());
    let mut out = Vec::with_capacity(records.len());
    for rec in records {
        let id = rec.file_id();
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_v2(file_ref: u64, parent_ref: u64, usn: i64, reason: u32, name: &str) -> Vec<u8> {
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let name_bytes_len = utf16.len() * 2;
        let rec_len = 60 + name_bytes_len;
        let mut buf = vec![0u8; rec_len];
        buf[0..4].copy_from_slice(&u32::try_from(rec_len).expect("len").to_le_bytes());
        buf[4..6].copy_from_slice(&2u16.to_le_bytes());
        buf[8..16].copy_from_slice(&file_ref.to_le_bytes());
        buf[16..24].copy_from_slice(&parent_ref.to_le_bytes());
        buf[24..32].copy_from_slice(&usn.to_le_bytes());
        buf[40..44].copy_from_slice(&reason.to_le_bytes());
        buf[56..58].copy_from_slice(
            &u16::try_from(name_bytes_len)
                .expect("name len")
                .to_le_bytes(),
        );
        buf[58..60].copy_from_slice(&60u16.to_le_bytes());
        for (i, u) in utf16.iter().enumerate() {
            buf[60 + i * 2..62 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        buf
    }

    #[test]
    fn parses_v2_page_and_counts_corrupt_tail() {
        let mut page = Vec::new();
        page.extend_from_slice(&4200i64.to_le_bytes());
        page.extend_from_slice(&make_v2(
            0x0001_0000_0000_002A,
            5,
            100,
            REASON_FILE_CREATE,
            "notes.md",
        ));
        page.extend_from_slice(&999u32.to_le_bytes()); // truncated record

        let (next, recs, lost) = parse_page_counted(&page).expect("parse page");
        assert_eq!(next, 4200);
        assert_eq!(recs.len(), 1);
        assert_eq!(lost, 1);
        assert_eq!(recs[0].name, "notes.md");
        assert_eq!(recs[0].file_id(), 0x2A);
        assert_eq!(recs[0].parent_id(), 5);
    }
}
