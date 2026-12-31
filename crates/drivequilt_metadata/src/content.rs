//! Persistent, explicitly verified content identities and offline copy lookup.
//!
//! Lookup reads SQLite only. Verification is a separate, cancellable streaming
//! operation; historical metadata hashes are never silently promoted to proofs.

use drivequilt_core::{EntryKind, EntryMetadata, ProviderPath};
use drivequilt_storage::StorageProvider;
use futures::StreamExt;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::db::map_entry_row;
use crate::migrations::unix_epoch_ms;
use crate::{EntryRecord, MetadataDb, MetadataError, MetadataResult};

const FILE_SELECT: &str = "SELECT e.id, e.account_id, e.native_id, e.parent_key,
    e.name, e.name_folded, e.logical_path, e.entry_kind, e.size_bytes, e.mime_type,
    e.extension, e.modified_at, e.checksum_kind, e.checksum_value, e.is_trashed,
    e.is_shared, e.indexed_at, a.label, a.provider_kind, a.health_state,
    v.content_id, v.verified_at, ci.digest, v.provider_version,
    pc.entry_id IS NOT NULL, pc.note
    FROM entries e JOIN accounts a ON a.id = e.account_id
    LEFT JOIN entry_content v ON v.entry_id = e.id
    LEFT JOIN content_identities ci ON ci.id = v.content_id
    LEFT JOIN protected_copies pc ON pc.entry_id = e.id";

/// Indexed physical file and its previously verified content identity, if any.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedFile {
    /// Indexed metadata snapshot; it is not a live provider stat.
    pub entry: EntryRecord,
    /// Provider/account slug used to address the physical location.
    pub account_label: String,
    /// Provider category.
    pub provider_kind: String,
    /// Last recorded account health, not a fresh connectivity check.
    pub health_state: String,
    /// Shared logical identity for a completely verified byte stream.
    pub content_id: Option<i64>,
    /// Time of explicit successful verification (Unix epoch milliseconds).
    pub verified_at: Option<i64>,
    /// Full BLAKE3 digest from explicit verification, never a partial fingerprint.
    pub blake3_hex: Option<String>,
    /// Provider `ETag` observed during verification, if available.
    pub provider_version: Option<String>,
    /// Whether this physical copy is explicitly protected as a backup.
    pub is_protected: bool,
    /// Optional user note explaining the backup protection.
    pub protected_note: Option<String>,
}

/// A physical location shown in a cached copy lookup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentCopy {
    /// Stable indexed row identifier (use this to disambiguate duplicate names).
    pub entry_id: i64,
    /// Physical account slug.
    pub account_label: String,
    /// Normalized provider-relative path.
    pub logical_path: String,
    /// Display filename.
    pub name: String,
    /// Last recorded account health; offline locations remain queryable.
    pub health_state: String,
    /// Metadata index timestamp (Unix epoch milliseconds).
    pub indexed_at: i64,
    /// Last explicit verification timestamp, if this file was verified.
    pub verified_at: Option<i64>,
    /// Whether this copy is explicitly protected as a backup.
    pub is_protected: bool,
}

impl From<IndexedFile> for ContentCopy {
    fn from(file: IndexedFile) -> Self {
        Self {
            entry_id: file.entry.id,
            account_label: file.account_label,
            logical_path: file.entry.logical_path,
            name: file.entry.name,
            health_state: file.health_state,
            indexed_at: file.entry.indexed_at,
            verified_at: file.verified_at,
            is_protected: file.is_protected,
        }
    }
}

/// One physical file copy belonging to a verified duplicate group.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedDuplicateMember {
    /// Stable SQLite entry row ID.
    pub entry_id: i64,
    /// Owning storage account slug.
    pub account_label: String,
    /// Provider kind (`local_fs`, `google_drive`, `webdav`, etc.).
    pub provider_kind: String,
    /// Normalized provider-relative path.
    pub logical_path: String,
    /// Display filename.
    pub name: String,
    /// Last recorded account health state.
    pub health_state: String,
    /// Explicit verification timestamp (Unix epoch ms).
    pub verified_at: i64,
    /// Last index timestamp (Unix epoch ms).
    pub indexed_at: i64,
    /// Optional provider `ETag` captured at verification time.
    pub provider_version: Option<String>,
    /// Explicit backup protection flag.
    pub is_protected: bool,
    /// Optional user backup protection note.
    pub protected_note: Option<String>,
}

/// A group of 2+ non-trashed files sharing an explicitly verified BLAKE3 content identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedDuplicateGroup {
    /// Logical content identity row ID.
    pub content_id: i64,
    /// Verified full lowercase BLAKE3 digest.
    pub blake3_hex: String,
    /// Byte size of one copy.
    pub size_bytes: u64,
    /// Logical bytes occupied across all copies (`size_bytes * members.len()`).
    pub total_occupied_bytes: u64,
    /// Bytes safely reclaimable while keeping at least one copy and all protected backups.
    pub reclaimable_bytes: u64,
    /// All non-trashed physical copies referencing this content identity.
    pub members: Vec<VerifiedDuplicateMember>,
}

/// Paginated summary of verified duplicate groups across the global index.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifiedDuplicateSummary {
    /// Total number of verified duplicate groups (`COUNT(*) >= 2`) across the index.
    pub group_count: u64,
    /// Total number of protected backup copies within verified duplicate groups.
    pub protected_copy_count: u64,
    /// Total logical bytes occupied by all copies in all verified duplicate groups.
    pub total_occupied_bytes: u64,
    /// Total bytes safely reclaimable (never counting protected backups or the final copy).
    pub total_reclaimable_bytes: u64,
    /// Current page of duplicate groups ordered by reclaimable bytes descending.
    pub groups: Vec<VerifiedDuplicateGroup>,
    /// True when more groups exist beyond this page.
    pub has_more: bool,
}

/// Outcome of registering a completed, BLAKE3-verified transfer in SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifiedTransferRegistration {
    /// Entry metadata and its verified BLAKE3 content identity were persisted atomically.
    Registered {
        /// Stable SQLite row ID of the destination entry.
        entry_id: i64,
    },
    /// The destination account is not present in the local index yet; registration was skipped.
    AccountNotIndexed,
}

pub(crate) struct VerifiedTransferEntry {
    account_label: String,
    meta: EntryMetadata,
    digest: String,
    verified_at: i64,
}

pub(crate) struct RemovedIndexedFile {
    account_label: String,
    logical_path: String,
    native_id: Option<String>,
}

/// Bounded cached results; known copies and unverified size candidates are separate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCopies {
    /// Selected indexed file.
    pub selected: IndexedFile,
    /// Other indexed locations with the same explicitly verified content identity.
    /// Locations may be aliases, not independent physical backup copies.
    pub known_copies: Vec<ContentCopy>,
    /// Same-size entries without a comparable verified identity.
    pub candidates: Vec<ContentCopy>,
    /// Further known copies exist beyond this page.
    pub has_more_known: bool,
    /// Further same-size candidates exist beyond this page.
    pub has_more_candidates: bool,
}

impl MetadataDb {
    /// Resolves a unique indexed regular file without contacting storage.
    ///
    /// Duplicate provider names at one path are rejected rather than selecting an
    /// arbitrary native ID; callers can instead use the search result's row ID.
    pub async fn indexed_file_at(
        &self,
        account_label: String,
        logical_path: String,
    ) -> MetadataResult<IndexedFile> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let mut stmt = conn.prepare(&format!(
                "{FILE_SELECT} WHERE a.label = ?1 AND e.logical_path = ?2
                 AND e.entry_kind = 'file' AND e.is_trashed = 0 LIMIT 2"
            ))?;
            let files = stmt
                .query_map(params![account_label, logical_path], map_file)?
                .collect::<Result<Vec<_>, _>>()?;
            match files.len() {
                0 => Err(MetadataError::NotFound(
                    "file is not indexed; index this storage first".to_owned(),
                )),
                1 => files
                    .into_iter()
                    .next()
                    .ok_or_else(|| MetadataError::NotFound("indexed file".to_owned())),
                _ => Err(MetadataError::Unsupported(
                    "multiple files share this path; use the indexed search result identifier"
                        .to_owned(),
                )),
            }
        })
        .await
        .map_err(|error| join_error(&error))?
    }

    /// Looks up known copies and size-only candidates using only the local index.
    /// Each list is capped at `1..=100` items. No scans, hashing, or provider calls.
    pub async fn lookup_file_copies(
        &self,
        entry_id: i64,
        limit: usize,
    ) -> MetadataResult<FileCopies> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || lookup_file_copies_blocking(&db, entry_id, limit))
            .await
            .map_err(|error| join_error(&error))?
    }

    /// Atomically upserts a completed, BLAKE3-verified destination file into the
    /// local index and attaches its verified content identity.
    ///
    /// Returns [`VerifiedTransferRegistration::AccountNotIndexed`] when the
    /// destination account has never been registered in `accounts`. Never
    /// promotes entries lacking a size or modification-time/`ETag` marker.
    pub async fn register_verified_transfer(
        &self,
        account_label: String,
        meta: EntryMetadata,
        blake3_hex: String,
        verified_at: i64,
    ) -> MetadataResult<VerifiedTransferRegistration> {
        self.register_verified_transfer_cmd(VerifiedTransferEntry {
            account_label,
            meta,
            digest: blake3_hex,
            verified_at,
        })
        .await
    }

    /// Removes a unique regular-file row from the index after a verified move
    /// deletes the physical source. Returns the number of rows removed (`0` or `1`).
    pub async fn remove_indexed_file(
        &self,
        account_label: String,
        logical_path: String,
        native_id: Option<String>,
    ) -> MetadataResult<u64> {
        self.remove_indexed_file_cmd(RemovedIndexedFile {
            account_label,
            logical_path,
            native_id,
        })
        .await
    }

    /// Marks or unmarks an indexed physical file copy as a protected backup.
    pub async fn set_copy_protected(
        &self,
        entry_id: i64,
        protected: bool,
        note: Option<String>,
    ) -> MetadataResult<()> {
        self.set_copy_protected_cmd(entry_id, protected, note).await
    }

    /// Lists explicitly verified BLAKE3 duplicate groups (`2+` non-trashed copies).
    /// Size-only candidates are never mixed into these results.
    pub async fn list_verified_duplicate_groups(
        &self,
        limit: usize,
        offset: usize,
    ) -> MetadataResult<VerifiedDuplicateSummary> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            list_verified_duplicate_groups_blocking(&db, limit, offset)
        })
        .await
        .map_err(|error| join_error(&error))?
    }

    /// Looks up all indexed verified copies matching an exact BLAKE3 digest and byte size.
    /// Used for duplicate awareness warnings before uploading a file.
    pub async fn find_verified_by_blake3(
        &self,
        digest_hex: String,
        size_bytes: u64,
        limit: usize,
    ) -> MetadataResult<Vec<ContentCopy>> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            find_verified_by_blake3_blocking(&db, &digest_hex, size_bytes, limit)
        })
        .await
        .map_err(|error| join_error(&error))?
    }
}

/// Synchronous lookup for Criterion benchmarks; uses one consistent read snapshot.
pub fn lookup_file_copies_blocking(
    db: &MetadataDb,
    entry_id: i64,
    limit: usize,
) -> MetadataResult<FileCopies> {
    let mut conn = db.open_reader()?;
    let tx = conn.transaction()?;
    let selected = read_file(&tx, entry_id)?;
    let limit = limit.clamp(1, 100);
    let fetch = i64::try_from(limit + 1).unwrap_or(101);
    let mut known_copies = if let Some(content_id) = selected.content_id {
        let mut stmt = tx.prepare(&format!(
            "{FILE_SELECT} WHERE v.content_id = ?1 AND e.id != ?2
             AND e.entry_kind = 'file' AND e.is_trashed = 0
             ORDER BY v.entry_id LIMIT ?3"
        ))?;
        stmt.query_map(params![content_id, entry_id, fetch], map_copy)?
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let mut candidates = if let Some(size) = selected
        .entry
        .size_bytes
        .and_then(|size| i64::try_from(size).ok())
    {
        let mut stmt = tx.prepare(&format!(
            "{FILE_SELECT} WHERE e.size_bytes = ?1 AND e.id != ?2
             AND e.entry_kind = 'file' AND e.is_trashed = 0
             AND (?3 IS NULL OR v.content_id IS NULL)
             ORDER BY e.id LIMIT ?4"
        ))?;
        stmt.query_map(
            params![size, entry_id, selected.content_id, fetch],
            map_copy,
        )?
        .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let has_more_known = known_copies.len() > limit;
    let has_more_candidates = candidates.len() > limit;
    known_copies.truncate(limit);
    candidates.truncate(limit);
    tx.commit()?;
    Ok(FileCopies {
        selected,
        known_copies,
        candidates,
        has_more_known,
        has_more_candidates,
    })
}

pub(crate) struct VerifiedContent {
    file: IndexedFile,
    digest: String,
    provider_version: Option<String>,
    verified_at: i64,
}

/// Fully hashes one explicitly selected file and persists its content identity.
///
/// Uses bounded provider streaming, cancellation, exact byte counting, before/after
/// metadata checks and an optimistic index snapshot check on the writer thread.
/// A provider `ETag` or modification time is required. Results remain historical
/// evidence, not a guarantee against unreported or subsequent provider mutations.
pub async fn verify_indexed_file(
    db: &MetadataDb,
    provider: &dyn StorageProvider,
    entry_id: i64,
    cancel: &CancellationToken,
) -> MetadataResult<FileCopies> {
    let snapshot = db.lookup_file_copies(entry_id, 1).await?.selected;
    if snapshot.account_label != provider.descriptor().id.as_str() {
        return Err(MetadataError::Unsupported(
            "verification provider does not own this indexed file".to_owned(),
        ));
    }
    let path = ProviderPath::parse(snapshot.entry.logical_path.trim_start_matches('/'))?;
    let before = tokio::select! {
        () = cancel.cancelled() => return Err(MetadataError::Cancelled),
        result = provider.stat(&path) => result?,
    };
    if check_index_snapshot(&snapshot, &before).is_err() {
        db.invalidate_content(entry_id).await?;
        return Err(MetadataError::ContentChanged);
    }
    if before.modified_at.is_none() && before.etag.is_none() {
        return Err(MetadataError::Unsupported(
            "verification requires a provider modification time or version marker".to_owned(),
        ));
    }
    let mut stream = tokio::select! {
        () = cancel.cancelled() => return Err(MetadataError::Cancelled),
        result = provider.read_stream(&path, None) => result?,
    };
    let mut hasher = blake3::Hasher::new();
    let mut bytes_read = 0u64;
    loop {
        let chunk = tokio::select! {
            () = cancel.cancelled() => return Err(MetadataError::Cancelled),
            chunk = stream.next() => chunk,
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk?;
        bytes_read = bytes_read
            .checked_add(u64::try_from(chunk.len()).map_err(|_| MetadataError::ContentChanged)?)
            .ok_or(MetadataError::ContentChanged)?;
        if Some(bytes_read) > before.size_bytes {
            db.invalidate_content(entry_id).await?;
            return Err(MetadataError::ContentChanged);
        }
        hasher.update(&chunk);
    }
    let after = tokio::select! {
        () = cancel.cancelled() => return Err(MetadataError::Cancelled),
        result = provider.stat(&path) => result?,
    };
    if before.size_bytes != Some(bytes_read)
        || before.size_bytes != after.size_bytes
        || before.modified_at != after.modified_at
        || before.etag != after.etag
        || before.file_id != after.file_id
        || after.kind != EntryKind::File
    {
        db.invalidate_content(entry_id).await?;
        return Err(MetadataError::ContentChanged);
    }
    if cancel.is_cancelled() {
        return Err(MetadataError::Cancelled);
    }
    db.record_verified_content(VerifiedContent {
        file: snapshot,
        digest: hasher.finalize().to_hex().to_string(),
        provider_version: after.etag,
        verified_at: unix_epoch_ms(),
    })
    .await?;
    db.lookup_file_copies(entry_id, 50).await
}

fn check_index_snapshot(file: &IndexedFile, meta: &EntryMetadata) -> MetadataResult<()> {
    let modified_ms = meta
        .modified_at
        .and_then(|value| i64::try_from(value.unix_timestamp_nanos() / 1_000_000).ok());
    if meta.kind != EntryKind::File
        || meta.size_bytes.is_none()
        || meta.size_bytes != file.entry.size_bytes
        || modified_ms != file.entry.modified_at
        || file.entry.native_id.as_deref()
            != meta.file_id.as_ref().map(drivequilt_core::FileId::as_str)
    {
        return Err(MetadataError::ContentChanged);
    }
    Ok(())
}

pub(crate) fn exec_record_verified_content(
    conn: &mut Connection,
    content: &VerifiedContent,
) -> MetadataResult<()> {
    let tx = conn.transaction()?;
    let old = &content.file.entry;
    let current = read_file(&tx, old.id)?;
    let now = &current.entry;
    if old.account_id != now.account_id
        || old.native_id != now.native_id
        || old.logical_path != now.logical_path
        || old.size_bytes != now.size_bytes
        || old.modified_at != now.modified_at
        || old.indexed_at != now.indexed_at
        || old.checksum_kind != now.checksum_kind
        || old.checksum_value != now.checksum_value
    {
        return Err(MetadataError::ContentChanged);
    }
    let size = old
        .size_bytes
        .and_then(|size| i64::try_from(size).ok())
        .ok_or(MetadataError::ContentChanged)?;
    tx.execute(
        "INSERT INTO content_identities (algorithm, digest, size_bytes) VALUES ('blake3', ?1, ?2)
        ON CONFLICT (algorithm, digest, size_bytes) DO NOTHING",
        params![content.digest, size],
    )?;
    tx.execute("INSERT INTO entry_content (entry_id, content_id, verified_at, provider_version)
        SELECT ?1, id, ?2, ?3 FROM content_identities WHERE algorithm = 'blake3' AND digest = ?4 AND size_bytes = ?5
        ON CONFLICT (entry_id) DO UPDATE SET content_id = excluded.content_id,
        verified_at = excluded.verified_at, provider_version = excluded.provider_version",
        params![old.id, content.verified_at, content.provider_version, content.digest, size])?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn exec_register_verified_transfer(
    conn: &mut Connection,
    input: &VerifiedTransferEntry,
) -> MetadataResult<VerifiedTransferRegistration> {
    if input.meta.kind != EntryKind::File {
        return Err(MetadataError::Unsupported(
            "only regular files can be registered with a content identity".to_owned(),
        ));
    }
    if input.digest.len() != 64
        || !input
            .digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(MetadataError::Unsupported(
            "verified transfer digest must be a lowercase 64-character BLAKE3 hex string"
                .to_owned(),
        ));
    }
    if input.meta.modified_at.is_none() && input.meta.etag.is_none() {
        return Err(MetadataError::Unsupported(
            "content identity registration requires a modification time or version marker"
                .to_owned(),
        ));
    }
    let size = input
        .meta
        .size_bytes
        .and_then(|value| i64::try_from(value).ok())
        .ok_or(MetadataError::ContentChanged)?;

    let tx = conn.transaction()?;
    let Some(account_id): Option<String> = tx
        .query_row(
            "SELECT id FROM accounts WHERE label = ?1 LIMIT 1",
            [&input.account_label],
            |row| row.get(0),
        )
        .optional()?
    else {
        return Ok(VerifiedTransferRegistration::AccountNotIndexed);
    };

    let parent_path = input.meta.path.parent();
    let parent_rel = parent_path
        .as_ref()
        .map_or("", drivequilt_core::ProviderPath::as_str);
    let parent_key = crate::indexer::normalize_parent_key(parent_rel);
    let rec = crate::indexer::metadata_to_record(
        &account_id,
        &parent_key,
        &input.meta,
        Some("blake3".to_owned()),
        Some(input.digest.clone()),
        input.verified_at,
    );
    let entry_id = upsert_verified_entry_row(&tx, &rec, size)?;

    tx.execute(
        "INSERT INTO content_identities (algorithm, digest, size_bytes) VALUES ('blake3', ?1, ?2)
         ON CONFLICT (algorithm, digest, size_bytes) DO NOTHING",
        params![input.digest, size],
    )?;
    tx.execute(
        "INSERT INTO entry_content (entry_id, content_id, verified_at, provider_version)
         SELECT ?1, id, ?2, ?3 FROM content_identities
         WHERE algorithm = 'blake3' AND digest = ?4 AND size_bytes = ?5
         ON CONFLICT (entry_id) DO UPDATE SET content_id = excluded.content_id,
         verified_at = excluded.verified_at, provider_version = excluded.provider_version",
        params![
            entry_id,
            input.verified_at,
            input.meta.etag,
            input.digest,
            size
        ],
    )?;
    tx.commit()?;
    Ok(VerifiedTransferRegistration::Registered { entry_id })
}

fn upsert_verified_entry_row(
    tx: &rusqlite::Transaction<'_>,
    rec: &EntryRecord,
    size: i64,
) -> MetadataResult<i64> {
    if let Some(ref native_id) = rec.native_id {
        Ok(tx.query_row(
            "INSERT INTO entries (
                account_id, native_id, parent_key, name, name_folded, logical_path,
                entry_kind, size_bytes, mime_type, extension, modified_at,
                checksum_kind, checksum_value, is_trashed, is_shared, indexed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(account_id, native_id) WHERE native_id IS NOT NULL DO UPDATE SET
                parent_key     = excluded.parent_key,
                name           = excluded.name,
                name_folded    = excluded.name_folded,
                logical_path   = excluded.logical_path,
                entry_kind     = excluded.entry_kind,
                size_bytes     = excluded.size_bytes,
                mime_type      = excluded.mime_type,
                extension      = excluded.extension,
                modified_at    = excluded.modified_at,
                checksum_kind  = excluded.checksum_kind,
                checksum_value = excluded.checksum_value,
                is_trashed     = excluded.is_trashed,
                is_shared      = excluded.is_shared,
                indexed_at     = excluded.indexed_at
             RETURNING id",
            params![
                rec.account_id,
                native_id,
                rec.parent_key,
                rec.name,
                rec.name_folded,
                rec.logical_path,
                rec.entry_kind,
                size,
                rec.mime_type,
                rec.extension,
                rec.modified_at,
                rec.checksum_kind,
                rec.checksum_value,
                i64::from(rec.is_trashed),
                i64::from(rec.is_shared),
                rec.indexed_at,
            ],
            |row| row.get(0),
        )?)
    } else {
        Ok(tx.query_row(
            "INSERT INTO entries (
                account_id, native_id, parent_key, name, name_folded, logical_path,
                entry_kind, size_bytes, mime_type, extension, modified_at,
                checksum_kind, checksum_value, is_trashed, is_shared, indexed_at
             ) VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(account_id, logical_path) WHERE native_id IS NULL DO UPDATE SET
                parent_key     = excluded.parent_key,
                name           = excluded.name,
                name_folded    = excluded.name_folded,
                entry_kind     = excluded.entry_kind,
                size_bytes     = excluded.size_bytes,
                mime_type      = excluded.mime_type,
                extension      = excluded.extension,
                modified_at    = excluded.modified_at,
                checksum_kind  = excluded.checksum_kind,
                checksum_value = excluded.checksum_value,
                is_trashed     = excluded.is_trashed,
                is_shared      = excluded.is_shared,
                indexed_at     = excluded.indexed_at
             RETURNING id",
            params![
                rec.account_id,
                rec.parent_key,
                rec.name,
                rec.name_folded,
                rec.logical_path,
                rec.entry_kind,
                size,
                rec.mime_type,
                rec.extension,
                rec.modified_at,
                rec.checksum_kind,
                rec.checksum_value,
                i64::from(rec.is_trashed),
                i64::from(rec.is_shared),
                rec.indexed_at,
            ],
            |row| row.get(0),
        )?)
    }
}

pub(crate) fn exec_remove_indexed_file(
    conn: &mut Connection,
    input: &RemovedIndexedFile,
) -> MetadataResult<u64> {
    let rows = if let Some(ref native_id) = input.native_id {
        conn.execute(
            "DELETE FROM entries
             WHERE account_id = (SELECT id FROM accounts WHERE label = ?1 LIMIT 1)
               AND native_id = ?2
               AND logical_path = ?3
               AND entry_kind = 'file'",
            params![input.account_label, native_id, input.logical_path],
        )?
    } else {
        conn.execute(
            "DELETE FROM entries
             WHERE account_id = (SELECT id FROM accounts WHERE label = ?1 LIMIT 1)
               AND native_id IS NULL
               AND logical_path = ?2
               AND entry_kind = 'file'",
            params![input.account_label, input.logical_path],
        )?
    };
    Ok(u64::try_from(rows).unwrap_or(0))
}

fn read_file(conn: &Connection, entry_id: i64) -> MetadataResult<IndexedFile> {
    conn.query_row(
        &format!("{FILE_SELECT} WHERE e.id = ?1 AND e.entry_kind = 'file' AND e.is_trashed = 0"),
        [entry_id],
        map_file,
    )
    .optional()?
    .ok_or_else(|| MetadataError::NotFound("indexed regular file".to_owned()))
}

fn map_file(row: &rusqlite::Row<'_>) -> rusqlite::Result<IndexedFile> {
    Ok(IndexedFile {
        entry: map_entry_row(row)?,
        account_label: row.get(17)?,
        provider_kind: row.get(18)?,
        health_state: row.get(19)?,
        content_id: row.get(20)?,
        verified_at: row.get(21)?,
        blake3_hex: row.get(22)?,
        provider_version: row.get(23)?,
        is_protected: row.get(24)?,
        protected_note: row.get(25)?,
    })
}

pub(crate) fn exec_set_copy_protected(
    conn: &mut Connection,
    entry_id: i64,
    protected: bool,
    note: Option<&str>,
) -> MetadataResult<()> {
    if protected {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE id = ?1 AND entry_kind = 'file' AND is_trashed = 0)",
                [entry_id],
                |row| row.get(0),
            )?;
        if !exists {
            return Err(MetadataError::NotFound(
                "indexed regular file for backup protection".to_owned(),
            ));
        }
        conn.execute(
            "INSERT INTO protected_copies (entry_id, note, protected_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(entry_id) DO UPDATE SET note = excluded.note, protected_at = excluded.protected_at",
            params![entry_id, note, unix_epoch_ms()],
        )?;
    } else {
        conn.execute(
            "DELETE FROM protected_copies WHERE entry_id = ?1",
            [entry_id],
        )?;
    }
    Ok(())
}

fn compute_reclaimable(size_bytes: u64, total_count: usize, protected_count: usize) -> u64 {
    let unprotected = total_count.saturating_sub(protected_count);
    let removable = unprotected.min(total_count.saturating_sub(1));
    size_bytes.saturating_mul(u64::try_from(removable).unwrap_or(0))
}

fn load_duplicate_totals(tx: &rusqlite::Transaction<'_>) -> MetadataResult<(u64, u64, u64, u64)> {
    let mut totals_stmt = tx.prepare(
        "SELECT ci.size_bytes,
                COUNT(v.entry_id) AS total_cnt,
                SUM(CASE WHEN pc.entry_id IS NOT NULL THEN 1 ELSE 0 END) AS prot_cnt
         FROM content_identities ci
         JOIN entry_content v ON v.content_id = ci.id
         JOIN entries e ON e.id = v.entry_id
         LEFT JOIN protected_copies pc ON pc.entry_id = e.id
         WHERE e.entry_kind = 'file' AND e.is_trashed = 0
         GROUP BY ci.id
         HAVING COUNT(v.entry_id) >= 2",
    )?;
    let mut group_count = 0u64;
    let mut protected_copy_count = 0u64;
    let mut total_occupied_bytes = 0u64;
    let mut total_reclaimable_bytes = 0u64;
    for row in totals_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (size_i64, total_i64, prot_i64) = row?;
        let size = u64::try_from(size_i64.max(0)).unwrap_or(0);
        let total = usize::try_from(total_i64.max(0)).unwrap_or(0);
        let prot = usize::try_from(prot_i64.max(0)).unwrap_or(0);
        group_count = group_count.saturating_add(1);
        protected_copy_count =
            protected_copy_count.saturating_add(u64::try_from(prot).unwrap_or(0));
        total_occupied_bytes = total_occupied_bytes
            .saturating_add(size.saturating_mul(u64::try_from(total).unwrap_or(0)));
        total_reclaimable_bytes =
            total_reclaimable_bytes.saturating_add(compute_reclaimable(size, total, prot));
    }
    Ok((
        group_count,
        protected_copy_count,
        total_occupied_bytes,
        total_reclaimable_bytes,
    ))
}

fn list_verified_duplicate_groups_blocking(
    db: &MetadataDb,
    limit: usize,
    offset: usize,
) -> MetadataResult<VerifiedDuplicateSummary> {
    let mut conn = db.open_reader()?;
    let tx = conn.transaction()?;

    // Compute exact global totals over all verified duplicate groups (`COUNT(*) >= 2`).
    let (group_count, protected_copy_count, total_occupied_bytes, total_reclaimable_bytes) =
        load_duplicate_totals(&tx)?;

    let page_limit = limit.clamp(1, 200);
    let fetch = i64::try_from(page_limit + 1).unwrap_or(201);
    let off = i64::try_from(offset).unwrap_or(0);

    let mut page_stmt = tx.prepare(
        "SELECT ci.id, ci.digest, ci.size_bytes,
                COUNT(v.entry_id) AS total_cnt,
                SUM(CASE WHEN pc.entry_id IS NOT NULL THEN 1 ELSE 0 END) AS prot_cnt
         FROM content_identities ci
         JOIN entry_content v ON v.content_id = ci.id
         JOIN entries e ON e.id = v.entry_id
         LEFT JOIN protected_copies pc ON pc.entry_id = e.id
         WHERE e.entry_kind = 'file' AND e.is_trashed = 0
         GROUP BY ci.id
         HAVING COUNT(v.entry_id) >= 2
         ORDER BY (ci.size_bytes * MIN(COUNT(v.entry_id) - SUM(CASE WHEN pc.entry_id IS NOT NULL THEN 1 ELSE 0 END), COUNT(v.entry_id) - 1)) DESC,
                  ci.size_bytes DESC,
                  ci.id ASC
         LIMIT ?1 OFFSET ?2",
    )?;
    let headers = page_stmt
        .query_map(params![fetch, off], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(page_stmt);

    let has_more = headers.len() > page_limit;
    let mut member_stmt = tx.prepare(
        "SELECT e.id, a.label, a.provider_kind, e.logical_path, e.name,
                a.health_state, v.verified_at, e.indexed_at, v.provider_version,
                pc.entry_id IS NOT NULL, pc.note
         FROM entry_content v
         JOIN entries e ON e.id = v.entry_id
         JOIN accounts a ON a.id = e.account_id
         LEFT JOIN protected_copies pc ON pc.entry_id = e.id
         WHERE v.content_id = ?1 AND e.entry_kind = 'file' AND e.is_trashed = 0
         ORDER BY (pc.entry_id IS NOT NULL) DESC, a.label ASC, e.logical_path ASC, e.id ASC",
    )?;

    let mut groups = Vec::with_capacity(headers.len().min(page_limit));
    for (content_id, blake3_hex, size_i64, total_i64, prot_i64) in
        headers.into_iter().take(page_limit)
    {
        let size_bytes = u64::try_from(size_i64.max(0)).unwrap_or(0);
        let total = usize::try_from(total_i64.max(0)).unwrap_or(0);
        let prot = usize::try_from(prot_i64.max(0)).unwrap_or(0);
        let members = member_stmt
            .query_map([content_id], |r| {
                Ok(VerifiedDuplicateMember {
                    entry_id: r.get(0)?,
                    account_label: r.get(1)?,
                    provider_kind: r.get(2)?,
                    logical_path: r.get(3)?,
                    name: r.get(4)?,
                    health_state: r.get(5)?,
                    verified_at: r.get(6)?,
                    indexed_at: r.get(7)?,
                    provider_version: r.get(8)?,
                    is_protected: r.get(9)?,
                    protected_note: r.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        groups.push(VerifiedDuplicateGroup {
            content_id,
            blake3_hex,
            size_bytes,
            total_occupied_bytes: size_bytes.saturating_mul(u64::try_from(total).unwrap_or(0)),
            reclaimable_bytes: compute_reclaimable(size_bytes, total, prot),
            members,
        });
    }
    drop(member_stmt);
    tx.commit()?;

    Ok(VerifiedDuplicateSummary {
        group_count,
        protected_copy_count,
        total_occupied_bytes,
        total_reclaimable_bytes,
        groups,
        has_more,
    })
}

fn find_verified_by_blake3_blocking(
    db: &MetadataDb,
    digest_hex: &str,
    size_bytes: u64,
    limit: usize,
) -> MetadataResult<Vec<ContentCopy>> {
    let Some(size_i64) = i64::try_from(size_bytes).ok() else {
        return Ok(Vec::new());
    };
    let conn = db.open_reader()?;
    let cap = i64::try_from(limit.clamp(1, 100)).unwrap_or(50);
    let mut stmt = conn.prepare(&format!(
        "{FILE_SELECT}
         WHERE ci.algorithm = 'blake3' AND ci.digest = ?1 AND ci.size_bytes = ?2
           AND e.entry_kind = 'file' AND e.is_trashed = 0
         ORDER BY (pc.entry_id IS NOT NULL) DESC, a.label ASC, e.logical_path ASC
         LIMIT ?3"
    ))?;
    let rows = stmt
        .query_map(params![digest_hex, size_i64, cap], map_copy)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn map_copy(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContentCopy> {
    map_file(row).map(ContentCopy::from)
}

fn join_error(error: &tokio::task::JoinError) -> MetadataError {
    MetadataError::Unsupported(format!("file intelligence reader task failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_index_snapshot_cannot_commit_a_verification() {
        let mut conn = Connection::open_in_memory().expect("db");
        crate::migrations::apply_migrations(&mut conn).expect("migrate");
        conn.execute_batch(
            "INSERT INTO accounts (id, provider_kind, label, display_name,
            root_locator, capabilities, health_state, created_at)
            VALUES ('files', 'local_fs', 'files', 'Files', 'fixture', '{}', 'online', 0);
            INSERT INTO entries (id, account_id, parent_key, name, name_folded, logical_path,
            entry_kind, size_bytes, modified_at, indexed_at)
            VALUES (1, 'files', '/', 'file', 'file', '/file', 'file', 8, 1, 1);",
        )
        .expect("seed");
        let snapshot = read_file(&conn, 1).expect("snapshot");
        conn.execute("UPDATE entries SET indexed_at = 2 WHERE id = 1", [])
            .expect("racing scan");
        let result = exec_record_verified_content(
            &mut conn,
            &VerifiedContent {
                file: snapshot,
                digest: "a".repeat(64),
                provider_version: None,
                verified_at: 3,
            },
        );
        assert!(matches!(result, Err(MetadataError::ContentChanged)));
        for table in ["entry_content", "content_identities"] {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count");
            assert_eq!(
                count, 0,
                "failed verification must leave no committed evidence"
            );
        }
    }
}
