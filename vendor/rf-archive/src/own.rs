//! Disabled shim replacing upstream `rf-archive/src/own.rs` (which wraps git-only `rarchive`).
//!
//! ZIP, 7z, tar, gzip, zstd, bzip2, xz, and ISO 9660/UDF fall through directly to their real
//! crates.io engines (`zip 9`, `sevenz-rust2`, `tar`, `flate2`, `zstd`, `bzip2`, `lzma-rust2`,
//! `hadris-iso`, `hadris-udf`).

use std::path::Path;
use std::time::SystemTime;

use anyhow::{Result, anyhow};

use crate::rarchive;
use crate::{ExtractStats, Only, Progress, collision};

pub(crate) fn map_err(e: rarchive::Error) -> anyhow::Error {
    anyhow!("{e}")
}

pub(crate) fn describe(e: &rarchive::Error) -> String {
    e.to_string()
}

pub(crate) fn mtime(_e: &rarchive::Entry) -> Option<SystemTime> {
    None
}

pub(crate) fn extract(
    _a: rarchive::Archive,
    _rar: bool,
    _dest: &Path,
    _only: &Only,
    _collision: &collision::CollisionFilter,
    _progress: &mut dyn FnMut(Progress),
    _cancelled: &dyn Fn() -> bool,
) -> Result<ExtractStats> {
    Err(anyhow!("{}", rarchive::RAR_EXCLUDED_MSG))
}
