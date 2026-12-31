//! Safe archive inspection, extraction, creation, and editing for `DriveQuilt`.
//!
//! Thin `#![forbid(unsafe_code)]` adapter directly over vendored MIT-licensed
//! `rf-archive` (`gelenmedya/rustyfiles` @ `03ba0a3b34fe286dcbbce846059f08ed0445d697`).
//! Supports ZIP (`zip 9.x`), 7z (`sevenz-rust2`), tar / tar.gz / tar.zst / tar.xz / tar.bz2,
//! single-file gz / xz / zst / bz2, and ISO 9660 / UDF images via crates.io codecs.
//! Git-only RAR decoding (`rarchive`) is excluded per `deny.toml` (`allow-git = []`) and
//! returns an explicit error if requested.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use rf_archive::{
    self, CompressOptions, CompressStats, Format as ArchiveFormat, Options as ArchiveOptions,
    PasswordError, Progress as ArchiveProgress, Taken, add as add_to_archive, check_password,
    compress_with, convert as convert_archive, create_dir as create_archive_dir,
    delete as delete_from_archive, formats as supported_extensions, is_editable, needs_password,
    rename as rename_in_archive,
};

/// Errors produced by archive operations.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// Archive format is unsupported or excluded (e.g. git-only RAR).
    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),
    /// Entry path escapes the target extraction directory.
    #[error("unsafe archive entry path rejected: {0}")]
    UnsafePath(String),
    /// Operation cancelled cooperatively.
    #[error("archive operation cancelled")]
    Cancelled,
    /// Underlying I/O error.
    #[error("archive I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Codec or engine error from vendored `rf-archive`.
    #[error("archive error: {0}")]
    Format(String),
}

/// Metadata for one entry inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Normalized relative path inside the archive.
    pub name: String,
    /// Uncompressed size in bytes.
    pub uncompressed_bytes: u64,
    /// Compressed size in bytes (0 when unknown for streaming formats).
    pub compressed_bytes: u64,
    /// True if directory entry.
    pub is_dir: bool,
    /// Last modification timestamp in Unix milliseconds (`0` if unknown).
    pub modified_ms: i64,
    /// True if entry payload is encrypted.
    pub encrypted: bool,
}

impl From<rf_archive::ArchiveEntry> for ArchiveEntry {
    fn from(e: rf_archive::ArchiveEntry) -> Self {
        Self {
            name: e.path,
            uncompressed_bytes: e.size,
            compressed_bytes: e.packed,
            is_dir: e.is_dir,
            modified_ms: e.modified_ms,
            encrypted: e.encrypted,
        }
    }
}

/// Summary returned after extracting an archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractReport {
    /// Files extracted.
    pub files_extracted: usize,
    /// Directories created.
    pub dirs_created: usize,
    /// Total uncompressed bytes written.
    pub bytes_written: u64,
    /// Files auto-renamed to avoid overwriting existing files.
    pub renamed: usize,
    /// Links skipped for safety.
    pub skipped: usize,
}

/// Validates that an archive entry path stays strictly inside `dest_root`.
pub fn safe_join(dest_root: &Path, raw_entry: &str) -> Result<PathBuf, ArchiveError> {
    let normalized = raw_entry.replace('\\', "/");
    let rel = Path::new(&normalized);
    let mut clean = dest_root.to_path_buf();
    let mut pushed = false;
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                clean.push(seg);
                pushed = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ArchiveError::UnsafePath(raw_entry.to_owned()));
            }
        }
    }
    if !pushed && !normalized.is_empty() && normalized != "." && normalized != "/" {
        return Err(ArchiveError::UnsafePath(raw_entry.to_owned()));
    }
    Ok(clean)
}

fn map_rf_error(err: &anyhow::Error) -> ArchiveError {
    if err.downcast_ref::<rf_archive::Cancelled>().is_some() {
        return ArchiveError::Cancelled;
    }
    ArchiveError::Format(format!("{err:#}"))
}

/// Detects supported archive format using vendored `rf-archive`.
///
/// Returns `false` for RAR/CBR because the git-only `rarchive` crate is excluded.
#[must_use]
pub fn is_supported_archive(path: &Path) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rar") || ext.eq_ignore_ascii_case("cbr"))
    {
        return false;
    }
    rf_archive::is_supported(path)
}

/// Lists entries inside any archive supported by vendored `rf-archive`.
pub fn list_archive(path: &Path) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    list_archive_with(path, &ArchiveOptions::default())
}

/// Lists entries using explicit `rf-archive` options (such as a password or subset selection).
pub fn list_archive_with(
    path: &Path,
    opts: &ArchiveOptions,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    rf_archive::list_with(path, opts)
        .map(|entries| entries.into_iter().map(ArchiveEntry::from).collect())
        .map_err(|e| map_rf_error(&e))
}

/// Extracts an archive safely into `dest_dir` via vendored `rf-archive` (Zip Slip checks,
/// no silent overwrites, cooperative cancellation).
pub fn extract_archive(
    archive_path: &Path,
    dest_dir: &Path,
    cancel: &AtomicBool,
) -> Result<ExtractReport, ArchiveError> {
    extract_archive_with(archive_path, dest_dir, &ArchiveOptions::default(), cancel)
}

/// Extracts an archive with explicit `rf-archive` options (passwords, conflict rules, selection).
pub fn extract_archive_with(
    archive_path: &Path,
    dest_dir: &Path,
    opts: &ArchiveOptions,
    cancel: &AtomicBool,
) -> Result<ExtractReport, ArchiveError> {
    let mut noop = |_p: ArchiveProgress| {};
    let stats = rf_archive::extract_with(archive_path, dest_dir, opts, &mut noop, &|| {
        cancel.load(Ordering::Acquire)
    })
    .map_err(|e| map_rf_error(&e))?;

    Ok(ExtractReport {
        files_extracted: usize::try_from(stats.files).unwrap_or(usize::MAX),
        dirs_created: usize::try_from(stats.dirs).unwrap_or(usize::MAX),
        bytes_written: stats.bytes,
        renamed: usize::try_from(stats.renamed).unwrap_or(usize::MAX),
        skipped: usize::try_from(stats.skipped).unwrap_or(usize::MAX),
    })
}

/// Creates a deflated ZIP archive from `sources` (files or directories) via vendored `rf-archive`.
pub fn create_zip(
    zip_path: &Path,
    sources: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<usize, ArchiveError> {
    let mut noop = |_p: ArchiveProgress| {};
    let stats = rf_archive::compress_with(
        sources,
        zip_path,
        ArchiveFormat::Zip,
        6,
        &CompressOptions::default(),
        &mut noop,
        &|| cancel.load(Ordering::Acquire),
    )
    .map_err(|e| map_rf_error(&e))?;
    Ok(usize::try_from(stats.files).unwrap_or(usize::MAX))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zip_slip_traversal() {
        let root = Path::new("/tmp/safe");
        assert!(safe_join(root, "../evil.txt").is_err());
        assert!(safe_join(root, "a/../../evil.txt").is_err());
        assert!(safe_join(root, "/etc/passwd").is_err());
        assert!(safe_join(root, "nested/ok.txt").is_ok());
    }

    #[test]
    fn zip_create_list_and_extract_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("hello.txt");
        std::fs::write(&src, b"DriveQuilt archive test").expect("write");
        let zip_path = dir.path().join("bundle.zip");
        let out_dir = dir.path().join("extracted");
        let cancel = AtomicBool::new(false);

        let added = create_zip(&zip_path, &[src], &cancel).expect("create zip");
        assert_eq!(added, 1);

        let list = list_archive(&zip_path).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "hello.txt");

        let rep = extract_archive(&zip_path, &out_dir, &cancel).expect("extract");
        assert_eq!(rep.files_extracted, 1);
        assert_eq!(
            std::fs::read(out_dir.join("hello.txt")).expect("read"),
            b"DriveQuilt archive test"
        );
    }

    #[test]
    fn rar_returns_explicit_excluded_error() {
        let path = Path::new("missing.rar");
        assert!(!is_supported_archive(path));
        let err = list_archive(path).expect_err("rar should fail cleanly");
        assert!(err.to_string().to_ascii_lowercase().contains("rar"));
    }
}
