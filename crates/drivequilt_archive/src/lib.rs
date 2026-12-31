//! Safe archive inspection, extraction, and creation for `DriveQuilt`.
//!
//! Heavy codecs are gated behind optional Cargo features (`zip-format` enabled by default;
//! `tar-gz` optional). Inspired by MIT-licensed `RustyFiles` (`crates/rf-archive`).
//! Git-only RAR codecs (`rarchive`) are excluded to comply with `deny.toml` (`allow-git = []`).
//!
//! Guarantees:
//! - Rejects path traversal (`..`, absolute paths, Windows drive prefixes — "Zip Slip").
//! - Enforces central-directory/local-header consistency on ZIP extraction (`zip` 9.x).
//! - Reports exact errors instead of swallowing partial extraction failures.
//! - Supports cooperative cancellation.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Errors produced by archive operations.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// Archive format is unsupported or its Cargo feature is disabled.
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
    /// Codec-specific error.
    #[error("archive format error: {0}")]
    Format(String),
}

/// Metadata for one entry inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Normalized relative path inside the archive.
    pub name: String,
    /// Uncompressed size in bytes.
    pub uncompressed_bytes: u64,
    /// Compressed size in bytes.
    pub compressed_bytes: u64,
    /// True if directory entry.
    pub is_dir: bool,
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

fn is_zip_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

fn is_tar_gz_path(path: &Path) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tgz"))
    {
        return true;
    }
    path.to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".tar.gz")
}

/// Detects supported archive format from filename extension.
#[must_use]
pub fn is_supported_archive(path: &Path) -> bool {
    (cfg!(feature = "zip-format") && is_zip_path(path))
        || (cfg!(feature = "tar-gz") && is_tar_gz_path(path))
}

/// Lists entries inside a supported archive without extracting files.
pub fn list_archive(path: &Path) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    #[cfg(feature = "zip-format")]
    if is_zip_path(path) {
        let file = std::fs::File::open(path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|e| ArchiveError::Format(e.to_string()))?;
        let mut out = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| ArchiveError::Format(e.to_string()))?;
            let entry_name = entry
                .name()
                .map_err(|e| ArchiveError::Format(e.to_string()))?
                .into_owned();
            out.push(ArchiveEntry {
                name: entry_name,
                uncompressed_bytes: entry.size(),
                compressed_bytes: entry.compressed_size(),
                is_dir: entry.is_dir(),
            });
        }
        return Ok(out);
    }

    #[cfg(feature = "tar-gz")]
    if is_tar_gz_path(path) {
        let file = std::fs::File::open(path)?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(gz);
        let mut out = Vec::new();
        for item in tar.entries()? {
            let entry = item?;
            let p = entry.path()?.to_string_lossy().into_owned();
            let sz = entry.size();
            let is_dir = entry.header().entry_type().is_dir();
            out.push(ArchiveEntry {
                name: p,
                uncompressed_bytes: sz,
                compressed_bytes: 0,
                is_dir,
            });
        }
        return Ok(out);
    }

    Err(ArchiveError::UnsupportedFormat(
        path.to_string_lossy().to_lowercase(),
    ))
}

/// Extracts a supported archive safely into `dest_dir` with Zip Slip and header consistency checks.
pub fn extract_archive(
    archive_path: &Path,
    dest_dir: &Path,
    cancel: &AtomicBool,
) -> Result<ExtractReport, ArchiveError> {
    std::fs::create_dir_all(dest_dir)?;

    #[cfg(feature = "zip-format")]
    if is_zip_path(archive_path) {
        let file = std::fs::File::open(archive_path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|e| ArchiveError::Format(e.to_string()))?;
        archive
            .validate_header_consistency()
            .map_err(|e| ArchiveError::Format(e.to_string()))?;
        let mut report = ExtractReport::default();
        for i in 0..archive.len() {
            if cancel.load(Ordering::Acquire) {
                return Err(ArchiveError::Cancelled);
            }
            let mut entry = archive
                .by_index(i)
                .map_err(|e| ArchiveError::Format(e.to_string()))?;
            let entry_name = entry
                .name()
                .map_err(|e| ArchiveError::Format(e.to_string()))?;
            let target = safe_join(dest_dir, &entry_name)?;
            if entry.is_dir() {
                std::fs::create_dir_all(&target)?;
                report.dirs_created += 1;
            } else {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out_file = std::fs::File::create(&target)?;
                let written = std::io::copy(&mut entry, &mut out_file)?;
                report.files_extracted += 1;
                report.bytes_written = report.bytes_written.saturating_add(written);
            }
        }
        return Ok(report);
    }

    #[cfg(feature = "tar-gz")]
    if is_tar_gz_path(archive_path) {
        let file = std::fs::File::open(archive_path)?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(gz);
        let mut report = ExtractReport::default();
        for item in tar.entries()? {
            if cancel.load(Ordering::Acquire) {
                return Err(ArchiveError::Cancelled);
            }
            let mut entry = item?;
            let raw = entry.path()?.to_string_lossy().into_owned();
            let target = safe_join(dest_dir, &raw)?;
            if entry.header().entry_type().is_dir() {
                std::fs::create_dir_all(&target)?;
                report.dirs_created += 1;
            } else {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out_file = std::fs::File::create(&target)?;
                let written = std::io::copy(&mut entry, &mut out_file)?;
                report.files_extracted += 1;
                report.bytes_written = report.bytes_written.saturating_add(written);
            }
        }
        return Ok(report);
    }

    Err(ArchiveError::UnsupportedFormat(
        archive_path.to_string_lossy().to_lowercase(),
    ))
}

#[cfg(feature = "zip-format")]
/// Creates a deflated ZIP archive from `sources` (files or directories).
pub fn create_zip(
    zip_path: &Path,
    sources: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<usize, ArchiveError> {
    use std::io::Write;
    let file = std::fs::File::create(zip_path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut count = 0usize;

    for src in sources {
        if cancel.load(Ordering::Acquire) {
            return Err(ArchiveError::Cancelled);
        }
        let base_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| ArchiveError::UnsafePath(src.display().to_string()))?;
        if src.is_dir() {
            let mut stack = vec![(src.clone(), base_name)];
            while let Some((dir, prefix)) = stack.pop() {
                for entry in std::fs::read_dir(&dir)? {
                    if cancel.load(Ordering::Acquire) {
                        return Err(ArchiveError::Cancelled);
                    }
                    let entry = entry?;
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let rel = format!("{prefix}/{name}");
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push((path, rel));
                    } else {
                        writer
                            .start_file(&rel, options)
                            .map_err(|e| ArchiveError::Format(e.to_string()))?;
                        let mut f = std::fs::File::open(&path)?;
                        std::io::copy(&mut f, &mut writer)?;
                        count += 1;
                    }
                }
            }
        } else {
            writer
                .start_file(&base_name, options)
                .map_err(|e| ArchiveError::Format(e.to_string()))?;
            let mut f = std::fs::File::open(src)?;
            std::io::copy(&mut f, &mut writer)?;
            count += 1;
        }
    }
    writer
        .flush()
        .map_err(|e| ArchiveError::Format(e.to_string()))?;
    writer
        .finish()
        .map_err(|e| ArchiveError::Format(e.to_string()))?;
    Ok(count)
}

#[cfg(test)]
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

    #[cfg(feature = "zip-format")]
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
}
