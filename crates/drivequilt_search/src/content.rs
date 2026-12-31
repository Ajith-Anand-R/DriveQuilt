//! Pure-Rust native content search (replaces external `rg` / ripgrep requirement).
//!
//! Scans text files in parallel using `rayon` and `memchr::memmem::Finder`, skipping
//! likely-binary files (NUL byte in leading 8 KiB) and files larger than `max_file_bytes`,
//! with cooperative cancellation and bounded result counts.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use drivequilt_native_ops::{NativeEntryKind, list_dir};
use memchr::memmem;
use rayon::prelude::*;

/// Single line match returned by [`search_content`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContentMatch {
    /// Absolute or root-relative file path containing the match.
    pub path: PathBuf,
    /// 1-indexed line number.
    pub line_number: usize,
    /// Truncated line preview snippet (UTF-8 safe).
    pub line_preview: String,
}

/// Options controlling [`search_content`].
#[derive(Debug, Clone)]
pub struct ContentSearchOptions {
    /// Case-insensitive matching (default `true`).
    pub case_insensitive: bool,
    /// Maximum individual file size scanned in bytes (default 16 MiB).
    pub max_file_bytes: u64,
    /// Maximum total matches returned (default 200).
    pub max_results: usize,
    /// Optional extension filter (lowercase without leading dot).
    pub extension: Option<String>,
}

impl Default for ContentSearchOptions {
    fn default() -> Self {
        Self {
            case_insensitive: true,
            max_file_bytes: 16 * 1024 * 1024,
            max_results: 200,
            extension: None,
        }
    }
}

/// Searches file contents under `root` in pure Rust without requiring external `rg`.
#[must_use]
pub fn search_content(
    root: &Path,
    needle: &str,
    opts: &ContentSearchOptions,
    cancel: &AtomicBool,
) -> Vec<ContentMatch> {
    let query = needle.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let normalized = if opts.case_insensitive {
        query.to_lowercase()
    } else {
        query.to_owned()
    };

    // Collect candidate files using DriveQuilt's fast native directory enumerator.
    let mut candidates = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        let _ = list_dir(
            &dir,
            1024,
            &|| cancel.load(Ordering::Acquire),
            &mut |batch| {
                for entry in batch {
                    let path = dir.join(&entry.name);
                    let is_dir =
                        matches!(entry.kind, NativeEntryKind::Directory) && !entry.is_reparse;
                    if is_dir {
                        // Skip VCS internals and build artifact directories for responsive searches.
                        if !matches!(entry.name.as_str(), ".git" | "target" | "node_modules") {
                            stack.push(path);
                        }
                    } else if entry.size_bytes > 0 && entry.size_bytes <= opts.max_file_bytes {
                        if let Some(ref ext) = opts.extension {
                            let file_ext = path
                                .extension()
                                .map(|e| e.to_string_lossy().to_lowercase())
                                .unwrap_or_default();
                            if file_ext != *ext {
                                continue;
                            }
                        }
                        candidates.push(path);
                    }
                }
            },
        );
    }

    let finder = memmem::Finder::new(normalized.as_bytes());
    let found_count = AtomicUsize::new(0);
    let results: Mutex<Vec<ContentMatch>> = Mutex::new(Vec::new());
    let max_results = opts.max_results.max(1);

    candidates.par_iter().for_each(|path| {
        if cancel.load(Ordering::Acquire) || found_count.load(Ordering::Relaxed) >= max_results {
            return;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return;
        };
        let mut head = [0u8; 8192];
        let Ok(n) = file.read(&mut head) else {
            return;
        };
        if n == 0 || memchr::memchr(0, &head[..n]).is_some() {
            return; // skip empty or likely-binary files
        }
        let mut bytes = Vec::with_capacity(n.saturating_add(4096));
        bytes.extend_from_slice(&head[..n]);
        if file.read_to_end(&mut bytes).is_err() {
            return;
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return;
        };
        for (idx, line) in text.lines().enumerate() {
            if cancel.load(Ordering::Acquire) || found_count.load(Ordering::Relaxed) >= max_results
            {
                return;
            }
            let matched = if opts.case_insensitive {
                finder.find(line.to_lowercase().as_bytes()).is_some()
            } else {
                finder.find(line.as_bytes()).is_some()
            };
            if matched {
                let prev = found_count.fetch_add(1, Ordering::Relaxed);
                if prev >= max_results {
                    return;
                }
                let preview = truncate_utf8(line.trim(), 200);
                if let Ok(mut guard) = results.lock() {
                    guard.push(ContentMatch {
                        path: path.clone(),
                        line_number: idx + 1,
                        line_preview: preview,
                    });
                }
            }
        }
    });

    let mut out = results.into_inner().unwrap_or_default();
    out.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line_number.cmp(&b.line_number))
    });
    out.truncate(max_results);
    out
}

fn truncate_utf8(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_text_skips_binary_and_respects_extension_filter() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("notes.md"),
            "line one\nDriveQuilt Rocks\nline three",
        )
        .expect("write");
        std::fs::write(dir.path().join("other.log"), "drivequilt rocks in log").expect("write");
        std::fs::write(dir.path().join("binary.bin"), b"\0\x01drivequilt rocks").expect("write");

        let cancel = AtomicBool::new(false);
        let hits = search_content(
            dir.path(),
            "drivequilt rocks",
            &ContentSearchOptions::default(),
            &cancel,
        );
        assert_eq!(hits.len(), 2);

        let md_only = search_content(
            dir.path(),
            "drivequilt",
            &ContentSearchOptions {
                extension: Some("md".to_owned()),
                ..ContentSearchOptions::default()
            },
            &cancel,
        );
        assert_eq!(md_only.len(), 1);
        assert_eq!(md_only[0].line_number, 2);
    }
}
