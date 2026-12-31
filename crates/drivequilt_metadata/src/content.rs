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
    v.content_id, v.verified_at, ci.digest, v.provider_version
    FROM entries e JOIN accounts a ON a.id = e.account_id
    LEFT JOIN entry_content v ON v.entry_id = e.id
    LEFT JOIN content_identities ci ON ci.id = v.content_id";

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
        }
    }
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
    })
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
