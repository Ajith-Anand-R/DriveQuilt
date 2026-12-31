//! Storage intelligence engine: parallel folder sizes, largest files, type distribution,
//! volume utilization, and treemap generation.
//!
//! Directly reuses verbatim vendored upstream engines:
//! - `rf_core::treemap::{Rect, squarify}` from `RustyFiles` (MIT)
//! - `rf_win_ops::{diskusage, foldersize}` from `RustyFiles` (MIT, Windows)
//! - `drivequilt_native_index::FileIndex` backed by `glint-index` (MIT)

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use drivequilt_native_index::FileIndex;
use drivequilt_native_ops::{NativeEntryKind, list_dir};
use rayon::prelude::*;

pub use rf_core::treemap::{Rect, squarify};

/// Size and entry counts for a single immediate child folder or file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderSizeEntry {
    /// Display name.
    pub name: String,
    /// Full path on disk.
    pub path: PathBuf,
    /// True if directory.
    pub is_dir: bool,
    /// Total recursive bytes contained in this item.
    pub bytes: u64,
    /// Number of files contained (1 for a file).
    pub file_count: u64,
    /// Number of subdirectories contained.
    pub dir_count: u64,
    /// Percentage share of parent total (0.0..=100.0).
    pub share_pct: u32,
}

/// One largest-file record discovered during storage analysis.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LargestFileEntry {
    /// Filename.
    pub name: String,
    /// Full path on disk.
    pub path: PathBuf,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Lowercased extension without leading dot.
    pub extension: String,
}

/// Byte footprint aggregated by file extension.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypeDistributionEntry {
    /// Extension (e.g. `"mp4"`, `"pdf"`, `"(none)"`).
    pub extension: String,
    /// Number of files.
    pub file_count: u64,
    /// Total bytes.
    pub bytes: u64,
}

/// Volume utilization summary for the disk hosting an analyzed path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VolumeUtilization {
    /// Total volume capacity in bytes.
    pub total_bytes: u64,
    /// Free bytes available to the user.
    pub available_bytes: u64,
    /// Used bytes (`total - available`).
    pub used_bytes: u64,
    /// Used percentage rounded to nearest integer (`0..=100`).
    pub used_pct: u32,
}

/// Complete storage analysis snapshot for a directory or volume.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StorageReport {
    /// Analyzed root path.
    pub root: PathBuf,
    /// Total logical bytes discovered beneath `root`.
    pub total_bytes: u64,
    /// Total regular files counted.
    pub file_count: u64,
    /// Total directories counted.
    pub dir_count: u64,
    /// Immediate children sorted descending by byte footprint.
    pub children: Vec<FolderSizeEntry>,
    /// Largest individual files sorted descending by byte footprint.
    pub largest_files: Vec<LargestFileEntry>,
    /// Top extensions sorted descending by byte footprint.
    pub by_extension: Vec<TypeDistributionEntry>,
    /// Optional OS volume utilization stats.
    pub volume: Option<VolumeUtilization>,
    /// Wall-clock analysis time in microseconds.
    pub elapsed_us: u64,
}

/// One positioned treemap tile ready for rendering on Canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct TreemapTile {
    /// Display label.
    pub name: String,
    /// Optional full path for drill-down navigation.
    pub path: Option<PathBuf>,
    /// Byte size represented.
    pub bytes: u64,
    /// True if directory/folder.
    pub is_dir: bool,
    /// Computed rectangle in target bounds.
    pub rect: Rect,
}

/// Generates positioned treemap tiles from [`FolderSizeEntry`] items.
#[must_use]
pub fn layout_treemap(
    children: &[FolderSizeEntry],
    bounds: Rect,
    max_tiles: usize,
) -> Vec<TreemapTile> {
    let mut sorted: Vec<&FolderSizeEntry> = children.iter().filter(|c| c.bytes > 0).collect();
    sorted.sort_by_key(|c| Reverse(c.bytes));
    let limit = max_tiles.max(1);
    let mut items: Vec<(String, Option<PathBuf>, u64, bool)> = Vec::with_capacity(limit + 1);
    let mut other_bytes = 0u64;
    for (i, c) in sorted.into_iter().enumerate() {
        if i < limit {
            items.push((c.name.clone(), Some(c.path.clone()), c.bytes, c.is_dir));
        } else {
            other_bytes = other_bytes.saturating_add(c.bytes);
        }
    }
    if other_bytes > 0 {
        items.push(("Other".to_owned(), None, other_bytes, false));
    }
    let weights: Vec<u64> = items.iter().map(|i| i.2).collect();
    let rects = squarify(&weights, bounds);
    items
        .into_iter()
        .zip(rects)
        .map(|((name, path, bytes, is_dir), rect)| TreemapTile {
            name,
            path,
            bytes,
            is_dir,
            rect,
        })
        .collect()
}

type FileEntryTuple = (u64, String, PathBuf, String);
type ExtMap = HashMap<String, (u64, u64)>;
type ChildScanResult = (FolderSizeEntry, Vec<FileEntryTuple>, ExtMap);
type SubtreeScanResult = (u64, u64, u64, Vec<FileEntryTuple>, ExtMap);

/// Fast parallel directory analyzer using `drivequilt_native_ops::list_dir` and `rayon`.
#[must_use]
pub fn analyze_directory(root: &Path, top_files: usize, top_extensions: usize) -> StorageReport {
    let start = Instant::now();
    let mut direct_children = Vec::new();
    let _ = list_dir(root, 1024, &|| false, &mut |mut batch| {
        direct_children.append(&mut batch);
    });

    let child_results: Vec<ChildScanResult> = direct_children
        .into_par_iter()
        .map(|entry| {
            let child_path = root.join(&entry.name);
            let is_dir = matches!(entry.kind, NativeEntryKind::Directory) && !entry.is_reparse;
            if !is_dir {
                let ext = extension_of(&entry.name);
                let mut exts = HashMap::new();
                exts.insert(ext.clone(), (1u64, entry.size_bytes));
                let files = if entry.size_bytes > 0 {
                    vec![(
                        entry.size_bytes,
                        entry.name.clone(),
                        child_path.clone(),
                        ext,
                    )]
                } else {
                    Vec::new()
                };
                return (
                    FolderSizeEntry {
                        name: entry.name,
                        path: child_path,
                        is_dir: false,
                        bytes: entry.size_bytes,
                        file_count: 1,
                        dir_count: 0,
                        share_pct: 0,
                    },
                    files,
                    exts,
                );
            }
            let (bytes, fc, dc, largest, exts) = walk_subtree(&child_path, top_files.max(1));
            (
                FolderSizeEntry {
                    name: entry.name,
                    path: child_path,
                    is_dir: true,
                    bytes,
                    file_count: fc,
                    dir_count: dc.saturating_add(1),
                    share_pct: 0,
                },
                largest,
                exts,
            )
        })
        .collect();

    let mut children = Vec::with_capacity(child_results.len());
    let mut heap: BinaryHeap<Reverse<(u64, String, PathBuf, String)>> = BinaryHeap::new();
    let mut ext_map: HashMap<String, (u64, u64)> = HashMap::new();
    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    let mut dir_count = 0u64;

    for (entry, files, exts) in child_results {
        total_bytes = total_bytes.saturating_add(entry.bytes);
        file_count = file_count.saturating_add(entry.file_count);
        dir_count = dir_count.saturating_add(entry.dir_count);
        children.push(entry);
        for f in files {
            push_top(&mut heap, f, top_files.max(1));
        }
        for (ext, (cnt, sz)) in exts {
            let slot = ext_map.entry(ext).or_insert((0, 0));
            slot.0 = slot.0.saturating_add(cnt);
            slot.1 = slot.1.saturating_add(sz);
        }
    }

    finalize_shares(&mut children, total_bytes);
    let largest_files = drain_top(heap);
    let by_extension = finalize_extensions(ext_map, top_extensions);
    let volume = volume_utilization(root);
    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);

    StorageReport {
        root: root.to_path_buf(),
        total_bytes,
        file_count,
        dir_count,
        children,
        largest_files,
        by_extension,
        volume,
        elapsed_us,
    }
}

/// Computes instant storage analysis directly from an in-memory [`FileIndex`].
#[must_use]
pub fn analyze_index(index: &FileIndex, top_files: usize, top_extensions: usize) -> StorageReport {
    let start = Instant::now();
    let entries = index.entries();
    let mut child_stats: HashMap<u64, (u64, u64, u64)> = HashMap::new();
    let mut parent_of: HashMap<u64, u64> = HashMap::with_capacity(entries.len());
    let mut ext_map: HashMap<String, (u64, u64)> = HashMap::new();
    let mut heap: BinaryHeap<Reverse<(u64, String, PathBuf, String)>> = BinaryHeap::new();
    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    let mut dir_count = 0u64;

    for e in entries {
        parent_of.insert(e.id, e.parent_id);
        if e.is_dir {
            dir_count = dir_count.saturating_add(1);
        } else {
            file_count = file_count.saturating_add(1);
            total_bytes = total_bytes.saturating_add(e.size_bytes);
            let ext = if e.extension.is_empty() {
                "(none)".to_owned()
            } else {
                e.extension.clone()
            };
            let slot = ext_map.entry(ext.clone()).or_insert((0, 0));
            slot.0 = slot.0.saturating_add(1);
            slot.1 = slot.1.saturating_add(e.size_bytes);
            if top_files > 0 && e.size_bytes > 0 {
                push_top(
                    &mut heap,
                    (e.size_bytes, e.name.clone(), index.full_path_of(e), ext),
                    top_files,
                );
            }
        }
    }

    // Roll each entry up to its top-level child directly beneath root (`parent_id == 0`).
    for e in entries {
        let mut cur = e.id;
        let mut depth = 0usize;
        while let Some(&p) = parent_of.get(&cur) {
            if p == 0 || depth >= 128 {
                break;
            }
            cur = p;
            depth += 1;
        }
        let slot = child_stats.entry(cur).or_insert((0, 0, 0));
        if e.is_dir {
            slot.2 = slot.2.saturating_add(1);
        } else {
            slot.0 = slot.0.saturating_add(e.size_bytes);
            slot.1 = slot.1.saturating_add(1);
        }
    }

    let mut children: Vec<FolderSizeEntry> = entries
        .iter()
        .filter(|e| e.parent_id == 0)
        .map(|e| {
            let (bytes, fc, dc) = child_stats.get(&e.id).copied().unwrap_or((
                e.size_bytes,
                u64::from(!e.is_dir),
                u64::from(e.is_dir),
            ));
            FolderSizeEntry {
                name: e.name.clone(),
                path: index.root.join(&e.name),
                is_dir: e.is_dir,
                bytes,
                file_count: fc,
                dir_count: dc,
                share_pct: 0,
            }
        })
        .collect();

    finalize_shares(&mut children, total_bytes);
    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);

    StorageReport {
        root: index.root.clone(),
        total_bytes,
        file_count,
        dir_count,
        children,
        largest_files: drain_top(heap),
        by_extension: finalize_extensions(ext_map, top_extensions),
        volume: volume_utilization(&index.root),
        elapsed_us,
    }
}

/// Queries OS volume utilization stats for `path`.
#[must_use]
pub fn volume_utilization(path: &Path) -> Option<VolumeUtilization> {
    let stats = fs4::statvfs(path).ok()?;
    let total_bytes = stats.total_space();
    let available_bytes = stats.available_space();
    let used_bytes = total_bytes.saturating_sub(available_bytes);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let used_pct = if total_bytes > 0 {
        ((used_bytes as f64 / total_bytes as f64) * 100.0).round() as u32
    } else {
        0
    };
    Some(VolumeUtilization {
        total_bytes,
        available_bytes,
        used_bytes,
        used_pct: used_pct.min(100),
    })
}

fn walk_subtree(root: &Path, top_n: usize) -> SubtreeScanResult {
    let mut stack = vec![root.to_path_buf()];
    let mut bytes = 0u64;
    let mut fc = 0u64;
    let mut dc = 0u64;
    let mut heap = BinaryHeap::new();
    let mut exts: HashMap<String, (u64, u64)> = HashMap::new();

    while let Some(dir) = stack.pop() {
        let _ = list_dir(&dir, 1024, &|| false, &mut |batch| {
            for e in batch {
                let is_dir = matches!(e.kind, NativeEntryKind::Directory) && !e.is_reparse;
                if is_dir {
                    dc = dc.saturating_add(1);
                    stack.push(dir.join(&e.name));
                } else {
                    fc = fc.saturating_add(1);
                    bytes = bytes.saturating_add(e.size_bytes);
                    let ext = extension_of(&e.name);
                    let slot = exts.entry(ext.clone()).or_insert((0, 0));
                    slot.0 = slot.0.saturating_add(1);
                    slot.1 = slot.1.saturating_add(e.size_bytes);
                    if e.size_bytes > 0 {
                        let full = dir.join(&e.name);
                        push_top(&mut heap, (e.size_bytes, e.name, full, ext), top_n);
                    }
                }
            }
        });
    }
    let files = heap.into_iter().map(|Reverse(v)| v).collect();
    (bytes, fc, dc, files, exts)
}

fn extension_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => "(none)".to_owned(),
    }
}

fn push_top(
    heap: &mut BinaryHeap<Reverse<(u64, String, PathBuf, String)>>,
    item: (u64, String, PathBuf, String),
    limit: usize,
) {
    if heap.len() < limit {
        heap.push(Reverse(item));
    } else if let Some(Reverse(min)) = heap.peek()
        && item.0 > min.0
    {
        let _ = heap.pop();
        heap.push(Reverse(item));
    }
}

fn drain_top(heap: BinaryHeap<Reverse<(u64, String, PathBuf, String)>>) -> Vec<LargestFileEntry> {
    let mut items: Vec<_> = heap.into_iter().map(|Reverse(v)| v).collect();
    items.sort_by_key(|v| Reverse(v.0));
    items
        .into_iter()
        .map(|(size_bytes, name, path, extension)| LargestFileEntry {
            name,
            path,
            size_bytes,
            extension,
        })
        .collect()
}

fn finalize_shares(children: &mut [FolderSizeEntry], total: u64) {
    children.sort_by_key(|c| Reverse(c.bytes));
    if total == 0 {
        return;
    }
    for c in children {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        {
            c.share_pct = ((c.bytes as f64 / total as f64) * 100.0).round() as u32;
        }
    }
}

fn finalize_extensions(
    map: HashMap<String, (u64, u64)>,
    limit: usize,
) -> Vec<TypeDistributionEntry> {
    let mut out: Vec<TypeDistributionEntry> = map
        .into_iter()
        .map(|(extension, (file_count, bytes))| TypeDistributionEntry {
            extension,
            file_count,
            bytes,
        })
        .collect();
    out.sort_by_key(|e| Reverse(e.bytes));
    if limit > 0 {
        out.truncate(limit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_directory_and_generates_treemap_tiles() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("media")).expect("mkdir");
        std::fs::create_dir_all(dir.path().join("docs")).expect("mkdir");
        std::fs::write(dir.path().join("media/clip.mp4"), vec![0u8; 4096]).expect("write");
        std::fs::write(dir.path().join("docs/report.pdf"), vec![0u8; 1024]).expect("write");

        let report = analyze_directory(dir.path(), 10, 10);
        assert_eq!(report.total_bytes, 5120);
        assert_eq!(report.file_count, 2);
        assert_eq!(report.children[0].name, "media");
        assert_eq!(report.largest_files[0].name, "clip.mp4");
        assert_eq!(report.by_extension[0].extension, "mp4");

        let tiles = layout_treemap(&report.children, Rect::new(0.0, 0.0, 500.0, 300.0), 12);
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].name, "media");
    }
}
