//! Strongly typed metadata records, indexing tiers, and summary models.

use drivequilt_core::{EntryKind, ProviderCapabilities, ProviderHealth};
use serde::{Deserialize, Serialize};

/// Default batch size for transactional metadata upserts (tuned for WAL + FTS5).
pub const DEFAULT_BATCH_SIZE: usize = 1_000;

/// Outstanding journal allocation for one destination account.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PendingTransferAllocation {
    /// Known remaining bytes in queued/running/paused/verifying jobs.
    pub known_bytes: u64,
    /// Active jobs whose total size is not known yet.
    pub unknown_size_jobs: u64,
}

/// Tiered indexing mode inspired by Apache-2.0 Spacedrive's shallow/content/deep scan model.
///
/// Only the concept of tiered scanning is reused; no Spacedrive code is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexMode {
    /// Fast metadata-only scan (names, paths, sizes, timestamps, native IDs).
    #[default]
    Shallow,
    /// Metadata scan plus fast `blake3` partial content-identity fingerprint (or full hash for small files).
    Content,
    /// Reserved for Phase 8 thumbnail/EXIF extraction (currently unsupported).
    Deep,
}

impl IndexMode {
    /// Canonical lowercase database label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shallow => "shallow",
            Self::Content => "content",
            Self::Deep => "deep",
        }
    }
}

/// Persisted non-secret record representing a connected storage account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRecord {
    /// Stable internal account ID (`UUIDv7` or provider-scoped ID).
    pub id: String,
    /// Backend category (`local_fs`, `google_drive`, `webdav`, `alpha_cloud`, `memory`).
    pub provider_kind: String,
    /// User-chosen unique provider slug (`ProviderId`).
    pub label: String,
    /// Human-readable display label.
    pub display_name: String,
    /// Non-secret locator (path, drive ID, or endpoint URL).
    pub root_locator: String,
    /// Optional removable volume identifier.
    pub volume_uuid: Option<String>,
    /// Snapshot of provider capabilities.
    pub capabilities: ProviderCapabilities,
    /// Optional total quota bytes.
    pub quota_total: Option<u64>,
    /// Optional used quota bytes.
    pub quota_used: Option<u64>,
    /// Whether underlying quota is shared across services (e.g., Google Gmail + Photos + Drive).
    pub quota_shared: bool,
    /// Last recorded health state label.
    pub health_state: String,
    /// Routing priority (reserved for Phase 6 pooling).
    pub priority: i64,
    /// Unix epoch ms of last completed sync/index.
    pub last_sync_at: Option<i64>,
    /// Optional non-secret delta cursor.
    pub change_cursor: Option<String>,
    /// Unix epoch ms when first recorded.
    pub created_at: i64,
}

impl AccountRecord {
    /// Converts a [`ProviderHealth`] enum to its normalized database label.
    #[must_use]
    pub const fn health_label(health: &ProviderHealth) -> &'static str {
        match health {
            ProviderHealth::Online => "online",
            ProviderHealth::Offline { .. } => "offline",
            ProviderHealth::NeedsReauth => "needs_reauth",
            ProviderHealth::Degraded { .. } => "degraded",
            ProviderHealth::Unavailable { .. } => "unavailable",
        }
    }
}

/// Persisted file or directory metadata entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryRecord {
    /// Database row ID (`0` before insertion).
    pub id: i64,
    /// Owning account ID (`accounts.id`).
    pub account_id: String,
    /// Immutable provider-native ID when available (e.g., Google Drive `fileId`).
    pub native_id: Option<String>,
    /// Normalized parent key (`"/"` for root children, `"/docs"` for `/docs/a.pdf`).
    pub parent_key: String,
    /// Display filename.
    pub name: String,
    /// Case-folded filename for fast lookups.
    pub name_folded: String,
    /// Provider-relative normalized path starting with `'/'`.
    pub logical_path: String,
    /// Normalized entry kind (`file`, `dir`, `virtual_doc`, `symlink`).
    pub entry_kind: String,
    /// Optional file size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional MIME type guess.
    pub mime_type: Option<String>,
    /// Optional lowercase file extension without leading dot.
    pub extension: Option<String>,
    /// Optional Unix epoch ms modification timestamp.
    pub modified_at: Option<i64>,
    /// Optional checksum algorithm (`blake3`, `blake3-partial`, `sha256`, `md5`, `etag`).
    pub checksum_kind: Option<String>,
    /// Optional lowercase hex checksum value.
    pub checksum_value: Option<String>,
    /// Whether entry is in provider trash.
    pub is_trashed: bool,
    /// Whether entry is shared with/by other users.
    pub is_shared: bool,
    /// Unix epoch ms when indexed.
    pub indexed_at: i64,
}

impl EntryRecord {
    /// Converts a [`EntryKind`] enum to its normalized database label.
    #[must_use]
    pub const fn kind_label(kind: EntryKind) -> &'static str {
        match kind {
            EntryKind::File => "file",
            EntryKind::Directory => "dir",
            EntryKind::VirtualDocument => "virtual_doc",
            EntryKind::Symlink => "symlink",
        }
    }

    /// Extracts a lowercase file extension (without leading dot) if present.
    #[must_use]
    pub fn extract_extension(name: &str) -> Option<String> {
        let dot = name.rfind('.')?;
        if dot == 0 || dot + 1 >= name.len() {
            return None;
        }
        let ext = &name[dot + 1..];
        if ext.len() > 16 || ext.contains('/') || ext.contains('\\') {
            return None;
        }
        Some(ext.to_ascii_lowercase())
    }
}

/// Summary returned after an indexing run completes, cancels, or fails.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexRunSummary {
    /// Run identifier (`UUIDv7`).
    pub run_id: String,
    /// Account label indexed.
    pub account_label: String,
    /// Indexing tier used.
    pub mode: IndexMode,
    /// Terminal state (`completed`, `cancelled`, `failed`).
    pub state: String,
    /// Total entries visited from provider listings.
    pub entries_seen: u64,
    /// Total rows upserted into `SQLite`.
    pub entries_written: u64,
    /// Total bytes accounted for in visited files.
    pub bytes_scanned: u64,
    /// Total stale rows pruned (only non-zero after clean full-account scans).
    pub entries_pruned: u64,
    /// Elapsed wall time in milliseconds.
    pub elapsed_ms: u64,
    /// Optional error message if failed.
    pub error_message: Option<String>,
}

/// Database disk footprint snapshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskUsageSnapshot {
    /// Main database file size in bytes.
    pub db_bytes: u64,
    /// Write-ahead log file size in bytes.
    pub wal_bytes: u64,
    /// Shared-memory index file size in bytes.
    pub shm_bytes: u64,
}

impl DiskUsageSnapshot {
    /// Combined footprint across `.db`, `-wal`, and `-shm`.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.db_bytes
            .saturating_add(self.wal_bytes)
            .saturating_add(self.shm_bytes)
    }
}

/// Aggregate metadata statistics reported by `drivequilt stats`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbStats {
    /// Schema migration version currently applied.
    pub schema_version: i64,
    /// Total connected accounts tracked in metadata DB.
    pub account_count: u64,
    /// Accounts whose last health state is `offline` or `unavailable` or `needs_reauth`.
    pub offline_account_count: u64,
    /// Total indexed rows across all accounts.
    pub total_entries: u64,
    /// Indexed regular files.
    pub file_count: u64,
    /// Indexed directories.
    pub dir_count: u64,
    /// Indexed virtual documents (e.g., Google Docs/Sheets/Slides).
    pub virtual_doc_count: u64,
    /// Entries marked trashed.
    pub trashed_count: u64,
    /// Sum of `size_bytes` for non-trashed indexed files.
    pub total_indexed_bytes: u64,
    /// Count of distinct non-zero file sizes with 2+ entries (zero-network duplicate candidates).
    pub duplicate_size_groups: u64,
    /// On-disk DB/WAL/SHM footprint.
    pub disk_usage: DiskUsageSnapshot,
}

/// Durable transfer operation category persisted in `transfer_jobs.op_kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferOpKind {
    /// Copy file between providers or within one provider.
    Copy,
    /// Non-destructive move: copy -> verify BLAKE3 -> persist digest -> delete source.
    Move,
    /// Upload local OS file into a registered provider.
    Upload,
    /// Download provider file to a local OS path.
    Download,
    /// Replicate an entry across providers (reserved for Phase 6 Protection Mode).
    Replicate,
}

impl TransferOpKind {
    /// Canonical lowercase database label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
            Self::Upload => "upload",
            Self::Download => "download",
            Self::Replicate => "replicate",
        }
    }

    /// Parses a canonical database label back into [`TransferOpKind`].
    #[must_use]
    pub fn from_db(raw: &str) -> Self {
        match raw {
            "move" => Self::Move,
            "upload" => Self::Upload,
            "download" => Self::Download,
            "replicate" => Self::Replicate,
            _ => Self::Copy,
        }
    }
}

/// Lifecycle state persisted in `transfer_jobs.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferJobState {
    /// Waiting to be claimed by a worker (respects `next_retry_at`).
    Queued,
    /// Actively streaming bytes.
    Running,
    /// Bytes written; verifying BLAKE3 integrity digest before finalizing/deleting source.
    Verifying,
    /// Completed and verified.
    Completed,
    /// Explicitly paused by user; will not be claimed until resumed.
    Paused,
    /// Permanently failed after exhausting retries or hitting a non-retryable error.
    Failed,
    /// Explicitly cancelled by user.
    Cancelled,
}

impl TransferJobState {
    /// Canonical lowercase database label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Verifying => "verifying",
            Self::Completed => "completed",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Parses a canonical database label back into [`TransferJobState`].
    #[must_use]
    pub fn from_db(raw: &str) -> Self {
        match raw {
            "running" => Self::Running,
            "verifying" => Self::Verifying,
            "completed" => Self::Completed,
            "paused" => Self::Paused,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Queued,
        }
    }

    /// Returns `true` if the job has reached a terminal state.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Persisted row inside the `transfer_jobs` durable journal table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferJobRecord {
    /// Unique job identifier (`UUIDv7`).
    pub id: String,
    /// Transfer operation kind.
    pub op_kind: TransferOpKind,
    /// Current lifecycle state.
    pub state: TransferJobState,
    /// Source provider slug (or `None` for local OS uploads).
    pub src_account_id: Option<String>,
    /// Source virtual path or local OS path.
    pub src_locator: String,
    /// Destination provider slug (or `None` for local OS downloads).
    pub dst_account_id: Option<String>,
    /// Destination virtual path or local OS path.
    pub dst_locator: String,
    /// Total source size in bytes when known.
    pub total_bytes: Option<u64>,
    /// Bytes transferred so far.
    pub transferred_bytes: u64,
    /// Optional non-secret resumable session identifier / opaque token.
    pub resume_token: Option<String>,
    /// Verified BLAKE3 digest persisted before deleting move source.
    pub expected_hash: Option<String>,
    /// Last sanitized failure description.
    pub error_message: Option<String>,
    /// Number of retry attempts consumed.
    pub retry_count: u32,
    /// Earliest Unix epoch ms when a queued retry may be claimed.
    pub next_retry_at: Option<i64>,
    /// Optional non-secret metadata/policy tag (e.g., `overwrite=fail`).
    pub routing_reason: Option<String>,
    /// Unix epoch ms when enqueued.
    pub created_at: i64,
    /// Unix epoch ms when last updated.
    pub updated_at: i64,
}
