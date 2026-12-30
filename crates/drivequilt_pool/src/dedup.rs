//! Spacedrive-inspired 3-stage duplicate finder (`ZERO` auto-delete!).
//!
//! Stages:
//! 1. **Size grouping (zero network I/O):** Query indexed regular non-trashed files
//!    with `size_bytes > 0` grouped by `size_bytes HAVING COUNT(*) >= 2`.
//! 2. **Fast `blake3-partial` fingerprint:** For files `<= 192 KiB`, stream the full
//!    file once with `BLAKE3` (reused in Stage 3). For larger files, hash
//!    `size_le_u64 || first_64KiB || middle_64KiB || last_64KiB` using bounded range reads
//!    (or a single streaming pass if a provider lacks `range_read`).
//! 3. **Full streaming `BLAKE3` confirmation:** Confirm true duplicates using
//!    `StorageProvider::read_stream` with bounded memory (never loading whole files
//!    into RAM).
//!
//! **Safety invariant:** This module never deletes, moves, or modifies any file.

use std::collections::BTreeMap;
use std::future::poll_fn;

use drivequilt_core::{ProviderId, ProviderPath};
use drivequilt_metadata::MetadataDb;
use drivequilt_storage::{StorageProvider, StorageRegistry};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::{PoolError, PoolResult};
use crate::store::db_err;

/// Window size read at head, middle, and tail for Stage 2 partial fingerprinting (`64 KiB`).
pub const PARTIAL_WINDOW_BYTES: u64 = 64 * 1024;
/// Threshold (`3 * 64 KiB = 192 KiB`) at or below which Stage 2 hashes the full file.
pub const FULL_PARTIAL_THRESHOLD_BYTES: u64 = PARTIAL_WINDOW_BYTES * 3;

/// Indexed file candidate returned by Stage 1 size grouping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateCandidate {
    /// Database row ID (`entries.id`).
    pub entry_id: i64,
    /// Owning internal account ID (`accounts.id`).
    pub account_id: String,
    /// Provider slug label (`accounts.label`).
    pub account_label: String,
    /// Normalized provider-relative path (leading `/`).
    pub logical_path: String,
    /// Display filename.
    pub name: String,
    /// Exact non-zero file size in bytes.
    pub size_bytes: u64,
}

/// Group of indexed files sharing the same exact non-zero byte size (Stage 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeCandidateGroup {
    /// Shared byte size.
    pub size_bytes: u64,
    /// Entries with this exact size (`len() >= 2`).
    pub entries: Vec<DuplicateCandidate>,
}

/// Confirmed true duplicate group matching size, partial hash, and full streaming `BLAKE3`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateGroup {
    /// Verified lowercase hex full `BLAKE3` digest.
    pub blake3_hex: String,
    /// Exact size of each duplicate copy in bytes.
    pub size_bytes: u64,
    /// Reclaimable bytes if all copies except one were removed (`(len - 1) * size_bytes`).
    pub reclaimable_bytes: u64,
    /// Matching duplicate entries (`len() >= 2`).
    pub entries: Vec<DuplicateCandidate>,
}

/// Diagnostic record for a candidate that could not be hashed (e.g., offline account).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedDuplicateEntry {
    /// Candidate that was skipped.
    pub entry: DuplicateCandidate,
    /// Reason it could not be read or verified.
    pub reason: String,
}

/// Report produced by the 3-stage duplicate finder (read-only — zero deletions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateReport {
    /// Number of distinct non-zero size groups discovered in Stage 1.
    pub size_candidate_groups: usize,
    /// Number of `(size, blake3-partial)` groups surviving Stage 2.
    pub partial_candidate_groups: usize,
    /// Confirmed true duplicate groups surviving Stage 3 full streaming `BLAKE3`.
    pub confirmed_groups: Vec<DuplicateGroup>,
    /// Upper-bound reclaimable bytes inferred strictly from Stage 1 size collisions.
    pub upper_bound_reclaimable_bytes: u64,
    /// Confirmed reclaimable bytes across verified Stage 3 duplicates.
    pub confirmed_reclaimable_bytes: u64,
    /// Entries skipped due to offline/unregistered providers or read errors.
    pub skipped_entries: Vec<SkippedDuplicateEntry>,
    /// Explicit safety reminder.
    pub safety_note: String,
}

/// Stage 1 only (zero network I/O): queries `entries` for non-trashed regular files
/// sharing an exact non-zero `size_bytes` (`HAVING COUNT(*) >= 2`).
pub async fn find_size_candidates(db: &MetadataDb) -> PoolResult<Vec<SizeCandidateGroup>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.account_id, a.label, e.logical_path, e.name, e.size_bytes
                 FROM entries e
                 JOIN accounts a ON a.id = e.account_id
                 WHERE e.entry_kind = 'file'
                   AND e.is_trashed = 0
                   AND e.size_bytes > 0
                   AND e.size_bytes IN (
                       SELECT size_bytes FROM entries
                       WHERE entry_kind = 'file' AND is_trashed = 0 AND size_bytes > 0
                       GROUP BY size_bytes
                       HAVING COUNT(*) >= 2
                   )
                 ORDER BY e.size_bytes DESC, a.label ASC, e.logical_path ASC",
            )
            .map_err(|e| db_err(&e))?;

        let mut grouped: BTreeMap<u64, Vec<DuplicateCandidate>> = BTreeMap::new();
        let rows = stmt
            .query_map([], |row| {
                let size_i64: i64 = row.get(5)?;
                Ok(DuplicateCandidate {
                    entry_id: row.get(0)?,
                    account_id: row.get(1)?,
                    account_label: row.get(2)?,
                    logical_path: row.get(3)?,
                    name: row.get(4)?,
                    size_bytes: u64::try_from(size_i64.max(0)).unwrap_or(0),
                })
            })
            .map_err(|e| db_err(&e))?;

        for row in rows {
            let entry = row.map_err(|e| db_err(&e))?;
            grouped.entry(entry.size_bytes).or_default().push(entry);
        }

        let mut groups: Vec<SizeCandidateGroup> = grouped
            .into_iter()
            .filter(|(_, entries)| entries.len() >= 2)
            .map(|(size_bytes, entries)| SizeCandidateGroup {
                size_bytes,
                entries,
            })
            .collect();
        groups.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
        Ok(groups)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Runs the full 3-stage duplicate finder across indexed files backed by `registry`.
///
/// Never deletes, renames, or modifies any file on any storage provider.
pub async fn find_duplicates(
    db: &MetadataDb,
    registry: &StorageRegistry,
    cancel: &CancellationToken,
) -> PoolResult<DuplicateReport> {
    let size_groups = find_size_candidates(db).await?;
    let size_candidate_groups = size_groups.len();
    let upper_bound_reclaimable_bytes = size_groups.iter().fold(0u64, |acc, g| {
        let extra = u64::try_from(g.entries.len().saturating_sub(1)).unwrap_or(0);
        acc.saturating_add(extra.saturating_mul(g.size_bytes))
    });

    let mut partial_candidate_groups: usize = 0;
    let mut confirmed_groups: Vec<DuplicateGroup> = Vec::new();
    let mut skipped_entries: Vec<SkippedDuplicateEntry> = Vec::new();

    for size_group in size_groups {
        ensure_not_cancelled(cancel)?;
        let stage2 = run_stage2_partial(
            registry,
            size_group.size_bytes,
            size_group.entries,
            cancel,
            &mut skipped_entries,
        )
        .await?;

        for (_partial_hex, items) in stage2 {
            if items.len() < 2 {
                continue;
            }
            partial_candidate_groups = partial_candidate_groups.saturating_add(1);
            let stage3 = run_stage3_full(registry, items, cancel, &mut skipped_entries).await?;
            for (blake3_hex, entries) in stage3 {
                if entries.len() < 2 {
                    continue;
                }
                let extra = u64::try_from(entries.len().saturating_sub(1)).unwrap_or(0);
                let reclaimable_bytes = extra.saturating_mul(size_group.size_bytes);
                confirmed_groups.push(DuplicateGroup {
                    blake3_hex,
                    size_bytes: size_group.size_bytes,
                    reclaimable_bytes,
                    entries,
                });
            }
        }
    }

    confirmed_groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.blake3_hex.cmp(&b.blake3_hex))
    });

    let confirmed_reclaimable_bytes = confirmed_groups
        .iter()
        .fold(0u64, |acc, g| acc.saturating_add(g.reclaimable_bytes));

    Ok(DuplicateReport {
        size_candidate_groups,
        partial_candidate_groups,
        confirmed_groups,
        upper_bound_reclaimable_bytes,
        confirmed_reclaimable_bytes,
        skipped_entries,
        safety_note:
            "Read-only duplicate report: DriveQuilt never deletes duplicates automatically."
                .to_owned(),
    })
}

/// Computes the Stage 2 fingerprint for a file:
/// - For `size_bytes <= 192 KiB`: returns `(hex, true)` where `true` means full-file `BLAKE3`.
/// - For `size_bytes > 192 KiB` with `range_read`: hashes
///   `size_le_u64 || first_64KiB || middle_64KiB || last_64KiB` and returns `(hex, false)`.
/// - For `size_bytes > 192 KiB` without `range_read`: streams the full file once and returns
///   `(hex, true)` so Stage 3 does not need to re-read it.
pub async fn compute_partial_blake3(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    size_bytes: u64,
    cancel: &CancellationToken,
) -> PoolResult<(String, bool)> {
    ensure_not_cancelled(cancel)?;
    let caps = provider.capabilities();
    if size_bytes <= FULL_PARTIAL_THRESHOLD_BYTES || !caps.range_read {
        let hex = compute_full_blake3_stream(provider, path, cancel).await?;
        return Ok((hex, true));
    }

    let mut hasher = blake3::Hasher::new();
    hasher.update(&size_bytes.to_le_bytes());

    let head = provider.read_range(path, 0..PARTIAL_WINDOW_BYTES).await?;
    hasher.update(&head);
    ensure_not_cancelled(cancel)?;

    let mid_start = (size_bytes - PARTIAL_WINDOW_BYTES) / 2;
    let mid_end = mid_start
        .saturating_add(PARTIAL_WINDOW_BYTES)
        .min(size_bytes);
    let middle = provider.read_range(path, mid_start..mid_end).await?;
    hasher.update(&middle);
    ensure_not_cancelled(cancel)?;

    let tail_start = size_bytes.saturating_sub(PARTIAL_WINDOW_BYTES);
    let tail = provider.read_range(path, tail_start..size_bytes).await?;
    hasher.update(&tail);

    Ok((hasher.finalize().to_hex().to_string(), false))
}

/// Computes the full `BLAKE3` digest via [`StorageProvider::read_stream`] with bounded
/// chunk memory (never buffers the entire file in RAM).
pub async fn compute_full_blake3_stream(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    cancel: &CancellationToken,
) -> PoolResult<String> {
    ensure_not_cancelled(cancel)?;
    let mut stream = provider.read_stream(path, None).await?;
    let mut hasher = blake3::Hasher::new();

    loop {
        let next_item = tokio::select! {
            () = cancel.cancelled() => return Err(PoolError::Cancelled),
            item = poll_fn(|cx| stream.as_mut().poll_next(cx)) => item,
        };
        let Some(chunk_res) = next_item else {
            break;
        };
        let chunk = chunk_res?;
        hasher.update(&chunk);
    }

    Ok(hasher.finalize().to_hex().to_string())
}

struct PartialHashedEntry {
    entry: DuplicateCandidate,
    already_full_hash: Option<String>,
}

async fn run_stage2_partial(
    registry: &StorageRegistry,
    size_bytes: u64,
    entries: Vec<DuplicateCandidate>,
    cancel: &CancellationToken,
    skipped: &mut Vec<SkippedDuplicateEntry>,
) -> PoolResult<BTreeMap<String, Vec<PartialHashedEntry>>> {
    let mut partial_groups: BTreeMap<String, Vec<PartialHashedEntry>> = BTreeMap::new();

    for entry in entries {
        ensure_not_cancelled(cancel)?;
        let (provider, rel_path) = match resolve_candidate(registry, &entry) {
            Ok(pair) => pair,
            Err(reason) => {
                skipped.push(SkippedDuplicateEntry { entry, reason });
                continue;
            }
        };

        match compute_partial_blake3(provider.as_ref(), &rel_path, size_bytes, cancel).await {
            Ok((hex, is_full)) => {
                let already_full_hash = is_full.then(|| hex.clone());
                partial_groups
                    .entry(hex)
                    .or_default()
                    .push(PartialHashedEntry {
                        entry,
                        already_full_hash,
                    });
            }
            Err(PoolError::Cancelled) => return Err(PoolError::Cancelled),
            Err(err) => {
                skipped.push(SkippedDuplicateEntry {
                    entry,
                    reason: format!("stage 2 partial hash failed: {err}"),
                });
            }
        }
    }

    Ok(partial_groups)
}

async fn run_stage3_full(
    registry: &StorageRegistry,
    items: Vec<PartialHashedEntry>,
    cancel: &CancellationToken,
    skipped: &mut Vec<SkippedDuplicateEntry>,
) -> PoolResult<BTreeMap<String, Vec<DuplicateCandidate>>> {
    let mut confirmed: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();

    for item in items {
        ensure_not_cancelled(cancel)?;
        if let Some(full_hex) = item.already_full_hash {
            confirmed.entry(full_hex).or_default().push(item.entry);
            continue;
        }
        let (provider, rel_path) = match resolve_candidate(registry, &item.entry) {
            Ok(pair) => pair,
            Err(reason) => {
                skipped.push(SkippedDuplicateEntry {
                    entry: item.entry,
                    reason,
                });
                continue;
            }
        };

        match compute_full_blake3_stream(provider.as_ref(), &rel_path, cancel).await {
            Ok(full_hex) => {
                confirmed.entry(full_hex).or_default().push(item.entry);
            }
            Err(PoolError::Cancelled) => return Err(PoolError::Cancelled),
            Err(err) => {
                skipped.push(SkippedDuplicateEntry {
                    entry: item.entry,
                    reason: format!("stage 3 full blake3 failed: {err}"),
                });
            }
        }
    }

    Ok(confirmed)
}

fn resolve_candidate(
    registry: &StorageRegistry,
    entry: &DuplicateCandidate,
) -> Result<(std::sync::Arc<dyn StorageProvider>, ProviderPath), String> {
    let pid = ProviderId::new(&entry.account_label).map_err(|e| e.to_string())?;
    let trimmed = entry.logical_path.trim_start_matches('/');
    let rel_path = ProviderPath::parse(trimmed).map_err(|e| e.to_string())?;
    let provider = registry.get(&pid).map_err(|e| e.to_string())?;
    Ok((provider, rel_path))
}

fn ensure_not_cancelled(cancel: &CancellationToken) -> PoolResult<()> {
    if cancel.is_cancelled() {
        Err(PoolError::Cancelled)
    } else {
        Ok(())
    }
}
