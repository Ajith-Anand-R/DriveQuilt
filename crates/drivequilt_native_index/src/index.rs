//! Compact in-memory file index for instant search, folder sizes, and incremental updates.
//!
//! Inspired by MIT-licensed Glint (`shadijhade/glint` @
//! `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`, `crates/glint-index/src/tree/`).

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use drivequilt_native_ops::{NativeEntryKind, list_dir};
use memchr::memmem;
use rayon::prelude::*;

/// Indexing backend actually used to construct a [`FileIndex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum IndexBackend {
    /// Windows NTFS USN/MFT enumeration (`FSCTL_ENUM_USN_DATA`).
    NtfsUsn,
    /// Fast parallel directory walk (`FindFirstFileExW` on Windows, `read_dir` elsewhere).
    NativeWalk,
}

impl IndexBackend {
    /// Human-readable label for UI diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NtfsUsn => "NTFS USN/MFT",
            Self::NativeWalk => "Fast Native Walk",
        }
    }
}

/// One indexed filesystem entry stored compactly inside [`FileIndex`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedEntry {
    /// Unique record ID within this index (MFT record ID for NTFS, synthetic sequence for walk).
    pub id: u64,
    /// Parent directory ID (`0` for root).
    pub parent_id: u64,
    /// Entry base filename (UTF-8).
    pub name: String,
    /// Lowercased UTF-8 name cached for fast case-insensitive substring matching.
    pub name_lower: String,
    /// Whether this entry is a directory.
    pub is_dir: bool,
    /// Logical byte size (0 for directories; recursive size computed by storage analysis).
    pub size_bytes: u64,
    /// Last modification timestamp in epoch milliseconds.
    pub modified_ms: Option<i64>,
    /// Lowercased extension without leading dot.
    pub extension: String,
}

/// Search query parameters evaluated against [`FileIndex`].
#[derive(Debug, Clone, Default)]
pub struct IndexQuery {
    /// Substring query (matched case-insensitively against filename).
    pub text: String,
    /// Optional extension filter (lowercase, no leading dot).
    pub extension: Option<String>,
    /// Optional filter for directories (`Some(true)`) or files (`Some(false)`).
    pub only_dirs: Option<bool>,
    /// Optional minimum byte size filter.
    pub min_size: Option<u64>,
    /// Optional maximum byte size filter.
    pub max_size: Option<u64>,
    /// Maximum results returned (defaults to 200 when 0).
    pub limit: usize,
}

/// Ranked search result returned by [`FileIndex::search`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexHit {
    /// Entry ID.
    pub id: u64,
    /// Reconstructed full path on disk.
    pub full_path: PathBuf,
    /// Base filename.
    pub name: String,
    /// True if directory.
    pub is_dir: bool,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Last modification timestamp (epoch ms).
    pub modified_ms: Option<i64>,
    /// Relevance score (higher is better).
    pub score: u32,
}

/// Diagnostics returned after building or incrementally refreshing a [`FileIndex`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexBuildStats {
    /// Backend actually executed.
    pub backend: IndexBackend,
    /// Total indexed entries (files + directories).
    pub entry_count: usize,
    /// Total file bytes observed during scan (when reported by backend).
    pub total_bytes: u64,
    /// Wall-clock build time in microseconds.
    pub elapsed_us: u64,
    /// Permission or fallback note explaining why a fallback backend ran, if any.
    pub fallback_reason: Option<String>,
}

/// Incremental USN journal cursor saved alongside an NTFS index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsnCursor {
    /// Active journal identifier.
    pub journal_id: u64,
    /// Next USN to read from on the next incremental poll.
    pub next_usn: i64,
}

/// In-memory indexed filesystem snapshot supporting instant search and incremental updates.
#[derive(Debug, Clone)]
pub struct FileIndex {
    /// Root path covered by this index.
    pub root: PathBuf,
    /// Backend used to build this index.
    pub backend: IndexBackend,
    /// Optional reason why NTFS USN fell back to native walk.
    pub fallback_reason: Option<String>,
    /// USN cursor when backed by NTFS USN journal.
    pub usn_cursor: Option<UsnCursor>,
    entries: Vec<IndexedEntry>,
    id_to_pos: HashMap<u64, usize>,
    total_bytes: u64,
    last_build_us: u64,
}

impl FileIndex {
    /// Builds an index for `root`, preferring NTFS USN/MFT on Windows when accessible
    /// and falling back gracefully to parallel native directory walking without admin rights.
    #[must_use]
    pub fn build(root: &Path) -> Self {
        Self::build_with_options(root, true, &|| false)
    }

    /// Builds an index with explicit NTFS preference and cooperative cancellation.
    #[must_use]
    pub fn build_with_options(
        root: &Path,
        prefer_ntfs: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Self {
        let start = Instant::now();
        #[cfg(windows)]
        let mut fallback_reason = None;
        #[cfg(not(windows))]
        let fallback_reason: Option<String> = None;

        #[cfg(windows)]
        if prefer_ntfs && is_volume_root(root) {
            match crate::win::build_ntfs_index(root, cancelled) {
                Ok((entries, cursor, total_bytes)) => {
                    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
                    return Self::from_entries(
                        root.to_path_buf(),
                        IndexBackend::NtfsUsn,
                        None,
                        cursor,
                        entries,
                        total_bytes,
                        elapsed_us,
                    );
                }
                Err(reason) => {
                    fallback_reason = Some(reason);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = prefer_ntfs;

        let (entries, total_bytes) = build_native_walk(root, cancelled);
        let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        Self::from_entries(
            root.to_path_buf(),
            IndexBackend::NativeWalk,
            fallback_reason,
            None,
            entries,
            total_bytes,
            elapsed_us,
        )
    }

    fn from_entries(
        root: PathBuf,
        backend: IndexBackend,
        fallback_reason: Option<String>,
        usn_cursor: Option<UsnCursor>,
        entries: Vec<IndexedEntry>,
        total_bytes: u64,
        last_build_us: u64,
    ) -> Self {
        let mut id_to_pos = HashMap::with_capacity(entries.len());
        for (idx, e) in entries.iter().enumerate() {
            id_to_pos.insert(e.id, idx);
        }
        Self {
            root,
            backend,
            fallback_reason,
            usn_cursor,
            entries,
            id_to_pos,
            total_bytes,
            last_build_us,
        }
    }

    /// Returns build diagnostics for this index.
    #[must_use]
    pub fn stats(&self) -> IndexBuildStats {
        IndexBuildStats {
            backend: self.backend,
            entry_count: self.entries.len(),
            total_bytes: self.total_bytes,
            elapsed_us: self.last_build_us,
            fallback_reason: self.fallback_reason.clone(),
        }
    }

    /// Returns all indexed entries (read-only slice for storage analysis & treemap engines).
    #[must_use]
    pub fn entries(&self) -> &[IndexedEntry] {
        &self.entries
    }

    /// Total number of indexed entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no entries are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Reconstructs the full path for `entry` by walking parent links (cycle-safe).
    #[must_use]
    pub fn full_path_of(&self, entry: &IndexedEntry) -> PathBuf {
        let mut parts: Vec<&str> = Vec::with_capacity(8);
        parts.push(entry.name.as_str());
        let mut parent = entry.parent_id;
        let mut depth = 0usize;
        while parent != 0 && depth < 128 {
            let Some(&pos) = self.id_to_pos.get(&parent) else {
                break;
            };
            let p_entry = &self.entries[pos];
            parts.push(p_entry.name.as_str());
            parent = p_entry.parent_id;
            depth += 1;
        }
        let mut out = self.root.clone();
        for part in parts.into_iter().rev() {
            out.push(part);
        }
        out
    }

    /// Performs instant ranked substring & filter search across all indexed entries.
    #[must_use]
    pub fn search(&self, query: &IndexQuery) -> Vec<IndexHit> {
        let needle = query.text.trim().to_lowercase();
        let finder = (!needle.is_empty()).then(|| memmem::Finder::new(needle.as_bytes()));
        let limit = if query.limit == 0 {
            200
        } else {
            query.limit.min(5_000)
        };

        let mut hits: Vec<IndexHit> = self
            .entries
            .par_iter()
            .filter_map(|e| {
                if let Some(only_dirs) = query.only_dirs
                    && e.is_dir != only_dirs
                {
                    return None;
                }
                if let Some(ref ext) = query.extension
                    && e.extension != *ext
                {
                    return None;
                }
                if let Some(min_sz) = query.min_size
                    && e.size_bytes < min_sz
                {
                    return None;
                }
                if let Some(max_sz) = query.max_size
                    && e.size_bytes > max_sz
                {
                    return None;
                }
                let score = if let Some(ref f) = finder {
                    let pos = f.find(e.name_lower.as_bytes())?;
                    if e.name_lower == needle {
                        1000
                    } else if pos == 0 {
                        500u32.saturating_sub(
                            u32::try_from(e.name_lower.len()).unwrap_or(100).min(200),
                        )
                    } else {
                        200u32.saturating_sub(u32::try_from(pos).unwrap_or(100).min(150))
                    }
                } else {
                    100
                };
                Some(IndexHit {
                    id: e.id,
                    full_path: self.full_path_of(e),
                    name: e.name.clone(),
                    is_dir: e.is_dir,
                    size_bytes: e.size_bytes,
                    modified_ms: e.modified_ms,
                    score,
                })
            })
            .collect();

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        hits.truncate(limit);
        hits
    }

    /// Applies an incremental USN journal update when supported, returning number of records processed.
    ///
    /// Falls back cleanly to returning `Ok(0)` if this index was not built from NTFS USN.
    pub fn refresh_incremental(&mut self) -> Result<usize, String> {
        #[cfg(windows)]
        {
            if let Some(cursor) = self.usn_cursor {
                let (new_cursor, records) = crate::win::read_usn_since(&self.root, cursor)?;
                let count = records.len();
                self.apply_usn_records(&records);
                self.usn_cursor = Some(new_cursor);
                return Ok(count);
            }
        }
        Ok(0)
    }

    /// Applies parsed USN records in place (used by incremental refresh and unit tests).
    pub fn apply_usn_records(&mut self, records: &[crate::usn::UsnRecord]) {
        for rec in records {
            let id = rec.file_id();
            if rec.reason & crate::usn::REASON_FILE_DELETE != 0 {
                if let Some(pos) = self.id_to_pos.remove(&id) {
                    let removed = self.entries.swap_remove(pos);
                    self.total_bytes = self.total_bytes.saturating_sub(removed.size_bytes);
                    if let Some(moved) = self.entries.get(pos) {
                        self.id_to_pos.insert(moved.id, pos);
                    }
                }
                continue;
            }
            let ext = ext_lower(&rec.name, rec.is_dir());
            let entry = IndexedEntry {
                id,
                parent_id: rec.parent_id(),
                name_lower: rec.name.to_lowercase(),
                name: rec.name.clone(),
                is_dir: rec.is_dir(),
                size_bytes: 0,
                modified_ms: None,
                extension: ext,
            };
            if let Some(&pos) = self.id_to_pos.get(&id) {
                let old_size = self.entries[pos].size_bytes;
                let mut updated = entry;
                updated.size_bytes = old_size;
                self.entries[pos] = updated;
            } else {
                let pos = self.entries.len();
                self.entries.push(entry);
                self.id_to_pos.insert(id, pos);
            }
        }
    }
}

#[cfg(windows)]
fn is_volume_root(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn ext_lower(name: &str, is_dir: bool) -> String {
    if is_dir {
        return String::new();
    }
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// Fast parallel directory walk using `drivequilt_native_ops::list_dir` (`FindFirstFileExW` on Windows).
fn build_native_walk(root: &Path, cancelled: &dyn Fn() -> bool) -> (Vec<IndexedEntry>, u64) {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut next_id = 1u64;
    let mut queue: Vec<(PathBuf, u64)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, parent_id)) = queue.pop() {
        if cancelled() {
            break;
        }
        let mut children = Vec::new();
        let res = list_dir(&dir, 1024, cancelled, &mut |mut batch| {
            children.append(&mut batch);
        });
        if res.is_err() {
            // Gracefully skip unreadable/access-denied directories without aborting index.
            continue;
        }
        for child in children {
            let id = next_id;
            next_id += 1;
            let is_dir = matches!(child.kind, NativeEntryKind::Directory) && !child.is_reparse;
            if is_dir {
                queue.push((dir.join(&child.name), id));
            } else {
                total_bytes = total_bytes.saturating_add(child.size_bytes);
            }
            let extension = ext_lower(&child.name, is_dir);
            entries.push(IndexedEntry {
                id,
                parent_id,
                name_lower: child.name.to_lowercase(),
                name: child.name,
                is_dir,
                size_bytes: child.size_bytes,
                modified_ms: child.modified_ms,
                extension,
            });
        }
    }
    (entries, total_bytes)
}

/// Lightweight folder visit history ring buffer (inspired by Glint `history.rs`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FolderHistoryEntry {
    /// Path visited.
    pub path: String,
    /// Visit count.
    pub visits: u64,
    /// Last visited Unix epoch milliseconds.
    pub last_visited_ms: i64,
}

/// Tracks recently visited folders in bounded MRU order.
#[derive(Debug, Clone, Default)]
pub struct FolderHistory {
    max_entries: usize,
    items: VecDeque<FolderHistoryEntry>,
}

impl FolderHistory {
    /// Creates a new bounded folder history tracker.
    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.clamp(16, 1000),
            items: VecDeque::new(),
        }
    }

    /// Records a visit to `path`.
    pub fn record(&mut self, path: impl Into<String>) {
        let path = path.into();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        if let Some(pos) = self.items.iter().position(|e| e.path == path) {
            let mut item = self.items.remove(pos).unwrap_or(FolderHistoryEntry {
                path,
                visits: 0,
                last_visited_ms: now,
            });
            item.visits = item.visits.saturating_add(1);
            item.last_visited_ms = now;
            self.items.push_front(item);
        } else {
            if self.items.len() >= self.max_entries {
                let _ = self.items.pop_back();
            }
            self.items.push_front(FolderHistoryEntry {
                path,
                visits: 1,
                last_visited_ms: now,
            });
        }
    }

    /// Returns recent folder visits (most recent first).
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<FolderHistoryEntry> {
        self.items.iter().take(limit).cloned().collect()
    }
}
