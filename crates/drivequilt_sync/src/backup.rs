//! Persistent data models and `SQLite` store for automatic backup scheduling,
//! point-in-time recovery snapshots, manifests, and restore audit logs.

use std::fmt;
use std::path::{Path, PathBuf};

use drivequilt_core::EntryKind;
use drivequilt_metadata::MetadataDb;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{SyncError, SyncResult};
use crate::models::unix_epoch_ms;

/// Default automatic backup interval (`3600s` = 1 hour).
pub const DEFAULT_BACKUP_INTERVAL_SECS: u64 = 3600;
/// Default debounce delay for filesystem-watcher triggered backups.
pub const DEFAULT_DEBOUNCE_SECS: u64 = 30;
/// Default number of newest snapshots retained per backup pair.
pub const DEFAULT_RETENTION_KEEP_VERSIONS: u32 = 7;
/// Default maximum snapshot age in days (`0` = unlimited).
pub const DEFAULT_RETENTION_MAX_AGE_DAYS: u32 = 30;
/// Default maximum retry attempts after a failed scheduled backup.
pub const DEFAULT_MAX_RETRIES: u32 = 3;
/// Default base retry backoff delay in seconds.
pub const DEFAULT_RETRY_BACKOFF_SECS: u64 = 60;

/// Execution engine selected for a backup schedule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupEngineBackend {
    /// `DriveQuilt` native streaming `SyncEngine` (works with all providers, including `rclone`).
    #[default]
    Native,
    /// Supervised loopback `rclone` RC engine (`sync/copy` + `operations/check`).
    Rclone,
}

impl BackupEngineBackend {
    /// Returns the `SQLite` string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Rclone => "rclone",
        }
    }

    /// Parses a stored backend identifier.
    pub fn parse_str(raw: &str) -> SyncResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "native" => Ok(Self::Native),
            "rclone" => Ok(Self::Rclone),
            other => Err(SyncError::InvalidConfig {
                reason: format!(
                    "unknown backup engine backend '{other}' (expected 'native' or 'rclone')"
                ),
            }),
        }
    }
}

impl fmt::Display for BackupEngineBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Persistent automatic backup schedule for one sync pair (`backup_schedules` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupScheduleConfig {
    /// Referenced sync pair identifier.
    pub pair_id: String,
    /// Periodic backup interval in seconds (`0` disables timer triggering).
    pub interval_secs: u64,
    /// Trigger debounced backups automatically when local files change.
    pub watch_enabled: bool,
    /// Quiet period (seconds) after local change before running a watched backup.
    pub debounce_secs: u64,
    /// Backup transfer engine (`native` or `rclone`).
    pub engine_backend: BackupEngineBackend,
    /// Minimum number of newest snapshots to keep (must be `>= 1`).
    pub retention_keep_versions: u32,
    /// Maximum snapshot age in days before pruning (`0` = never expire by age).
    pub retention_max_age_days: u32,
    /// Run post-backup integrity verification automatically when `true`.
    pub verify_after_backup: bool,
    /// Maximum retry attempts on transient failure.
    pub max_retries: u32,
    /// Base delay (seconds) for exponential retry backoff.
    pub retry_backoff_secs: u64,
    /// Next scheduled run timestamp (Unix epoch ms).
    pub next_run_at: Option<i64>,
    /// Last successful backup timestamp (Unix epoch ms).
    pub last_success_at: Option<i64>,
    /// Last redacted error message, if any.
    pub last_error: Option<String>,
    /// Number of consecutive failed runs since last success.
    pub consecutive_failures: u32,
    /// Last schedule update timestamp (Unix epoch ms).
    pub updated_at: i64,
}

impl BackupScheduleConfig {
    /// Creates a new schedule with conservative consumer defaults.
    #[must_use]
    pub fn new(pair_id: impl Into<String>, interval_secs: u64) -> Self {
        let now = unix_epoch_ms();
        let next_run_at =
            (interval_secs > 0).then(|| now.saturating_add(secs_to_ms(interval_secs)));
        Self {
            pair_id: pair_id.into(),
            interval_secs,
            watch_enabled: false,
            debounce_secs: DEFAULT_DEBOUNCE_SECS,
            engine_backend: BackupEngineBackend::Native,
            retention_keep_versions: DEFAULT_RETENTION_KEEP_VERSIONS,
            retention_max_age_days: DEFAULT_RETENTION_MAX_AGE_DAYS,
            verify_after_backup: false,
            max_retries: DEFAULT_MAX_RETRIES,
            retry_backoff_secs: DEFAULT_RETRY_BACKOFF_SECS,
            next_run_at,
            last_success_at: None,
            last_error: None,
            consecutive_failures: 0,
            updated_at: now,
        }
    }

    /// Validates schedule bounds before persistence.
    pub fn validate(&self) -> SyncResult<()> {
        if self.pair_id.trim().is_empty() {
            return Err(SyncError::InvalidConfig {
                reason: "schedule pair_id cannot be empty".to_owned(),
            });
        }
        if self.retention_keep_versions == 0 {
            return Err(SyncError::InvalidConfig {
                reason: "retention_keep_versions must be >= 1".to_owned(),
            });
        }
        if self.interval_secs == 0 && !self.watch_enabled {
            return Err(SyncError::InvalidConfig {
                reason: "schedule must enable either a positive interval_secs or watch_enabled"
                    .to_owned(),
            });
        }
        Ok(())
    }

    /// Computes exponential retry backoff delay in milliseconds (capped at 6 hours).
    #[must_use]
    pub fn retry_delay_ms(&self, attempt: u32) -> i64 {
        let shift = attempt.saturating_sub(1).min(8);
        let mult = 1_u64 << shift;
        let secs = self
            .retry_backoff_secs
            .max(5)
            .saturating_mul(mult)
            .min(6 * 3600);
        secs_to_ms(secs)
    }
}

/// Immutable point-in-time recovery snapshot record (`backup_snapshots`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSnapshotRecord {
    /// `UUIDv7` snapshot identifier.
    pub id: String,
    /// Owning sync pair ID.
    pub pair_id: String,
    /// Optional originating `sync_runs.id`.
    pub run_id: Option<String>,
    /// Optional human-readable label.
    pub label: Option<String>,
    /// Number of file entries in the snapshot.
    pub file_count: u64,
    /// Total logical bytes across all files in the snapshot.
    pub total_bytes: u64,
    /// Canonical lowercase hex `BLAKE3` digest computed across sorted manifest rows.
    pub manifest_blake3: String,
    /// Timestamp of last successful verification (Unix epoch ms).
    pub verified_at: Option<i64>,
    /// Snapshot creation timestamp (Unix epoch ms).
    pub created_at: i64,
}

/// Single entry inside a snapshot manifest (`backup_snapshot_entries`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSnapshotEntry {
    /// Owning snapshot ID.
    pub snapshot_id: String,
    /// Normalized forward-slash relative path.
    pub rel_path: String,
    /// Entry kind (`File` or `Directory`).
    pub entry_kind: EntryKind,
    /// Exact byte size for files when known.
    pub size_bytes: Option<u64>,
    /// Last modification timestamp (Unix epoch ms).
    pub modified_at: Option<i64>,
    /// Optional checksum algorithm name (e.g., `"blake3"`).
    pub checksum_kind: Option<String>,
    /// Optional lowercase hex digest.
    pub checksum_value: Option<String>,
    /// Relative path inside the remote backup root where this exact version resides.
    pub storage_rel_path: String,
}

/// Conflict policy applied when restoring files into a destination folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreConflictMode {
    /// Safe default: keep existing file untouched and restore as `<stem>.restored-<ts><ext>`.
    #[default]
    Rename,
    /// Never overwrite existing files; skip them.
    Skip,
    /// Explicitly overwrite existing destination files.
    Overwrite,
}

impl RestoreConflictMode {
    /// Returns the `SQLite` column string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rename => "rename",
            Self::Skip => "skip",
            Self::Overwrite => "overwrite",
        }
    }

    /// Parses a conflict mode string.
    pub fn parse_str(raw: &str) -> SyncResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rename" => Ok(Self::Rename),
            "skip" => Ok(Self::Skip),
            "overwrite" => Ok(Self::Overwrite),
            other => Err(SyncError::InvalidConfig {
                reason: format!(
                    "unknown restore conflict mode '{other}' (expected 'rename', 'skip', or 'overwrite')"
                ),
            }),
        }
    }
}

/// Durable audit log entry for a restore operation (`backup_restore_runs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreRunRecord {
    /// `UUIDv7` restore run ID.
    pub id: String,
    /// Snapshot ID restored from.
    pub snapshot_id: String,
    /// Owning sync pair ID.
    pub pair_id: String,
    /// Destination root directory path.
    pub target_root: String,
    /// Optional subtree/file prefix filter.
    pub path_filter: Option<String>,
    /// Conflict handling policy used.
    pub conflict_mode: RestoreConflictMode,
    /// Final state (`running`, `completed`, `cancelled`, `failed`).
    pub state: String,
    /// Count of restored files.
    pub restored_count: u64,
    /// Count of skipped files.
    pub skipped_count: u64,
    /// Count of failed files.
    pub failed_count: u64,
    /// Total bytes written and verified.
    pub bytes_restored: u64,
    /// Optional error message.
    pub error_message: Option<String>,
    /// Start timestamp (Unix epoch ms).
    pub started_at: i64,
    /// Finish timestamp (Unix epoch ms).
    pub finished_at: Option<i64>,
}

/// `SQLite`-backed persistence store for backup schedules, snapshots, and restores.
#[derive(Debug, Clone)]
pub struct BackupRecoveryStore {
    db_path: PathBuf,
}

impl BackupRecoveryStore {
    /// Creates a store targeting the same `SQLite` database file as `db`.
    #[must_use]
    pub fn from_metadata_db(db: &MetadataDb) -> Self {
        Self {
            db_path: db.path().to_path_buf(),
        }
    }

    /// Creates a store targeting an explicit `SQLite` database path.
    #[must_use]
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
        }
    }

    /// Returns the path to the backing `SQLite` database.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    /// Inserts or updates a backup schedule.
    pub async fn upsert_schedule(&self, sched: &BackupScheduleConfig) -> SyncResult<()> {
        sched.validate()?;
        let sched = sched.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "INSERT INTO backup_schedules (
                    pair_id, interval_secs, watch_enabled, debounce_secs, engine_backend,
                    retention_keep_versions, retention_max_age_days, verify_after_backup,
                    max_retries, retry_backoff_secs, next_run_at, last_success_at,
                    last_error, consecutive_failures, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(pair_id) DO UPDATE SET
                    interval_secs           = excluded.interval_secs,
                    watch_enabled           = excluded.watch_enabled,
                    debounce_secs           = excluded.debounce_secs,
                    engine_backend          = excluded.engine_backend,
                    retention_keep_versions = excluded.retention_keep_versions,
                    retention_max_age_days  = excluded.retention_max_age_days,
                    verify_after_backup     = excluded.verify_after_backup,
                    max_retries             = excluded.max_retries,
                    retry_backoff_secs      = excluded.retry_backoff_secs,
                    next_run_at             = excluded.next_run_at,
                    last_success_at         = COALESCE(excluded.last_success_at, backup_schedules.last_success_at),
                    last_error              = excluded.last_error,
                    consecutive_failures    = excluded.consecutive_failures,
                    updated_at              = excluded.updated_at",
                params![
                    sched.pair_id,
                    to_i64(sched.interval_secs),
                    i64::from(sched.watch_enabled),
                    to_i64(sched.debounce_secs),
                    sched.engine_backend.as_str(),
                    i64::from(sched.retention_keep_versions),
                    i64::from(sched.retention_max_age_days),
                    i64::from(sched.verify_after_backup),
                    i64::from(sched.max_retries),
                    to_i64(sched.retry_backoff_secs),
                    sched.next_run_at,
                    sched.last_success_at,
                    sched.last_error,
                    i64::from(sched.consecutive_failures),
                    sched.updated_at,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Reads the schedule for a single pair, if configured.
    pub async fn get_schedule(&self, pair_id: &str) -> SyncResult<Option<BackupScheduleConfig>> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let row = conn
                .query_row(
                    "SELECT pair_id, interval_secs, watch_enabled, debounce_secs, engine_backend,
                            retention_keep_versions, retention_max_age_days, verify_after_backup,
                            max_retries, retry_backoff_secs, next_run_at, last_success_at,
                            last_error, consecutive_failures, updated_at
                     FROM backup_schedules WHERE pair_id = ?1",
                    params![pair_id],
                    map_schedule_row,
                )
                .optional()
                .map_err(db_err)?;
            row.transpose()
        })
        .await
    }

    /// Lists all configured backup schedules ordered by `pair_id`.
    pub async fn list_schedules(&self) -> SyncResult<Vec<BackupScheduleConfig>> {
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT pair_id, interval_secs, watch_enabled, debounce_secs, engine_backend,
                            retention_keep_versions, retention_max_age_days, verify_after_backup,
                            max_retries, retry_backoff_secs, next_run_at, last_success_at,
                            last_error, consecutive_failures, updated_at
                     FROM backup_schedules ORDER BY pair_id ASC",
                )
                .map_err(db_err)?;
            let rows = stmt.query_map([], map_schedule_row).map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)??);
            }
            Ok(out)
        })
        .await
    }

    /// Removes the automatic schedule for `pair_id` (leaving snapshots and files intact).
    pub async fn delete_schedule(&self, pair_id: &str) -> SyncResult<bool> {
        let pair_id = pair_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let affected = conn
                .execute(
                    "DELETE FROM backup_schedules WHERE pair_id = ?1",
                    params![pair_id],
                )
                .map_err(db_err)?;
            Ok(affected > 0)
        })
        .await
    }

    /// Records a new immutable snapshot and its manifest entries atomically.
    pub async fn insert_snapshot(
        &self,
        snapshot: &BackupSnapshotRecord,
        entries: &[BackupSnapshotEntry],
    ) -> SyncResult<()> {
        let snapshot = snapshot.clone();
        let entries = entries.to_vec();
        let path = self.db_path.clone();
        spawn_db(move || {
            let mut conn = open_writer(&path)?;
            let tx = conn.transaction().map_err(db_err)?;
            tx.execute(
                "INSERT INTO backup_snapshots (
                    id, pair_id, run_id, label, file_count, total_bytes,
                    manifest_blake3, verified_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    snapshot.id,
                    snapshot.pair_id,
                    snapshot.run_id,
                    snapshot.label,
                    to_i64(snapshot.file_count),
                    to_i64(snapshot.total_bytes),
                    snapshot.manifest_blake3,
                    snapshot.verified_at,
                    snapshot.created_at,
                ],
            )
            .map_err(db_err)?;
            {
                let mut stmt = tx
                    .prepare_cached(
                        "INSERT INTO backup_snapshot_entries (
                            snapshot_id, rel_path, entry_kind, size_bytes, modified_at,
                            checksum_kind, checksum_value, storage_rel_path
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    )
                    .map_err(db_err)?;
                for e in &entries {
                    let kind = match e.entry_kind {
                        EntryKind::Directory => "dir",
                        _ => "file",
                    };
                    stmt.execute(params![
                        e.snapshot_id,
                        e.rel_path,
                        kind,
                        e.size_bytes.and_then(|v| i64::try_from(v).ok()),
                        e.modified_at,
                        e.checksum_kind,
                        e.checksum_value,
                        e.storage_rel_path,
                    ])
                    .map_err(db_err)?;
                }
            }
            tx.commit().map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Loads a snapshot record by ID.
    pub async fn get_snapshot(
        &self,
        snapshot_id: &str,
    ) -> SyncResult<Option<BackupSnapshotRecord>> {
        let snapshot_id = snapshot_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let row = conn
                .query_row(
                    "SELECT id, pair_id, run_id, label, file_count, total_bytes,
                            manifest_blake3, verified_at, created_at
                     FROM backup_snapshots WHERE id = ?1",
                    params![snapshot_id],
                    map_snapshot_row,
                )
                .optional()
                .map_err(db_err)?;
            Ok(row)
        })
        .await
    }

    /// Lists snapshots for `pair_id` ordered newest first.
    pub async fn list_snapshots(
        &self,
        pair_id: &str,
        limit: usize,
    ) -> SyncResult<Vec<BackupSnapshotRecord>> {
        let pair_id = pair_id.to_owned();
        let capped = i64::try_from(limit.clamp(1, 1000)).unwrap_or(100);
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, pair_id, run_id, label, file_count, total_bytes,
                            manifest_blake3, verified_at, created_at
                     FROM backup_snapshots
                     WHERE pair_id = ?1
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?2",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id, capped], map_snapshot_row)
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)?);
            }
            Ok(out)
        })
        .await
    }

    /// Loads all manifest entries for `snapshot_id` sorted by `rel_path`.
    pub async fn load_snapshot_entries(
        &self,
        snapshot_id: &str,
    ) -> SyncResult<Vec<BackupSnapshotEntry>> {
        let snapshot_id = snapshot_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT snapshot_id, rel_path, entry_kind, size_bytes, modified_at,
                            checksum_kind, checksum_value, storage_rel_path
                     FROM backup_snapshot_entries
                     WHERE snapshot_id = ?1
                     ORDER BY rel_path ASC",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![snapshot_id], map_snapshot_entry_row)
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)?);
            }
            Ok(out)
        })
        .await
    }

    /// Marks `snapshot_id` as verified at `verified_at`.
    pub async fn mark_snapshot_verified(
        &self,
        snapshot_id: &str,
        verified_at: i64,
    ) -> SyncResult<()> {
        let snapshot_id = snapshot_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "UPDATE backup_snapshots SET verified_at = ?2 WHERE id = ?1",
                params![snapshot_id, verified_at],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Deletes a snapshot catalog record (cascading to its manifest entries).
    pub async fn delete_snapshot(&self, snapshot_id: &str) -> SyncResult<bool> {
        let snapshot_id = snapshot_id.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let affected = conn
                .execute(
                    "DELETE FROM backup_snapshots WHERE id = ?1",
                    params![snapshot_id],
                )
                .map_err(db_err)?;
            Ok(affected > 0)
        })
        .await
    }

    /// Returns all recorded point-in-time versions of a specific relative file path
    /// across snapshots for `pair_id`, newest first.
    pub async fn list_file_versions(
        &self,
        pair_id: &str,
        rel_path: &str,
    ) -> SyncResult<Vec<(BackupSnapshotRecord, BackupSnapshotEntry)>> {
        let pair_id = pair_id.to_owned();
        let rel_path = rel_path.to_owned();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT s.id, s.pair_id, s.run_id, s.label, s.file_count, s.total_bytes,
                            s.manifest_blake3, s.verified_at, s.created_at,
                            e.snapshot_id, e.rel_path, e.entry_kind, e.size_bytes, e.modified_at,
                            e.checksum_kind, e.checksum_value, e.storage_rel_path
                     FROM backup_snapshot_entries e
                     INNER JOIN backup_snapshots s ON s.id = e.snapshot_id
                     WHERE s.pair_id = ?1 AND e.rel_path = ?2 AND e.entry_kind = 'file'
                     ORDER BY s.created_at DESC, s.id DESC",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id, rel_path], |row| {
                    let snap = BackupSnapshotRecord {
                        id: row.get(0)?,
                        pair_id: row.get(1)?,
                        run_id: row.get(2)?,
                        label: row.get(3)?,
                        file_count: read_u64(row.get(4)?),
                        total_bytes: read_u64(row.get(5)?),
                        manifest_blake3: row.get(6)?,
                        verified_at: row.get(7)?,
                        created_at: row.get(8)?,
                    };
                    let size_opt: Option<i64> = row.get(12)?;
                    let entry = BackupSnapshotEntry {
                        snapshot_id: row.get(9)?,
                        rel_path: row.get(10)?,
                        entry_kind: EntryKind::File,
                        size_bytes: size_opt.and_then(|v| u64::try_from(v).ok()),
                        modified_at: row.get(13)?,
                        checksum_kind: row.get(14)?,
                        checksum_value: row.get(15)?,
                        storage_rel_path: row.get(16)?,
                    };
                    Ok((snap, entry))
                })
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)?);
            }
            Ok(out)
        })
        .await
    }

    /// Lists all backup schedules whose `next_run_at` is overdue (`<= now_ms`)
    /// for honest missed-schedule detection on startup/resume.
    pub async fn list_overdue_schedules(
        &self,
        now_ms: i64,
    ) -> SyncResult<Vec<BackupScheduleConfig>> {
        let all = self.list_schedules().await?;
        Ok(all
            .into_iter()
            .filter(|s| s.next_run_at.is_some_and(|next| next <= now_ms))
            .collect())
    }

    /// Inserts a restore audit log record.
    pub async fn insert_restore_run(&self, run: &RestoreRunRecord) -> SyncResult<()> {
        let run = run.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "INSERT INTO backup_restore_runs (
                    id, snapshot_id, pair_id, target_root, path_filter, conflict_mode,
                    state, restored_count, skipped_count, failed_count, bytes_restored,
                    error_message, started_at, finished_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    run.id,
                    run.snapshot_id,
                    run.pair_id,
                    run.target_root,
                    run.path_filter,
                    run.conflict_mode.as_str(),
                    run.state,
                    to_i64(run.restored_count),
                    to_i64(run.skipped_count),
                    to_i64(run.failed_count),
                    to_i64(run.bytes_restored),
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

    /// Updates a restore audit log record on completion or failure.
    pub async fn finish_restore_run(&self, run: &RestoreRunRecord) -> SyncResult<()> {
        let run = run.clone();
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            conn.execute(
                "UPDATE backup_restore_runs
                 SET state          = ?2,
                     restored_count = ?3,
                     skipped_count  = ?4,
                     failed_count   = ?5,
                     bytes_restored = ?6,
                     error_message  = ?7,
                     finished_at    = ?8
                 WHERE id = ?1",
                params![
                    run.id,
                    run.state,
                    to_i64(run.restored_count),
                    to_i64(run.skipped_count),
                    to_i64(run.failed_count),
                    to_i64(run.bytes_restored),
                    run.error_message,
                    run.finished_at,
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    /// Lists recent restore audit logs for `pair_id`, newest first.
    pub async fn list_restore_runs(
        &self,
        pair_id: &str,
        limit: usize,
    ) -> SyncResult<Vec<RestoreRunRecord>> {
        let pair_id = pair_id.to_owned();
        let capped = i64::try_from(limit.clamp(1, 1000)).unwrap_or(50);
        let path = self.db_path.clone();
        spawn_db(move || {
            let conn = open_writer(&path)?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, snapshot_id, pair_id, target_root, path_filter, conflict_mode,
                            state, restored_count, skipped_count, failed_count, bytes_restored,
                            error_message, started_at, finished_at
                     FROM backup_restore_runs
                     WHERE pair_id = ?1
                     ORDER BY started_at DESC, id DESC
                     LIMIT ?2",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pair_id, capped], map_restore_row)
                .map_err(db_err)?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item.map_err(db_err)??);
            }
            Ok(out)
        })
        .await
    }
}

/// Converts seconds to milliseconds without overflow.
#[must_use]
pub fn secs_to_ms(secs: u64) -> i64 {
    i64::try_from(secs.saturating_mul(1000)).unwrap_or(i64::MAX)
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

fn map_schedule_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<BackupScheduleConfig>> {
    let pair_id: String = row.get(0)?;
    let interval_secs: i64 = row.get(1)?;
    let watch_enabled: i64 = row.get(2)?;
    let debounce_secs: i64 = row.get(3)?;
    let backend_raw: String = row.get(4)?;
    let keep: i64 = row.get(5)?;
    let max_age: i64 = row.get(6)?;
    let verify: i64 = row.get(7)?;
    let max_retries: i64 = row.get(8)?;
    let retry_backoff: i64 = row.get(9)?;
    let next_run_at: Option<i64> = row.get(10)?;
    let last_success_at: Option<i64> = row.get(11)?;
    let last_error: Option<String> = row.get(12)?;
    let consecutive_failures: i64 = row.get(13)?;
    let updated_at: i64 = row.get(14)?;

    Ok((|| {
        let engine_backend = BackupEngineBackend::parse_str(&backend_raw)?;
        Ok(BackupScheduleConfig {
            pair_id,
            interval_secs: read_u64(interval_secs),
            watch_enabled: watch_enabled != 0,
            debounce_secs: read_u64(debounce_secs),
            engine_backend,
            retention_keep_versions: u32::try_from(keep.max(1))
                .unwrap_or(DEFAULT_RETENTION_KEEP_VERSIONS),
            retention_max_age_days: u32::try_from(max_age.max(0)).unwrap_or(0),
            verify_after_backup: verify != 0,
            max_retries: u32::try_from(max_retries.max(0)).unwrap_or(DEFAULT_MAX_RETRIES),
            retry_backoff_secs: read_u64(retry_backoff),
            next_run_at,
            last_success_at,
            last_error,
            consecutive_failures: u32::try_from(consecutive_failures.max(0)).unwrap_or(0),
            updated_at,
        })
    })())
}

fn map_snapshot_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BackupSnapshotRecord> {
    Ok(BackupSnapshotRecord {
        id: row.get(0)?,
        pair_id: row.get(1)?,
        run_id: row.get(2)?,
        label: row.get(3)?,
        file_count: read_u64(row.get(4)?),
        total_bytes: read_u64(row.get(5)?),
        manifest_blake3: row.get(6)?,
        verified_at: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_snapshot_entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BackupSnapshotEntry> {
    let kind_raw: String = row.get(2)?;
    let entry_kind = if kind_raw == "dir" {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let size_opt: Option<i64> = row.get(3)?;
    Ok(BackupSnapshotEntry {
        snapshot_id: row.get(0)?,
        rel_path: row.get(1)?,
        entry_kind,
        size_bytes: size_opt.and_then(|v| u64::try_from(v).ok()),
        modified_at: row.get(4)?,
        checksum_kind: row.get(5)?,
        checksum_value: row.get(6)?,
        storage_rel_path: row.get(7)?,
    })
}

fn map_restore_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncResult<RestoreRunRecord>> {
    let conflict_raw: String = row.get(5)?;
    let id: String = row.get(0)?;
    let snapshot_id: String = row.get(1)?;
    let pair_id: String = row.get(2)?;
    let target_root: String = row.get(3)?;
    let path_filter: Option<String> = row.get(4)?;
    let state: String = row.get(6)?;
    let restored_count: i64 = row.get(7)?;
    let skipped_count: i64 = row.get(8)?;
    let failed_count: i64 = row.get(9)?;
    let bytes_restored: i64 = row.get(10)?;
    let error_message: Option<String> = row.get(11)?;
    let started_at: i64 = row.get(12)?;
    let finished_at: Option<i64> = row.get(13)?;

    Ok((|| {
        let conflict_mode = RestoreConflictMode::parse_str(&conflict_raw)?;
        Ok(RestoreRunRecord {
            id,
            snapshot_id,
            pair_id,
            target_root,
            path_filter,
            conflict_mode,
            state,
            restored_count: read_u64(restored_count),
            skipped_count: read_u64(skipped_count),
            failed_count: read_u64(failed_count),
            bytes_restored: read_u64(bytes_restored),
            error_message,
            started_at,
            finished_at,
        })
    })())
}
