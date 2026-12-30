//! `SQLite` persistence helpers for `sync_pairs`, `sync_baselines`, `sync_runs`,
//! and `sync_conflicts` tables defined in migration `0002_pool_sync.sql`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use drivequilt_core::EntryKind;
use drivequilt_metadata::MetadataDb;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{SyncError, SyncResult};
use crate::guard::DEFAULT_MAX_DELETE_PCT;
use crate::models::{
    BaselineEntry, ConflictResolution, DeletePolicy, SyncConflictKind, SyncConflictRecord,
    SyncMode, SyncPairConfig, SyncRunRecord, SyncRunState,
};

/// `SQLite`-backed store operating on the sync tables inside `metadata.db`.
///
/// Opens short-lived WAL connections inside `tokio::task::spawn_blocking` so
/// Tokio worker threads never block on disk I/O and `drivequilt_metadata` does
/// not need to be modified.
#[derive(Debug, Clone)]
pub struct SyncStore {
    db_path: PathBuf,
}

impl SyncStore {
    /// Creates a [`SyncStore`] targeting the `SQLite` file backing `db`.
    #[must_use]
    pub fn from_metadata_db(db: &MetadataDb) -> Self {
        Self {
            db_path: db.path().to_path_buf(),
        }
    }

    /// Creates a [`SyncStore`] targeting an explicit `SQLite` database path.
    #[must_use]
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
        }
    }

    /// Returns the filesystem path to the underlying `SQLite` database.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    /// Inserts or updates a [`SyncPairConfig`] row in `sync_pairs`.
    pub async fn upsert_pair(&self, pair: &SyncPairConfig) -> SyncResult<()> {
        pair.validate()?;
        let pair = pair.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let ignore_json = serde_json::to_string(&pair.ignore_patterns)?;
            // Migration 0002 introduced this integer column as a boolean. Keep
            // legacy 0/1 rows readable, while using 2 to preserve the third
            // policy exactly for newly saved pairs.
            let soft_delete = match pair.delete_policy {
                DeletePolicy::Mirror => 0_i64,
                DeletePolicy::Preserve => 1,
                DeletePolicy::TrashOrArchive => 2,
            };
            let delete_guard_min_files =
                i64::try_from(pair.delete_guard_min_files).map_err(|_| {
                    SyncError::InvalidConfig {
                        reason: "delete_guard_min_files exceeds SQLite integer range".to_owned(),
                    }
                })?;
            conn.execute(
                "INSERT INTO sync_pairs (
                    id, name, mode, local_root, remote_account_id, remote_root,
                    ignore_patterns_json, delete_guard_pct, soft_delete, enabled,
                    last_run_at, created_at, updated_at, delete_guard_min_files,
                    device_label, archive_prefix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(id) DO UPDATE SET
                    name                 = excluded.name,
                    mode                 = excluded.mode,
                    local_root           = excluded.local_root,
                    remote_account_id    = excluded.remote_account_id,
                    remote_root          = excluded.remote_root,
                    ignore_patterns_json = excluded.ignore_patterns_json,
                    delete_guard_pct     = excluded.delete_guard_pct,
                    soft_delete          = excluded.soft_delete,
                    delete_guard_min_files = excluded.delete_guard_min_files,
                    device_label         = excluded.device_label,
                    archive_prefix       = excluded.archive_prefix,
                    enabled              = excluded.enabled,
                    last_run_at          = COALESCE(excluded.last_run_at, sync_pairs.last_run_at),
                    updated_at           = excluded.updated_at",
                params![
                    pair.id,
                    pair.name,
                    pair.mode.as_str(),
                    pair.local_root,
                    pair.remote_account_id,
                    pair.remote_root,
                    ignore_json,
                    i64::from(pair.delete_guard_pct),
                    soft_delete,
                    i64::from(pair.enabled),
                    pair.last_run_at,
                    pair.created_at,
                    pair.updated_at,
                    delete_guard_min_files,
                    pair.device_label,
                    pair.archive_prefix,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Loads a single [`SyncPairConfig`] by ID.
    ///
    /// Migration `0002` stored a boolean in `soft_delete`. Historical value 1
    /// cannot distinguish `Preserve` from `TrashOrArchive`, so it is loaded as the
    /// safer Preserve policy. Newly saved pairs encode all three policies.
    pub async fn get_pair(&self, pair_id: &str) -> SyncResult<Option<SyncPairConfig>> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let row = conn
                .query_row(
                    "SELECT id, name, mode, local_root, remote_account_id, remote_root,
                            ignore_patterns_json, delete_guard_pct, soft_delete, enabled,
                            last_run_at, created_at, updated_at, delete_guard_min_files,
                            device_label, archive_prefix
                     FROM sync_pairs WHERE id = ?1",
                    params![pair_id],
                    map_pair_row,
                )
                .optional()
                .map_err(db_err)?;
            row.transpose()
        })
        .await
    }

    /// Lists all configured sync pairs ordered by ID.
    pub async fn list_pairs(&self) -> SyncResult<Vec<SyncPairConfig>> {
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, mode, local_root, remote_account_id, remote_root,
                            ignore_patterns_json, delete_guard_pct, soft_delete, enabled,
                            last_run_at, created_at, updated_at, delete_guard_min_files,
                            device_label, archive_prefix
                     FROM sync_pairs ORDER BY id ASC",
                )
                .map_err(db_err)?;
            let rows = stmt.query_map([], map_pair_row).map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)??);
            }
            Ok(out)
        })
        .await
    }

    /// Deletes a sync pair (cascading to its baselines, runs, and conflicts).
    pub async fn delete_pair(&self, pair_id: &str) -> SyncResult<bool> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let affected = conn
                .execute("DELETE FROM sync_pairs WHERE id = ?1", params![pair_id])
                .map_err(db_err)?;
            Ok(affected > 0)
        })
        .await
    }

    /// Updates `last_run_at` and `updated_at` on a sync pair.
    pub async fn touch_pair_last_run(&self, pair_id: &str, last_run_at: i64) -> SyncResult<()> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "UPDATE sync_pairs SET last_run_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![pair_id, last_run_at],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Loads all baseline entries for `pair_id` keyed by normalized relative path.
    pub async fn load_baselines(
        &self,
        pair_id: &str,
    ) -> SyncResult<BTreeMap<String, BaselineEntry>> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT pair_id, rel_path, entry_kind, size_bytes, modified_at,
                            checksum_kind, checksum_value, native_id, last_sync_run_id,
                            updated_at
                     FROM sync_baselines
                     WHERE pair_id = ?1
                     ORDER BY rel_path ASC",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id], map_baseline_row)
                .map_err(db_err)?;
            let mut map = BTreeMap::new();
            for item in rows {
                let entry = item.map_err(db_err)??;
                map.insert(entry.rel_path.clone(), entry);
            }
            Ok(map)
        })
        .await
    }

    /// Inserts or updates a single verified baseline entry.
    pub async fn upsert_baseline(&self, entry: &BaselineEntry) -> SyncResult<()> {
        self.upsert_baselines_batch(std::slice::from_ref(entry))
            .await
    }

    /// Inserts or updates a batch of verified baseline entries atomically.
    pub async fn upsert_baselines_batch(&self, entries: &[BaselineEntry]) -> SyncResult<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let entries = entries.to_vec();
        let path = self.db_path.clone();
        spawn_db(move || {
            let mut conn = open_writer(&path)?;
            let tx = conn.transaction().map_err(db_err)?;
            {
                let mut stmt = tx
                    .prepare_cached(
                        "INSERT INTO sync_baselines (
                            pair_id, rel_path, entry_kind, size_bytes, modified_at,
                            checksum_kind, checksum_value, native_id, last_sync_run_id,
                            updated_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                         ON CONFLICT(pair_id, rel_path) DO UPDATE SET
                            entry_kind       = excluded.entry_kind,
                            size_bytes       = excluded.size_bytes,
                            modified_at      = excluded.modified_at,
                            checksum_kind    = excluded.checksum_kind,
                            checksum_value   = excluded.checksum_value,
                            native_id        = COALESCE(excluded.native_id, sync_baselines.native_id),
                            last_sync_run_id = excluded.last_sync_run_id,
                            updated_at       = excluded.updated_at",
                    )
                    .map_err(db_err)?;
                for entry in &entries {
                    let kind_str = encode_entry_kind(entry.entry_kind)?;
                    let size_i64 = entry.size_bytes.and_then(|v| i64::try_from(v).ok());
                    stmt.execute(params![
                        entry.pair_id,
                        entry.rel_path,
                        kind_str,
                        size_i64,
                        entry.modified_at,
                        entry.checksum_kind,
                        entry.checksum_value,
                        entry.native_id,
                        entry.last_sync_run_id,
                        entry.updated_at,
                    ])
                    .map_err(db_err)?;
                }
            }
            tx.commit().map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Deletes specific relative paths from `sync_baselines` for `pair_id`.
    pub async fn delete_baseline_paths(
        &self,
        pair_id: &str,
        rel_paths: &[String],
    ) -> SyncResult<usize> {
        if rel_paths.is_empty() {
            return Ok(0);
        }
        let pair_id = pair_id.to_owned();
        let rel_paths = rel_paths.to_vec();
        let path = self.db_path.clone();
        spawn_db(move || {
            let mut conn = open_writer(&path)?;
            let tx = conn.transaction().map_err(db_err)?;
            let mut deleted = 0usize;
            {
                let mut stmt = tx
                    .prepare_cached(
                        "DELETE FROM sync_baselines WHERE pair_id = ?1 AND rel_path = ?2",
                    )
                    .map_err(db_err)?;
                for rel_path in &rel_paths {
                    deleted = deleted
                        .saturating_add(stmt.execute(params![pair_id, rel_path]).map_err(db_err)?);
                }
            }
            tx.commit().map_err(db_err)?;
            Ok(deleted)
        })
        .await
    }

    /// Inserts a new run row into `sync_runs`.
    pub async fn begin_run(&self, run: &SyncRunRecord) -> SyncResult<()> {
        let run = run.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "INSERT INTO sync_runs (
                    id, pair_id, state, dry_run, pushed_count, pulled_count,
                    deleted_local_count, deleted_remote_count, conflict_count,
                    guard_triggered, error_message, started_at, finished_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    run.id,
                    run.pair_id,
                    run.state.as_str(),
                    i64::from(run.dry_run),
                    to_i64(run.pushed_count),
                    to_i64(run.pulled_count),
                    to_i64(run.deleted_local_count),
                    to_i64(run.deleted_remote_count),
                    to_i64(run.conflict_count),
                    i64::from(run.guard_triggered),
                    run.error_message,
                    run.started_at,
                    run.finished_at,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Updates final counters, state, and finish timestamp on a `sync_runs` row.
    pub async fn finish_run(&self, run: &SyncRunRecord) -> SyncResult<()> {
        let run = run.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "UPDATE sync_runs
                 SET state                = ?2,
                     dry_run              = ?3,
                     pushed_count         = ?4,
                     pulled_count         = ?5,
                     deleted_local_count  = ?6,
                     deleted_remote_count = ?7,
                     conflict_count       = ?8,
                     guard_triggered      = ?9,
                     error_message        = ?10,
                     finished_at          = ?11
                 WHERE id = ?1",
                params![
                    run.id,
                    run.state.as_str(),
                    i64::from(run.dry_run),
                    to_i64(run.pushed_count),
                    to_i64(run.pulled_count),
                    to_i64(run.deleted_local_count),
                    to_i64(run.deleted_remote_count),
                    to_i64(run.conflict_count),
                    i64::from(run.guard_triggered),
                    run.error_message,
                    run.finished_at,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Lists recent sync runs for `pair_id` ordered newest first.
    pub async fn list_runs(&self, pair_id: &str, limit: usize) -> SyncResult<Vec<SyncRunRecord>> {
        let pair_id = pair_id.to_owned();
        let capped = i64::try_from(limit.clamp(1, 1000)).unwrap_or(100);
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, pair_id, state, dry_run, pushed_count, pulled_count,
                            deleted_local_count, deleted_remote_count, conflict_count,
                            guard_triggered, error_message, started_at, finished_at
                     FROM sync_runs
                     WHERE pair_id = ?1
                     ORDER BY started_at DESC, id DESC
                     LIMIT ?2",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id, capped], map_run_row)
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)??);
            }
            Ok(out)
        })
        .await
    }

    /// Inserts a conflict record into `sync_conflicts`.
    pub async fn record_conflict(&self, conflict: &SyncConflictRecord) -> SyncResult<()> {
        let conflict = conflict.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "INSERT INTO sync_conflicts (
                    id, pair_id, run_id, rel_path, conflict_kind,
                    local_size, remote_size, local_modified_at, remote_modified_at,
                    local_checksum, remote_checksum, preserved_path, resolution,
                    resolved_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    conflict.id,
                    conflict.pair_id,
                    conflict.run_id,
                    conflict.rel_path,
                    conflict.conflict_kind.as_str(),
                    conflict.local_size.and_then(|v| i64::try_from(v).ok()),
                    conflict.remote_size.and_then(|v| i64::try_from(v).ok()),
                    conflict.local_modified_at,
                    conflict.remote_modified_at,
                    conflict.local_checksum,
                    conflict.remote_checksum,
                    conflict.preserved_path,
                    conflict.resolution.map(ConflictResolution::as_str),
                    conflict.resolved_at,
                    conflict.created_at,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Loads a single conflict record by ID.
    pub async fn get_conflict(&self, conflict_id: &str) -> SyncResult<Option<SyncConflictRecord>> {
        let conflict_id = conflict_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let row = conn
                .query_row(
                    "SELECT id, pair_id, run_id, rel_path, conflict_kind,
                            local_size, remote_size, local_modified_at, remote_modified_at,
                            local_checksum, remote_checksum, preserved_path, resolution,
                            resolved_at, created_at
                     FROM sync_conflicts
                     WHERE id = ?1",
                    params![conflict_id],
                    map_conflict_row,
                )
                .optional()
                .map_err(db_err)?;
            row.transpose()
        })
        .await
    }

    /// Lists conflicts recorded for `pair_id`, optionally filtering to unresolved ones.
    pub async fn list_conflicts(
        &self,
        pair_id: &str,
        unresolved_only: bool,
    ) -> SyncResult<Vec<SyncConflictRecord>> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let sql = if unresolved_only {
                "SELECT id, pair_id, run_id, rel_path, conflict_kind,
                        local_size, remote_size, local_modified_at, remote_modified_at,
                        local_checksum, remote_checksum, preserved_path, resolution,
                        resolved_at, created_at
                 FROM sync_conflicts
                 WHERE pair_id = ?1 AND resolution IS NULL
                 ORDER BY created_at ASC, id ASC"
            } else {
                "SELECT id, pair_id, run_id, rel_path, conflict_kind,
                        local_size, remote_size, local_modified_at, remote_modified_at,
                        local_checksum, remote_checksum, preserved_path, resolution,
                        resolved_at, created_at
                 FROM sync_conflicts
                 WHERE pair_id = ?1
                 ORDER BY created_at ASC, id ASC"
            };
            let mut stmt = conn.prepare(sql).map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id], map_conflict_row)
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)??);
            }
            Ok(out)
        })
        .await
    }

    /// Marks a conflict record as resolved with an explicit [`ConflictResolution`].
    pub async fn resolve_conflict_record(
        &self,
        conflict_id: &str,
        resolution: ConflictResolution,
        resolved_at: i64,
    ) -> SyncResult<()> {
        let conflict_id = conflict_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let affected = conn
                .execute(
                    "UPDATE sync_conflicts
                     SET resolution = ?2, resolved_at = ?3
                     WHERE id = ?1",
                    params![conflict_id, resolution.as_str(), resolved_at],
                )
                .map_err(db_err)?;
            if affected == 0 {
                return Err(SyncError::NotFound(format!(
                    "conflict record '{conflict_id}'"
                )));
            }
            Ok(())
        })
        .await
    }
}

fn open_writer(path: &Path) -> SyncResult<Connection> {
    let conn = Connection::open(path).map_err(db_err)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(db_err)?;
    Ok(conn)
}

async fn spawn_db<T, F>(f: F) -> SyncResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> SyncResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| SyncError::TaskJoin(err.to_string()))?
}

#[allow(clippy::needless_pass_by_value)]
fn db_err(err: rusqlite::Error) -> SyncError {
    SyncError::Database(err.to_string())
}

fn to_i64(val: u64) -> i64 {
    i64::try_from(val).unwrap_or(i64::MAX)
}

fn read_u64(val: i64) -> u64 {
    u64::try_from(val).unwrap_or(0)
}

fn encode_entry_kind(kind: EntryKind) -> SyncResult<&'static str> {
    match kind {
        EntryKind::File => Ok("file"),
        EntryKind::Directory => Ok("dir"),
        other => Err(SyncError::InvalidConfig {
            reason: format!("unsupported sync baseline entry kind: {other:?}"),
        }),
    }
}

fn decode_entry_kind(raw: &str) -> SyncResult<EntryKind> {
    match raw {
        "file" => Ok(EntryKind::File),
        "dir" => Ok(EntryKind::Directory),
        other => Err(SyncError::Database(format!(
            "unknown sync_baselines.entry_kind '{other}'"
        ))),
    }
}

fn map_pair_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<SyncPairConfig>> {
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let mode_raw: String = row.get(2)?;
    let local_root: String = row.get(3)?;
    let remote_account_id: String = row.get(4)?;
    let remote_root: String = row.get(5)?;
    let ignore_json: String = row.get(6)?;
    let delete_guard_pct_raw: i64 = row.get(7)?;
    let soft_delete: i64 = row.get(8)?;
    let enabled: i64 = row.get(9)?;
    let last_run_at: Option<i64> = row.get(10)?;
    let created_at: i64 = row.get(11)?;
    let updated_at: i64 = row.get(12)?;
    let delete_guard_min_files_raw: i64 = row.get(13)?;
    let device_label: String = row.get(14)?;
    let archive_prefix: String = row.get(15)?;

    Ok((|| {
        let mode = SyncMode::parse_str(&mode_raw)?;
        let ignore_patterns: Vec<String> = serde_json::from_str(&ignore_json)?;
        let delete_guard_pct =
            u8::try_from(delete_guard_pct_raw.clamp(0, 100)).unwrap_or(DEFAULT_MAX_DELETE_PCT);
        let delete_policy = match soft_delete {
            0 => DeletePolicy::Mirror,
            1 => DeletePolicy::Preserve,
            2 => DeletePolicy::TrashOrArchive,
            other => {
                return Err(SyncError::Database(format!(
                    "invalid sync_pairs.soft_delete value {other}"
                )));
            }
        };
        let delete_guard_min_files = usize::try_from(delete_guard_min_files_raw).map_err(|_| {
            SyncError::Database(format!(
                "invalid sync_pairs.delete_guard_min_files value {delete_guard_min_files_raw}"
            ))
        })?;
        Ok(SyncPairConfig {
            id,
            name,
            mode,
            local_root,
            remote_account_id,
            remote_root,
            ignore_patterns,
            delete_policy,
            delete_guard_pct,
            delete_guard_min_files,
            device_label,
            archive_prefix,
            enabled: enabled != 0,
            last_run_at,
            created_at,
            updated_at,
        })
    })())
}

fn map_baseline_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<BaselineEntry>> {
    let pair_id: String = row.get(0)?;
    let rel_path: String = row.get(1)?;
    let kind_raw: String = row.get(2)?;
    let size_bytes: Option<i64> = row.get(3)?;
    let modified_at: Option<i64> = row.get(4)?;
    let checksum_kind: Option<String> = row.get(5)?;
    let checksum_value: Option<String> = row.get(6)?;
    let native_id: Option<String> = row.get(7)?;
    let last_sync_run_id: Option<String> = row.get(8)?;
    let updated_at: i64 = row.get(9)?;

    Ok((|| {
        let entry_kind = decode_entry_kind(&kind_raw)?;
        Ok(BaselineEntry {
            pair_id,
            rel_path,
            entry_kind,
            size_bytes: size_bytes.and_then(|v| u64::try_from(v).ok()),
            modified_at,
            checksum_kind,
            checksum_value,
            native_id,
            last_sync_run_id,
            updated_at,
        })
    })())
}

fn map_run_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<SyncRunRecord>> {
    let id: String = row.get(0)?;
    let pair_id: String = row.get(1)?;
    let state_raw: String = row.get(2)?;
    let dry_run: i64 = row.get(3)?;
    let pushed_count: i64 = row.get(4)?;
    let pulled_count: i64 = row.get(5)?;
    let deleted_local_count: i64 = row.get(6)?;
    let deleted_remote_count: i64 = row.get(7)?;
    let conflict_count: i64 = row.get(8)?;
    let guard_triggered: i64 = row.get(9)?;
    let error_message: Option<String> = row.get(10)?;
    let started_at: i64 = row.get(11)?;
    let finished_at: Option<i64> = row.get(12)?;

    Ok((|| {
        let state = match state_raw.as_str() {
            "running" => SyncRunState::Running,
            "completed" => SyncRunState::Completed,
            "paused_guard" => SyncRunState::PausedGuard,
            "cancelled" => SyncRunState::Cancelled,
            "failed" => SyncRunState::Failed,
            other => {
                return Err(SyncError::Database(format!(
                    "unknown sync_runs.state '{other}'"
                )));
            }
        };
        Ok(SyncRunRecord {
            id,
            pair_id,
            state,
            dry_run: dry_run != 0,
            pushed_count: read_u64(pushed_count),
            pulled_count: read_u64(pulled_count),
            deleted_local_count: read_u64(deleted_local_count),
            deleted_remote_count: read_u64(deleted_remote_count),
            conflict_count: read_u64(conflict_count),
            guard_triggered: guard_triggered != 0,
            error_message,
            started_at,
            finished_at,
        })
    })())
}

fn map_conflict_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<SyncConflictRecord>> {
    let id: String = row.get(0)?;
    let pair_id: String = row.get(1)?;
    let run_id: Option<String> = row.get(2)?;
    let rel_path: String = row.get(3)?;
    let kind_raw: String = row.get(4)?;
    let local_size: Option<i64> = row.get(5)?;
    let remote_size: Option<i64> = row.get(6)?;
    let local_modified_at: Option<i64> = row.get(7)?;
    let remote_modified_at: Option<i64> = row.get(8)?;
    let local_checksum: Option<String> = row.get(9)?;
    let remote_checksum: Option<String> = row.get(10)?;
    let preserved_path: Option<String> = row.get(11)?;
    let resolution_raw: Option<String> = row.get(12)?;
    let resolved_at: Option<i64> = row.get(13)?;
    let created_at: i64 = row.get(14)?;

    Ok((|| {
        let conflict_kind = SyncConflictKind::parse_str(&kind_raw)?;
        let resolution = resolution_raw
            .as_deref()
            .map(ConflictResolution::parse_str)
            .transpose()?;
        Ok(SyncConflictRecord {
            id,
            pair_id,
            run_id,
            rel_path,
            conflict_kind,
            local_size: local_size.and_then(|v| u64::try_from(v).ok()),
            remote_size: remote_size.and_then(|v| u64::try_from(v).ok()),
            local_modified_at,
            remote_modified_at,
            local_checksum,
            remote_checksum,
            preserved_path,
            resolution,
            resolved_at,
            created_at,
        })
    })())
}
