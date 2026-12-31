//! Pure, bounds-checked NTFS MFT boot sector, fixup, and data-run parser.
//!
//! Adapted from MIT-licensed Glint (`shadijhade/glint` @
//! `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`, `crates/glint-index/src/record.rs`) and
//! `RustyFiles` (`gelenmedya/rustyfiles` @ `03ba0a3b34fe286dcbbce846059f08ed0445d697`,
//! `crates/rf-win/src/mft.rs`).

#![forbid(unsafe_code)]

use crate::le::{u16_at, u32_at, u64_at};

/// A contiguous run of NTFS clusters (`lcn == None` denotes a sparse hole).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataRun {
    /// Starting logical cluster number, or `None` for sparse runs.
    pub lcn: Option<u64>,
    /// Number of clusters covered by this run.
    pub clusters: u64,
}

/// Errors emitted while decoding NTFS mapping pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RunsError {
    /// Header or fields truncated or out of bounds.
    #[error("malformed NTFS data run")]
    Malformed,
    /// Offset overflowed past 2^63 clusters.
    #[error("NTFS data run past maximum volume size")]
    PastEnd,
    /// Offset landed before cluster 0.
    #[error("NTFS data run before volume start")]
    BeforeStart,
    /// Zero-length run.
    #[error("empty NTFS data run")]
    Empty,
    /// Mapping pairs lacked terminating zero byte.
    #[error("unterminated NTFS data runs")]
    Unterminated,
}

/// NTFS volume boot sector geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtfsBoot {
    /// Bytes per disk sector (typically 512 or 4096).
    pub bytes_per_sector: u32,
    /// Bytes per NTFS cluster.
    pub bytes_per_cluster: u32,
    /// Logical cluster number where `$MFT` begins.
    pub mft_lcn: u64,
    /// Size of one `$MFT` file record in bytes (typically 1024 or 4096).
    pub record_size: u32,
}

impl NtfsBoot {
    /// Parses an NTFS boot sector; returns `None` if not a valid NTFS boot sector.
    #[must_use]
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < 512 || b.get(3..11) != Some(b"NTFS    ") {
            return None;
        }
        let bytes_per_sector = u32::from(u16_at(b, 0x0B)?);
        let spc = *b.get(0x0D)?;
        let sectors_per_cluster = if spc > 0x80 {
            1u32.checked_shl(256u32.checked_sub(u32::from(spc))?)?
        } else {
            u32::from(spc)
        };
        let bytes_per_cluster = bytes_per_sector.checked_mul(sectors_per_cluster)?;
        let mft_lcn = u64_at(b, 0x30)?;
        #[allow(clippy::cast_possible_wrap)]
        let cpr = (*b.get(0x40)?) as i8;
        let record_size = if cpr < 0 {
            let shift = u32::from(cpr.unsigned_abs());
            1u32.checked_shl(shift)?
        } else {
            bytes_per_cluster.checked_mul(u32::from(cpr.unsigned_abs()))?
        };
        if bytes_per_sector < 256
            || bytes_per_cluster == 0
            || record_size < bytes_per_sector
            || record_size > 65_536
        {
            return None;
        }
        Some(Self {
            bytes_per_sector,
            bytes_per_cluster,
            mft_lcn,
            record_size,
        })
    }
}

/// Applies the NTFS Update Sequence Array (USA) fixup in place.
///
/// Returns `false` if the record header is malformed or a sector tail check byte mismatches.
#[must_use]
pub fn apply_fixup(rec: &mut [u8], stride: usize) -> bool {
    if rec.len() < 48 || stride < 2 {
        return false;
    }
    let Some(usa_off) = u16_at(rec, 4).map(usize::from) else {
        return false;
    };
    let Some(usa_count) = u16_at(rec, 6).map(usize::from) else {
        return false;
    };
    if usa_count == 0
        || usa_off.saturating_add(usa_count * 2) > rec.len()
        || (usa_count - 1).saturating_mul(stride) > rec.len()
    {
        return false;
    }
    let check = [rec[usa_off], rec[usa_off + 1]];
    for i in 1..usa_count {
        let end = i * stride;
        if rec[end - 2..end] != check {
            return false;
        }
        let real = [rec[usa_off + i * 2], rec[usa_off + i * 2 + 1]];
        rec[end - 2] = real[0];
        rec[end - 1] = real[1];
    }
    true
}

fn le_number(bytes: &[u8], fill: i64) -> i64 {
    bytes
        .iter()
        .rev()
        .fold(fill, |acc, &b| (acc << 8) | i64::from(b))
}

/// Decodes NTFS non-resident attribute mapping pairs into [`DataRun`] entries.
pub fn parse_runs(mapping: &[u8]) -> Result<Vec<DataRun>, RunsError> {
    let mut runs = Vec::new();
    let mut lcn: i64 = 0;
    let mut rest = mapping;
    while let Some((&header, fields)) = rest.split_first() {
        if header == 0 {
            return Ok(runs);
        }
        let len_size = usize::from(header & 0x0F);
        let off_size = usize::from(header >> 4);
        if len_size == 0 || len_size > 8 || off_size > 8 {
            return Err(RunsError::Malformed);
        }
        let total = len_size + off_size;
        let Some((pair, tail)) = fields.split_at_checked(total) else {
            return Err(RunsError::Malformed);
        };
        let (len_bytes, off_bytes) = pair.split_at(len_size);
        let clusters = u64::from_le_bytes({
            let mut tmp = [0u8; 8];
            tmp[..len_size].copy_from_slice(len_bytes);
            tmp
        });
        if clusters == 0 {
            return Err(RunsError::Empty);
        }
        let run_lcn = if off_size == 0 {
            None
        } else {
            let fill = if off_bytes[off_size - 1] & 0x80 != 0 {
                -1
            } else {
                0
            };
            let delta = le_number(off_bytes, fill);
            lcn = lcn.checked_add(delta).ok_or(RunsError::PastEnd)?;
            if lcn < 0 {
                return Err(RunsError::BeforeStart);
            }
            Some(lcn.cast_unsigned())
        };
        runs.push(DataRun {
            lcn: run_lcn,
            clusters,
        });
        rest = tail;
    }
    Err(RunsError::Unterminated)
}

/// Checks if a raw `$MFT` record header starts with `"FILE"` magic and reads its flags.
#[must_use]
pub fn mft_record_flags(rec: &[u8]) -> Option<(u16, u32)> {
    if rec.get(0..4) != Some(b"FILE") {
        return None;
    }
    Some((u16_at(rec, 22)?, u32_at(rec, 44)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_data_runs_including_sparse_and_negative_delta() {
        // Run 1: len=4, lcn=+0x20 (header 0x11)
        // Run 2: len=2, sparse (header 0x01)
        // Run 3: len=3, delta=-0x10 (header 0x11)
        let mapping = [0x11, 0x04, 0x20, 0x01, 0x02, 0x11, 0x03, 0xF0, 0x00];
        let runs = parse_runs(&mapping).expect("parse runs");
        assert_eq!(
            runs,
            vec![
                DataRun {
                    lcn: Some(0x20),
                    clusters: 4
                },
                DataRun {
                    lcn: None,
                    clusters: 2
                },
                DataRun {
                    lcn: Some(0x10),
                    clusters: 3
                },
            ]
        );
    }

    #[test]
    fn rejects_unterminated_and_empty_runs() {
        assert_eq!(
            parse_runs(&[0x11, 0x04, 0x20]),
            Err(RunsError::Unterminated)
        );
        assert_eq!(parse_runs(&[0x11, 0x00, 0x20, 0x00]), Err(RunsError::Empty));
    }
}
