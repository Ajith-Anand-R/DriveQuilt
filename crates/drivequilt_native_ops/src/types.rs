//! Shared safe types for native file operations.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Raw file attribute bits mirrored from Win32 `FILE_ATTRIBUTE_*` constants for portable code.
pub mod attrs {
    /// Entry is read-only.
    pub const READONLY: u32 = 0x0001;
    /// Entry is hidden.
    pub const HIDDEN: u32 = 0x0002;
    /// Entry is a system file or folder.
    pub const SYSTEM: u32 = 0x0004;
    /// Entry is a directory.
    pub const DIRECTORY: u32 = 0x0010;
    /// Entry is a reparse point (symlink, junction, or cloud placeholder).
    pub const REPARSE_POINT: u32 = 0x0400;
    /// Entry is NTFS-compressed.
    pub const COMPRESSED: u32 = 0x0800;
    /// Entry is offline / cloud-only.
    pub const OFFLINE: u32 = 0x1000;
    /// Entry is a sparse file.
    pub const SPARSE: u32 = 0x0200;
    /// Cloud Files recall-on-open placeholder.
    pub const RECALL_ON_OPEN: u32 = 0x0004_0000;
    /// Cloud Files recall-on-data-access placeholder.
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
}

/// Entry kind returned by fast native directory enumeration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeEntryKind {
    /// Regular file.
    File,
    /// Directory.
    Directory,
    /// Symbolic link, junction, or other reparse point.
    Symlink,
}

/// Lightweight metadata entry produced by [`crate::list_dir`] and [`crate::stat_entry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeEntry {
    /// Base filename (never contains separators).
    pub name: String,
    /// Kind of entry.
    pub kind: NativeEntryKind,
    /// Logical byte size (0 for directories unless known).
    pub size_bytes: u64,
    /// Last modification timestamp in milliseconds since Unix epoch.
    pub modified_ms: Option<i64>,
    /// Creation timestamp in milliseconds since Unix epoch.
    pub created_ms: Option<i64>,
    /// OS file attribute flags (using [`attrs`] bitmask constants on Windows).
    pub attributes: u32,
    /// True when the entry is a reparse point (symlink or junction).
    pub is_reparse: bool,
    /// True when the entry is an online-only cloud placeholder.
    pub is_cloud_placeholder: bool,
}

impl NativeEntry {
    /// Returns `true` when this entry is a real directory (not a symlink/junction).
    #[must_use]
    pub const fn is_real_dir(&self) -> bool {
        matches!(self.kind, NativeEntryKind::Directory) && !self.is_reparse
    }

    /// Returns `true` when this entry is hidden.
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        self.attributes & attrs::HIDDEN != 0
    }
}

/// Conflict resolution strategy for existing destination paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// Abort or return [`crate::NativeOpError::AlreadyExists`].
    #[default]
    Fail,
    /// Keep existing destination untouched and skip source item.
    Skip,
    /// Copy to a sibling temp file first and atomically swap into place.
    Replace,
    /// Keep both files by appending ` (2)`, ` (3)`, ... before the extension.
    KeepBoth,
}

/// Post-copy verification strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerifyMode {
    /// Do not verify after copy.
    Off,
    /// Confirm destination exists with identical size (and modified time when available).
    Quick,
    /// Read destination back from disk and compare full `BLAKE3` digest against source.
    #[default]
    FullBlake3,
}

/// Progress snapshot emitted during batch copy, move, or delete operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpProgress {
    /// Current phase label (e.g., `"scanning"`, `"copying"`, `"verifying"`, `"deleting"`).
    pub phase: &'static str,
    /// Bytes processed so far.
    pub bytes_done: u64,
    /// Total expected bytes (0 when scanning or deleting).
    pub bytes_total: u64,
    /// Items completed so far.
    pub items_done: usize,
    /// Total items planned.
    pub items_total: usize,
    /// Current filename being processed, if any.
    pub current_item: Option<String>,
}

/// Cooperative cancellation, pause, and optional throughput cap shared across worker threads.
#[derive(Debug, Default)]
pub struct OpControl {
    /// Set to `true` to cancel the running operation cooperatively.
    pub cancel: AtomicBool,
    /// Set to `true` to pause the running operation cleanly between chunks/files.
    pub paused: AtomicBool,
    /// Optional speed limit in bytes/sec (0 = unlimited).
    pub speed_limit_bps: AtomicU64,
}

impl OpControl {
    /// Creates a fresh active control handle wrapped in an `Arc`.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Signals cancellation.
    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Returns `true` if cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Sets the paused state.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Returns `true` if currently paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    /// Sets a speed limit in bytes per second (`0` removes the limit).
    pub fn set_speed_limit_bps(&self, bps: u64) {
        self.speed_limit_bps.store(bps, Ordering::Release);
    }

    /// Blocks while paused, returning `false` if cancelled while waiting.
    #[must_use]
    pub fn wait_if_paused(&self) -> bool {
        while self.is_paused() {
            if self.is_cancelled() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !self.is_cancelled()
    }

    /// Applies optional speed throttling based on bytes transferred since `started`.
    pub fn throttle(&self, started: Instant, bytes_done: u64) {
        let limit = self.speed_limit_bps.load(Ordering::Relaxed);
        if limit == 0 {
            return;
        }
        #[allow(clippy::cast_precision_loss)]
        let target = Duration::from_secs_f64(bytes_done as f64 / limit as f64);
        let elapsed = started.elapsed();
        if let Some(remaining) = target.checked_sub(elapsed) {
            let wait = remaining.min(Duration::from_millis(250));
            std::thread::sleep(wait);
        }
    }
}

/// Callback invoked periodically with [`OpProgress`] snapshots.
pub type ProgressFn<'a> = &'a (dyn Fn(OpProgress) + Send + Sync);

/// Options controlling native copy and move operations.
#[derive(Debug, Clone, Copy)]
pub struct CopyOptions {
    /// How to resolve existing destinations.
    pub conflict: ConflictPolicy,
    /// How strictly to verify copied files.
    pub verify: VerifyMode,
    /// Worker thread count (0 = automatic based on CPU count, capped at 8).
    pub threads: usize,
    /// Optional expected `BLAKE3` hex digest for single-file guarded copies.
    pub expected_blake3: Option<[u8; 32]>,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::Fail,
            verify: VerifyMode::FullBlake3,
            threads: 0,
            expected_blake3: None,
        }
    }
}

impl CopyOptions {
    /// Resolves effective worker thread count.
    #[must_use]
    pub fn effective_threads(&self) -> usize {
        if self.threads > 0 {
            self.threads.clamp(1, 16)
        } else {
            std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8))
        }
    }
}

/// Outcome of a single file copy or move operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCopyResult {
    /// Source path.
    pub src: PathBuf,
    /// Final destination path (may differ from requested path under `KeepBoth`).
    pub dst: PathBuf,
    /// Bytes transferred.
    pub bytes: u64,
    /// Optional computed `BLAKE3` hex digest (present when `VerifyMode::FullBlake3` ran).
    pub blake3_hex: Option<String>,
    /// True if skipped because destination existed and policy was `Skip`.
    pub skipped: bool,
    /// True if completed via an instant same-volume rename.
    pub renamed: bool,
}

/// Aggregate summary returned by batch copy or move operations.
#[derive(Debug, Clone, Default)]
pub struct BatchCopyReport {
    /// Successfully copied/moved/renamed items.
    pub succeeded: Vec<FileCopyResult>,
    /// Total bytes transferred (excluding instant renames).
    pub bytes_transferred: u64,
    /// Items skipped due to `ConflictPolicy::Skip`.
    pub skipped: usize,
    /// Items that failed with path and error message.
    pub failures: Vec<(PathBuf, String)>,
    /// Reversible operations `(original_src, final_dst)` recorded for undo.
    pub undo_pairs: Vec<(PathBuf, PathBuf)>,
    /// True if stopped early by cooperative cancellation.
    pub cancelled: bool,
}

/// Aggregate summary returned by parallel permanent delete.
#[derive(Debug, Clone, Default)]
pub struct DeleteReport {
    /// Number of files deleted.
    pub files_deleted: usize,
    /// Number of directories or links deleted.
    pub dirs_deleted: usize,
    /// Items that could not be deleted (path, reason).
    pub failures: Vec<(PathBuf, String)>,
    /// True if stopped early by cooperative cancellation.
    pub cancelled: bool,
}

/// Summary returned by moving items to the OS Recycle Bin.
#[derive(Debug, Clone, Default)]
pub struct RecycleReport {
    /// Items successfully moved to Recycle Bin.
    pub recycled: Vec<PathBuf>,
    /// Items that failed (path, reason).
    pub failures: Vec<(PathBuf, String)>,
}

/// One recoverable item currently stored in the Windows Recycle Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecycleItem {
    /// Path to the `$I` metadata file.
    pub info_path: PathBuf,
    /// Path to the `$R` payload file or directory.
    pub data_path: PathBuf,
    /// Original path prior to recycling.
    pub original_path: PathBuf,
    /// Recorded byte size.
    pub size_bytes: u64,
    /// Deletion timestamp (Unix epoch milliseconds).
    pub deleted_at_ms: Option<i64>,
}

/// Reversible rename pair `(old_path, new_path)` for undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameUndoPair {
    /// Original path before rename.
    pub from: PathBuf,
    /// Path after rename.
    pub to: PathBuf,
}

/// Computes optimal small-file order by interleaving items across destination folders.
///
/// Adapted from MIT-licensed `RustyFiles` `rf-win/src/fastcopy.rs::order`: large files start first to
/// saturate throughput while small files are spread across parent directories to avoid
/// NTFS per-directory lock contention.
#[must_use]
pub fn spread_by_folder<T>(
    items: Vec<T>,
    size_of: impl Fn(&T) -> u64,
    parent_of: impl Fn(&T) -> PathBuf,
) -> Vec<T> {
    use std::collections::{HashMap, VecDeque};
    const BIG_THRESHOLD: u64 = 8 << 20;

    let (mut big, small): (Vec<T>, Vec<T>) = items
        .into_iter()
        .partition(|item| size_of(item) >= BIG_THRESHOLD);
    big.sort_by_key(|item| std::cmp::Reverse(size_of(item)));

    let mut buckets: Vec<VecDeque<T>> = Vec::new();
    let mut index_by_dir: HashMap<PathBuf, usize> = HashMap::new();
    for item in small {
        let dir = parent_of(&item);
        let idx = *index_by_dir.entry(dir).or_insert_with(|| {
            buckets.push(VecDeque::new());
            buckets.len() - 1
        });
        buckets[idx].push_back(item);
    }

    let mut out = big;
    loop {
        let before = out.len();
        for bucket in &mut buckets {
            if let Some(item) = bucket.pop_front() {
                out.push(item);
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}

/// Converts a Windows `FILETIME` (100 ns intervals since 1601-01-01 UTC) to Unix epoch ms.
#[must_use]
pub const fn filetime_to_unix_ms(ft: u64) -> Option<i64> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ft < EPOCH_DIFF_100NS {
        return None;
    }
    #[allow(clippy::cast_possible_wrap)]
    let ms = ((ft - EPOCH_DIFF_100NS) / 10_000) as i64;
    Some(ms)
}

/// Converts `std::time::SystemTime` to Unix epoch milliseconds.
#[must_use]
pub fn system_time_to_unix_ms(t: std::time::SystemTime) -> Option<i64> {
    t.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}

/// Classification of an automatically discovered local or attached OS volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeKind {
    /// Internal fixed disk or SSD partition.
    Fixed,
    /// Removable USB flash drive, SD card, or external portable media.
    Removable,
    /// Mapped network share or remote filesystem.
    Remote,
    /// CD/DVD/BD optical drive.
    Optical,
    /// Memory-backed RAM disk.
    RamDisk,
    /// Unclassified volume type.
    Unknown,
}

/// Metadata for an automatically discovered OS storage volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Filesystem root path (e.g., `C:\`, `/`, `/Volumes/USB`).
    pub root: PathBuf,
    /// User-friendly display label (e.g., `Local Disk (C:)`, `Backup (D:)`).
    pub label: String,
    /// Filesystem format name when available (e.g., `NTFS`, `exFAT`, `FAT32`).
    pub fs_name: Option<String>,
    /// Volume category.
    pub kind: VolumeKind,
    /// Total capacity in bytes when accessible.
    pub total_bytes: Option<u64>,
    /// Free available capacity in bytes when accessible.
    pub free_bytes: Option<u64>,
}

impl VolumeInfo {
    /// Used bytes computed from total minus free when both are known.
    #[must_use]
    pub const fn used_bytes(&self) -> Option<u64> {
        match (self.total_bytes, self.free_bytes) {
            (Some(t), Some(f)) => Some(t.saturating_sub(f)),
            _ => None,
        }
    }
}
