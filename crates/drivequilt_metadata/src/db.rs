//! `SQLite` WAL database handle with dedicated single-writer thread,
//! concurrent read-only connections, and corruption quarantine/recovery.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

use rusqlite::{Connection, OpenFlags, params};
use tokio::sync::oneshot;

use crate::content::{
    RemovedIndexedFile, VerifiedContent, VerifiedTransferEntry, VerifiedTransferRegistration,
    exec_record_verified_content, exec_register_verified_transfer, exec_remove_indexed_file,
    exec_set_copy_protected,
};
use crate::error::{MetadataError, MetadataResult};
use crate::migrations::{apply_migrations, unix_epoch_ms};
use crate::models::{
    AccountRecord, DbStats, DiskUsageSnapshot, EntryRecord, TransferJobRecord, TransferJobState,
};
use crate::transfers::{
    exec_claim_next_job, exec_clear_finished, exec_control_job, exec_enqueue_batch,
    exec_enqueue_job, exec_recover_interrupted, exec_update_job, map_transfer_row,
};

const WRITER_QUEUE_BOUND: usize = 64;

enum WriteCmd {
    EnqueueTransferBatch {
        jobs: Vec<TransferJobRecord>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    InvalidateContent {
        entry_id: i64,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    RecordVerifiedContent {
        content: Box<VerifiedContent>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    RegisterVerifiedTransfer {
        entry: Box<VerifiedTransferEntry>,
        reply: oneshot::Sender<MetadataResult<VerifiedTransferRegistration>>,
    },
    RemoveIndexedFile {
        target: RemovedIndexedFile,
        reply: oneshot::Sender<MetadataResult<u64>>,
    },
    SetCopyProtected {
        entry_id: i64,
        protected: bool,
        note: Option<String>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    UpsertAccount {
        account: Box<AccountRecord>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    UpdateAccountHealth {
        account_id: String,
        health_state: String,
        last_sync_at: Option<i64>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    UpsertEntriesBatch {
        entries: Vec<EntryRecord>,
        reply: oneshot::Sender<MetadataResult<u64>>,
    },
    PruneStaleEntries {
        account_id: String,
        older_than_ms: i64,
        reply: oneshot::Sender<MetadataResult<u64>>,
    },
    BeginIndexRun {
        run_id: String,
        account_id: String,
        mode: String,
        started_at: i64,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    UpdateIndexRun {
        run_id: String,
        state: String,
        entries_seen: u64,
        entries_written: u64,
        bytes_scanned: u64,
        cursor_json: Option<String>,
        error_message: Option<String>,
        finished_at: Option<i64>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    EnqueueTransferJob {
        job: Box<TransferJobRecord>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    ClaimNextTransferJob {
        now_ms: i64,
        reply: oneshot::Sender<MetadataResult<Option<TransferJobRecord>>>,
    },
    UpdateTransferJob {
        job_id: String,
        state: TransferJobState,
        total_bytes: Option<u64>,
        transferred_bytes: u64,
        expected_hash: Option<String>,
        error_message: Option<String>,
        retry_count: u32,
        next_retry_at: Option<i64>,
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    RecoverInterruptedJobs {
        max_retries: u32,
        now_ms: i64,
        reply: oneshot::Sender<MetadataResult<u64>>,
    },
    ControlTransferJob {
        job_id: String,
        target_state: TransferJobState,
        reply: oneshot::Sender<MetadataResult<bool>>,
    },
    ClearFinishedTransferJobs {
        reply: oneshot::Sender<MetadataResult<u64>>,
    },
    CheckpointTruncate {
        reply: oneshot::Sender<MetadataResult<()>>,
    },
    Shutdown {
        reply: oneshot::Sender<MetadataResult<()>>,
    },
}

/// Thread-safe handle to the `DriveQuilt` `SQLite` WAL metadata database.
///
/// Writes are serialized on a single dedicated OS thread (bounded channel) so
/// Tokio worker threads never block on `SQLite` disk I/O. Readers open
/// independent `SQLITE_OPEN_READ_ONLY` connections that execute concurrently
/// with writes under WAL mode.
#[derive(Clone)]
pub struct MetadataDb {
    path: PathBuf,
    writer_tx: SyncSender<WriteCmd>,
    schema_version: i64,
    // Kept wrapped in Arc<Mutex<Option<JoinHandle<()>>>> solely so explicit close can join.
    _keep_alive: std::sync::Arc<()>,
}

/// Returned by [`MetadataDb::open_with_recovery`] when corruption was detected and quarantined.
pub struct OpenReport {
    /// Active healthy database handle.
    pub db: MetadataDb,
    /// Path where a corrupt database was moved (if recovery occurred).
    pub quarantined_path: Option<PathBuf>,
}

impl MetadataDb {
    /// Reads known and unknown pending capacity commitments from the durable queue.
    pub async fn pending_transfer_allocation(
        &self,
        account_label: String,
    ) -> MetadataResult<crate::PendingTransferAllocation> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let mut statement = conn.prepare("SELECT total_bytes, transferred_bytes FROM transfer_jobs
                WHERE dst_account_id = ?1 AND state IN ('queued', 'running', 'paused', 'verifying')")?;
            let rows = statement.query_map([account_label], |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, i64>(1)?)))?;
            let mut allocation = crate::PendingTransferAllocation::default();
            for row in rows {
                let (total, transferred) = row?;
                let transferred = u64::try_from(transferred).map_err(|_| MetadataError::Unsupported("negative transfer progress in the journal".to_owned()))?;
                if let Some(total) = total {
                    let total = u64::try_from(total).map_err(|_| MetadataError::Unsupported("negative transfer size in the journal".to_owned()))?;
                    allocation.known_bytes = allocation.known_bytes.checked_add(total.saturating_sub(transferred))
                        .ok_or_else(|| MetadataError::Unsupported("pending transfer allocation exceeds the supported range".to_owned()))?;
                } else { allocation.unknown_size_jobs = allocation.unknown_size_jobs.saturating_add(1); }
            }
            Ok(allocation)
        }).await.map_err(|error| MetadataError::Unsupported(format!("allocation reader failed: {error}")))?
    }
    /// Atomically queues a bounded copy-plan batch, or queues none on any failure.
    pub async fn enqueue_transfer_batch(&self, jobs: Vec<TransferJobRecord>) -> MetadataResult<()> {
        if jobs.is_empty() || jobs.len() > 32 {
            return Err(MetadataError::Unsupported(
                "copy-plan batches require 1 to 32 jobs".to_owned(),
            ));
        }
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::EnqueueTransferBatch { jobs, reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    pub(crate) async fn invalidate_content(&self, entry_id: i64) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::InvalidateContent { entry_id, reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    pub(crate) async fn record_verified_content(
        &self,
        content: VerifiedContent,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::RecordVerifiedContent {
            content: Box::new(content),
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    pub(crate) async fn register_verified_transfer_cmd(
        &self,
        entry: VerifiedTransferEntry,
    ) -> MetadataResult<VerifiedTransferRegistration> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::RegisterVerifiedTransfer {
            entry: Box::new(entry),
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    pub(crate) async fn remove_indexed_file_cmd(
        &self,
        target: RemovedIndexedFile,
    ) -> MetadataResult<u64> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::RemoveIndexedFile { target, reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    pub(crate) async fn set_copy_protected_cmd(
        &self,
        entry_id: i64,
        protected: bool,
        note: Option<String>,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::SetCopyProtected {
            entry_id,
            protected,
            note,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }
    /// Opens (or creates) a WAL metadata database at `path` and runs migrations.
    ///
    /// When `run_quick_check` is `true`, executes `PRAGMA quick_check(1)` on open.
    pub fn open(path: impl AsRef<Path>, run_quick_check: bool) -> MetadataResult<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| MetadataError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let (conn, schema_version) = init_writer_connection(&path_buf, run_quick_check)?;
        let (tx, rx) = mpsc::sync_channel::<WriteCmd>(WRITER_QUEUE_BOUND);
        let _handle: JoinHandle<()> = std::thread::Builder::new()
            .name("drivequilt-sqlite-writer".to_owned())
            .spawn(move || run_writer_loop(conn, &rx))
            .map_err(|source| MetadataError::Io {
                path: path_buf.clone(),
                source,
            })?;

        Ok(Self {
            path: path_buf,
            writer_tx: tx,
            schema_version,
            _keep_alive: std::sync::Arc::new(()),
        })
    }

    /// Opens `path`, verifying integrity with `PRAGMA quick_check(1)`.
    ///
    /// If the database is corrupt, renames it (plus `-wal` and `-shm`) to a
    /// timestamped `.corrupt-<epoch>` file for forensic preservation and creates
    /// a fresh healthy database. Never silently deletes user files.
    pub fn open_with_recovery(path: impl AsRef<Path>) -> MetadataResult<OpenReport> {
        let path_buf = path.as_ref().to_path_buf();
        match Self::open(&path_buf, true) {
            Ok(db) => Ok(OpenReport {
                db,
                quarantined_path: None,
            }),
            Err(MetadataError::Corrupt { .. }) => {
                let quarantined = quarantine_corrupt_db(&path_buf)?;
                let db = Self::open(&path_buf, true)?;
                Ok(OpenReport {
                    db,
                    quarantined_path: Some(quarantined),
                })
            }
            Err(MetadataError::Sqlite(sql_err)) if is_corruption_error(&sql_err) => {
                let quarantined = quarantine_corrupt_db(&path_buf)?;
                let db = Self::open(&path_buf, true)?;
                Ok(OpenReport {
                    db,
                    quarantined_path: Some(quarantined),
                })
            }
            Err(other) => Err(other),
        }
    }

    /// Returns the filesystem path of the main `SQLite` database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the applied schema migration version.
    #[must_use]
    pub const fn schema_version(&self) -> i64 {
        self.schema_version
    }

    /// Opens a fresh concurrent read-only `SQLite` connection tuned for search and browsing.
    pub fn open_reader(&self) -> MetadataResult<Connection> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&self.path, flags)?;
        conn.execute_batch(
            "PRAGMA query_only = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA cache_size = -16384;
             PRAGMA temp_store = MEMORY;",
        )?;
        Ok(conn)
    }

    /// Inserts or updates a non-secret account record.
    pub async fn upsert_account(&self, account: AccountRecord) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::UpsertAccount {
            account: Box::new(account),
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Updates an account's health state and optional last sync timestamp.
    pub async fn update_account_health(
        &self,
        account_id: String,
        health_state: String,
        last_sync_at: Option<i64>,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::UpdateAccountHealth {
            account_id,
            health_state,
            last_sync_at,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Upserts a batch of entries inside a single atomic `SQLite` transaction.
    pub async fn upsert_entries_batch(&self, entries: Vec<EntryRecord>) -> MetadataResult<u64> {
        if entries.is_empty() {
            return Ok(0);
        }
        // Check the entire batch before enqueueing it: a digest and its algorithm
        // form one value, never two independently replaceable fields.
        for entry in &entries {
            match (&entry.checksum_kind, &entry.checksum_value) {
                (None, None) => {}
                (Some(kind), Some(value)) if !kind.is_empty() && !value.is_empty() => {}
                _ => return Err(MetadataError::InvalidChecksum),
            }
        }
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::UpsertEntriesBatch { entries, reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Deletes entries belonging to `account_id` whose `indexed_at < older_than_ms`.
    ///
    /// Call ONLY after a full, error-free, uncancelled scan of that account!
    pub async fn prune_stale_entries(
        &self,
        account_id: String,
        older_than_ms: i64,
    ) -> MetadataResult<u64> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::PruneStaleEntries {
            account_id,
            older_than_ms,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Records the start of a new durable indexing run checkpoint.
    pub async fn begin_index_run(
        &self,
        run_id: String,
        account_id: String,
        mode: String,
        started_at: i64,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::BeginIndexRun {
            run_id,
            account_id,
            mode,
            started_at,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Updates checkpoint counters, pending cursor queue, and state for an indexing run.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_index_run(
        &self,
        run_id: String,
        state: String,
        entries_seen: u64,
        entries_written: u64,
        bytes_scanned: u64,
        cursor_json: Option<String>,
        error_message: Option<String>,
        finished_at: Option<i64>,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::UpdateIndexRun {
            run_id,
            state,
            entries_seen,
            entries_written,
            bytes_scanned,
            cursor_json,
            error_message,
            finished_at,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Truncates WAL back into the main database file for clean shutdown or sizing.
    pub async fn checkpoint_truncate(&self) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::CheckpointTruncate { reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Gracefully flushes pending writes and stops the dedicated writer thread.
    pub async fn close(&self) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        if self.writer_tx.send(WriteCmd::Shutdown { reply }).is_err() {
            return Ok(());
        }
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Lists all recorded accounts (works offline without contacting any provider).
    pub async fn list_accounts(&self) -> MetadataResult<Vec<AccountRecord>> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let mut stmt = conn.prepare(
                "SELECT id, provider_kind, label, display_name, root_locator, volume_uuid,
                        capabilities, quota_total, quota_used, quota_shared, health_state,
                        priority, last_sync_at, change_cursor, created_at
                 FROM accounts ORDER BY label ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                let cap_json: String = row.get(6)?;
                let capabilities = serde_json::from_str(&cap_json).unwrap_or_default();
                Ok(AccountRecord {
                    id: row.get(0)?,
                    provider_kind: row.get(1)?,
                    label: row.get(2)?,
                    display_name: row.get(3)?,
                    root_locator: row.get(4)?,
                    volume_uuid: row.get(5)?,
                    capabilities,
                    quota_total: row
                        .get::<_, Option<i64>>(7)?
                        .and_then(|v| u64::try_from(v).ok()),
                    quota_used: row
                        .get::<_, Option<i64>>(8)?
                        .and_then(|v| u64::try_from(v).ok()),
                    quota_shared: row.get::<_, i64>(9)? != 0,
                    health_state: row.get(10)?,
                    priority: row.get(11)?,
                    last_sync_at: row.get(12)?,
                    change_cursor: row.get(13)?,
                    created_at: row.get(14)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
        .map_err(|e| MetadataError::NotFound(format!("reader task failed: {e}")))?
    }

    /// Lists indexed children of a directory purely from `SQLite` (offline-capable).
    pub async fn list_children_offline(
        &self,
        account_label: String,
        parent_key: String,
        include_trashed: bool,
        limit: usize,
        offset: usize,
    ) -> MetadataResult<Vec<EntryRecord>> {
        let db = self.clone();
        let capped_limit = i64::try_from(limit.clamp(1, 1000)).unwrap_or(100);
        let offset_i64 = i64::try_from(offset).unwrap_or(0);
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let mut stmt = conn.prepare(
                "SELECT e.id, e.account_id, e.native_id, e.parent_key, e.name, e.name_folded,
                        e.logical_path, e.entry_kind, e.size_bytes, e.mime_type, e.extension,
                        e.modified_at, e.checksum_kind, e.checksum_value, e.is_trashed,
                        e.is_shared, e.indexed_at
                 FROM entries e
                 JOIN accounts a ON a.id = e.account_id
                 WHERE a.label = ?1
                   AND e.parent_key = ?2
                   AND (?3 = 1 OR e.is_trashed = 0)
                 ORDER BY CASE e.entry_kind WHEN 'dir' THEN 0 ELSE 1 END, e.name_folded ASC
                 LIMIT ?4 OFFSET ?5",
            )?;
            let trashed_flag = i64::from(include_trashed);
            let rows = stmt.query_map(
                params![
                    account_label,
                    parent_key,
                    trashed_flag,
                    capped_limit,
                    offset_i64
                ],
                map_entry_row,
            )?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
        .map_err(|e| MetadataError::NotFound(format!("reader task failed: {e}")))?
    }

    /// Computes aggregate database statistics and on-disk footprint.
    pub async fn stats(&self) -> MetadataResult<DbStats> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let account_count: u64 =
                conn.query_row("SELECT COUNT(*) FROM accounts", [], read_u64)?;
            let offline_account_count: u64 = conn.query_row(
                "SELECT COUNT(*) FROM accounts WHERE health_state != 'online'",
                [],
                read_u64,
            )?;
            let (total_entries, file_count, dir_count, virtual_doc_count, trashed_count, total_indexed_bytes): (
                u64,
                u64,
                u64,
                u64,
                u64,
                u64,
            ) = conn.query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN entry_kind = 'file' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN entry_kind = 'dir' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN entry_kind = 'virtual_doc' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN is_trashed = 1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN entry_kind = 'file' AND is_trashed = 0 THEN COALESCE(size_bytes, 0) ELSE 0 END), 0)
                 FROM entries",
                [],
                |row| {
                    Ok((
                        read_col_u64(row, 0)?,
                        read_col_u64(row, 1)?,
                        read_col_u64(row, 2)?,
                        read_col_u64(row, 3)?,
                        read_col_u64(row, 4)?,
                        read_col_u64(row, 5)?,
                    ))
                },
            )?;
            let duplicate_size_groups: u64 = conn.query_row(
                "SELECT COUNT(*) FROM (
                    SELECT size_bytes FROM entries
                    WHERE entry_kind = 'file' AND is_trashed = 0 AND size_bytes > 0
                    GROUP BY size_bytes HAVING COUNT(*) >= 2
                )",
                [],
                read_u64,
            )?;
            Ok(DbStats {
                schema_version: db.schema_version,
                account_count,
                offline_account_count,
                total_entries,
                file_count,
                dir_count,
                virtual_doc_count,
                trashed_count,
                total_indexed_bytes,
                duplicate_size_groups,
                disk_usage: disk_usage_for(&db.path),
            })
        })
        .await
        .map_err(|e| MetadataError::NotFound(format!("stats task failed: {e}")))?
    }

    /// Reads the current on-disk sizes of the `.db`, `-wal`, and `-shm` files.
    #[must_use]
    pub fn disk_usage(&self) -> DiskUsageSnapshot {
        disk_usage_for(&self.path)
    }

    /// Durably enqueues a transfer job into `transfer_jobs`.
    pub async fn enqueue_transfer_job(&self, job: TransferJobRecord) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::EnqueueTransferJob {
            job: Box::new(job),
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Atomically claims the oldest ready `queued` transfer job and marks it `running`.
    pub async fn claim_next_transfer_job(
        &self,
        now_ms: i64,
    ) -> MetadataResult<Option<TransferJobRecord>> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::ClaimNextTransferJob { now_ms, reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Updates state, byte counters, verified hash, retry count, and error for a transfer job.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_transfer_job(
        &self,
        job_id: String,
        state: TransferJobState,
        total_bytes: Option<u64>,
        transferred_bytes: u64,
        expected_hash: Option<String>,
        error_message: Option<String>,
        retry_count: u32,
        next_retry_at: Option<i64>,
    ) -> MetadataResult<()> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::UpdateTransferJob {
            job_id,
            state,
            total_bytes,
            transferred_bytes,
            expected_hash,
            error_message,
            retry_count,
            next_retry_at,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Recovers interrupted `running`/`verifying` jobs safely on startup.
    pub async fn recover_interrupted_jobs(
        &self,
        max_retries: u32,
        now_ms: i64,
    ) -> MetadataResult<u64> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::RecoverInterruptedJobs {
            max_retries,
            now_ms,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Applies a pause/resume/cancel/retry transition to a job.
    pub async fn control_transfer_job(
        &self,
        job_id: String,
        target_state: TransferJobState,
    ) -> MetadataResult<bool> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::ControlTransferJob {
            job_id,
            target_state,
            reply,
        })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Deletes terminal (`completed`, `failed`, `cancelled`) jobs from `transfer_jobs`.
    pub async fn clear_finished_transfer_jobs(&self) -> MetadataResult<u64> {
        let (reply, rx) = oneshot::channel();
        self.send_cmd(WriteCmd::ClearFinishedTransferJobs { reply })?;
        rx.await.map_err(|_| MetadataError::WriterClosed)?
    }

    /// Retrieves a single transfer job by ID (read-only).
    pub async fn get_transfer_job(
        &self,
        job_id: String,
    ) -> MetadataResult<Option<TransferJobRecord>> {
        use rusqlite::OptionalExtension;
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let job = conn
                .query_row(
                    "SELECT id, op_kind, state, src_account_id, src_locator, dst_account_id,
                            dst_locator, total_bytes, transferred_bytes, resume_token,
                            expected_hash, error_message, retry_count, next_retry_at,
                            routing_reason, created_at, updated_at
                     FROM transfer_jobs WHERE id = ?1",
                    params![job_id],
                    map_transfer_row,
                )
                .optional()?;
            Ok(job)
        })
        .await
        .map_err(|e| MetadataError::NotFound(format!("reader task failed: {e}")))?
    }

    /// Lists transfer jobs optionally filtered by lifecycle state.
    pub async fn list_transfer_jobs(
        &self,
        state_filter: Option<TransferJobState>,
        limit: usize,
    ) -> MetadataResult<Vec<TransferJobRecord>> {
        let db = self.clone();
        let capped = i64::try_from(limit.clamp(1, 1000)).unwrap_or(100);
        tokio::task::spawn_blocking(move || {
            let conn = db.open_reader()?;
            let mut out = Vec::new();
            if let Some(st) = state_filter {
                let mut stmt = conn.prepare(
                    "SELECT id, op_kind, state, src_account_id, src_locator, dst_account_id,
                            dst_locator, total_bytes, transferred_bytes, resume_token,
                            expected_hash, error_message, retry_count, next_retry_at,
                            routing_reason, created_at, updated_at
                     FROM transfer_jobs WHERE state = ?1
                     ORDER BY created_at DESC, id DESC LIMIT ?2",
                )?;
                for row in stmt.query_map(params![st.as_str(), capped], map_transfer_row)? {
                    out.push(row?);
                }
            } else {
                let mut stmt = conn.prepare(
                    "SELECT id, op_kind, state, src_account_id, src_locator, dst_account_id,
                            dst_locator, total_bytes, transferred_bytes, resume_token,
                            expected_hash, error_message, retry_count, next_retry_at,
                            routing_reason, created_at, updated_at
                     FROM transfer_jobs
                     ORDER BY created_at DESC, id DESC LIMIT ?1",
                )?;
                for row in stmt.query_map(params![capped], map_transfer_row)? {
                    out.push(row?);
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| MetadataError::NotFound(format!("reader task failed: {e}")))?
    }

    fn send_cmd(&self, cmd: WriteCmd) -> MetadataResult<()> {
        self.writer_tx
            .send(cmd)
            .map_err(|_| MetadataError::WriterClosed)
    }
}

fn init_writer_connection(path: &Path, run_quick_check: bool) -> MetadataResult<(Connection, i64)> {
    let mut conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -65536;",
    )?;

    if run_quick_check {
        let check: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if !check.eq_ignore_ascii_case("ok") {
            return Err(MetadataError::Corrupt {
                path: path.to_path_buf(),
                detail: check,
            });
        }
    }

    let version = apply_migrations(&mut conn)?;
    Ok((conn, version))
}

fn is_corruption_error(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(ffi, _)
            if ffi.code == rusqlite::ErrorCode::DatabaseCorrupt
                || ffi.code == rusqlite::ErrorCode::NotADatabase
    )
}

fn quarantine_corrupt_db(path: &Path) -> MetadataResult<PathBuf> {
    let stamp = unix_epoch_ms();
    let base_name = path.file_name().map_or_else(
        || "metadata.db".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let quarantined = path.with_file_name(format!("{base_name}.corrupt-{stamp}"));
    if path.exists() {
        std::fs::rename(path, &quarantined).map_err(|source| MetadataError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    for suffix in ["-wal", "-shm"] {
        let sidecar = sidecar_path(path, suffix);
        if sidecar.exists() {
            let dst = sidecar_path(&quarantined, suffix);
            if let Err(err) = std::fs::rename(&sidecar, &dst) {
                tracing::warn!(
                    sidecar = %sidecar.display(),
                    error = %err,
                    "failed to quarantine SQLite sidecar file"
                );
            }
        }
    }
    Ok(quarantined)
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn disk_usage_for(path: &Path) -> DiskUsageSnapshot {
    DiskUsageSnapshot {
        db_bytes: std::fs::metadata(path).map_or(0, |m| m.len()),
        wal_bytes: std::fs::metadata(sidecar_path(path, "-wal")).map_or(0, |m| m.len()),
        shm_bytes: std::fs::metadata(sidecar_path(path, "-shm")).map_or(0, |m| m.len()),
    }
}

fn run_writer_loop(mut conn: Connection, rx: &mpsc::Receiver<WriteCmd>) {
    while let Ok(cmd) = rx.recv() {
        if !dispatch_writer_cmd(&mut conn, cmd) {
            break;
        }
    }
}

fn dispatch_content_cmd(conn: &mut Connection, cmd: WriteCmd) -> Option<WriteCmd> {
    match cmd {
        WriteCmd::InvalidateContent { entry_id, reply } => {
            let result = conn
                .execute("DELETE FROM entry_content WHERE entry_id = ?1", [entry_id])
                .map(|_| ())
                .map_err(MetadataError::from);
            let _ = reply.send(result);
            None
        }
        WriteCmd::RecordVerifiedContent { content, reply } => {
            let _ = reply.send(exec_record_verified_content(conn, &content));
            None
        }
        WriteCmd::RegisterVerifiedTransfer { entry, reply } => {
            let _ = reply.send(exec_register_verified_transfer(conn, &entry));
            None
        }
        WriteCmd::RemoveIndexedFile { target, reply } => {
            let _ = reply.send(exec_remove_indexed_file(conn, &target));
            None
        }
        WriteCmd::SetCopyProtected {
            entry_id,
            protected,
            note,
            reply,
        } => {
            let _ = reply.send(exec_set_copy_protected(
                conn,
                entry_id,
                protected,
                note.as_deref(),
            ));
            None
        }
        other => Some(other),
    }
}

fn dispatch_writer_cmd(conn: &mut Connection, cmd: WriteCmd) -> bool {
    let Some(cmd) = dispatch_content_cmd(conn, cmd) else {
        return true;
    };
    match cmd {
        WriteCmd::EnqueueTransferBatch { jobs, reply } => {
            let _ = reply.send(exec_enqueue_batch(conn, &jobs));
        }
        WriteCmd::InvalidateContent { .. }
        | WriteCmd::RecordVerifiedContent { .. }
        | WriteCmd::RegisterVerifiedTransfer { .. }
        | WriteCmd::RemoveIndexedFile { .. }
        | WriteCmd::SetCopyProtected { .. } => {}
        WriteCmd::UpsertAccount { account, reply } => {
            let _ = reply.send(exec_upsert_account(conn, &account));
        }
        WriteCmd::UpdateAccountHealth {
            account_id,
            health_state,
            last_sync_at,
            reply,
        } => {
            let res = conn
                .execute(
                    "UPDATE accounts
                     SET health_state = ?2, last_sync_at = COALESCE(?3, last_sync_at)
                     WHERE id = ?1",
                    params![account_id, health_state, last_sync_at],
                )
                .map(|_| ())
                .map_err(MetadataError::from);
            let _ = reply.send(res);
        }
        WriteCmd::UpsertEntriesBatch { entries, reply } => {
            let _ = reply.send(exec_upsert_entries_batch(conn, &entries));
        }
        WriteCmd::PruneStaleEntries {
            account_id,
            older_than_ms,
            reply,
        } => {
            let res = conn
                .execute(
                    "DELETE FROM entries WHERE account_id = ?1 AND indexed_at < ?2",
                    params![account_id, older_than_ms],
                )
                .map(|n| n as u64)
                .map_err(MetadataError::from);
            let _ = reply.send(res);
        }
        WriteCmd::BeginIndexRun {
            run_id,
            account_id,
            mode,
            started_at,
            reply,
        } => {
            let res = conn
                .execute(
                    "INSERT INTO index_runs
                        (id, account_id, mode, state, started_at, updated_at)
                     VALUES (?1, ?2, ?3, 'running', ?4, ?4)",
                    params![run_id, account_id, mode, started_at],
                )
                .map(|_| ())
                .map_err(MetadataError::from);
            let _ = reply.send(res);
        }
        WriteCmd::UpdateIndexRun {
            run_id,
            state,
            entries_seen,
            entries_written,
            bytes_scanned,
            cursor_json,
            error_message,
            finished_at,
            reply,
        } => {
            let _ = reply.send(exec_update_index_run(
                conn,
                &run_id,
                &state,
                entries_seen,
                entries_written,
                bytes_scanned,
                cursor_json.as_deref(),
                error_message.as_deref(),
                finished_at,
            ));
        }
        WriteCmd::EnqueueTransferJob { .. }
        | WriteCmd::ClaimNextTransferJob { .. }
        | WriteCmd::UpdateTransferJob { .. }
        | WriteCmd::RecoverInterruptedJobs { .. }
        | WriteCmd::ControlTransferJob { .. }
        | WriteCmd::ClearFinishedTransferJobs { .. } => dispatch_transfer_cmd(conn, cmd),
        WriteCmd::CheckpointTruncate { reply } => {
            let res = conn
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .map_err(MetadataError::from);
            let _ = reply.send(res);
        }
        WriteCmd::Shutdown { reply } => {
            let res = conn
                .execute_batch("PRAGMA wal_checkpoint(PASSIVE);")
                .map_err(MetadataError::from);
            let _ = reply.send(res);
            return false;
        }
    }
    true
}

fn dispatch_transfer_cmd(conn: &mut Connection, cmd: WriteCmd) {
    match cmd {
        WriteCmd::EnqueueTransferJob { job, reply } => {
            let _ = reply.send(exec_enqueue_job(conn, &job));
        }
        WriteCmd::ClaimNextTransferJob { now_ms, reply } => {
            let _ = reply.send(exec_claim_next_job(conn, now_ms));
        }
        WriteCmd::UpdateTransferJob {
            job_id,
            state,
            total_bytes,
            transferred_bytes,
            expected_hash,
            error_message,
            retry_count,
            next_retry_at,
            reply,
        } => {
            let _ = reply.send(exec_update_job(
                conn,
                &job_id,
                state,
                total_bytes,
                transferred_bytes,
                expected_hash.as_deref(),
                error_message.as_deref(),
                retry_count,
                next_retry_at,
            ));
        }
        WriteCmd::RecoverInterruptedJobs {
            max_retries,
            now_ms,
            reply,
        } => {
            let _ = reply.send(exec_recover_interrupted(conn, max_retries, now_ms));
        }
        WriteCmd::ControlTransferJob {
            job_id,
            target_state,
            reply,
        } => {
            let _ = reply.send(exec_control_job(conn, &job_id, target_state));
        }
        WriteCmd::ClearFinishedTransferJobs { reply } => {
            let _ = reply.send(exec_clear_finished(conn));
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn exec_update_index_run(
    conn: &Connection,
    run_id: &str,
    state: &str,
    entries_seen: u64,
    entries_written: u64,
    bytes_scanned: u64,
    cursor_json: Option<&str>,
    error_message: Option<&str>,
    finished_at: Option<i64>,
) -> MetadataResult<()> {
    let now = unix_epoch_ms();
    conn.execute(
        "UPDATE index_runs
         SET state = ?2,
             entries_seen = ?3,
             entries_written = ?4,
             bytes_scanned = ?5,
             cursor_json = ?6,
             error_message = ?7,
             updated_at = ?8,
             finished_at = ?9
         WHERE id = ?1",
        params![
            run_id,
            state,
            i64::try_from(entries_seen).unwrap_or(i64::MAX),
            i64::try_from(entries_written).unwrap_or(i64::MAX),
            i64::try_from(bytes_scanned).unwrap_or(i64::MAX),
            cursor_json,
            error_message,
            now,
            finished_at
        ],
    )?;
    Ok(())
}

fn exec_upsert_account(conn: &Connection, a: &AccountRecord) -> MetadataResult<()> {
    let cap_json = serde_json::to_string(&a.capabilities)?;
    conn.execute(
        "INSERT INTO accounts (
            id, provider_kind, label, display_name, root_locator, volume_uuid,
            capabilities, quota_total, quota_used, quota_shared, health_state,
            priority, last_sync_at, change_cursor, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(label) DO UPDATE SET
            provider_kind = excluded.provider_kind,
            display_name  = excluded.display_name,
            root_locator  = excluded.root_locator,
            volume_uuid   = COALESCE(excluded.volume_uuid, accounts.volume_uuid),
            capabilities  = excluded.capabilities,
            quota_total   = excluded.quota_total,
            quota_used    = excluded.quota_used,
            quota_shared  = excluded.quota_shared,
            health_state  = excluded.health_state,
            priority      = excluded.priority,
            last_sync_at  = COALESCE(excluded.last_sync_at, accounts.last_sync_at),
            change_cursor = COALESCE(excluded.change_cursor, accounts.change_cursor)",
        params![
            a.id,
            a.provider_kind,
            a.label,
            a.display_name,
            a.root_locator,
            a.volume_uuid,
            cap_json,
            a.quota_total.and_then(|v| i64::try_from(v).ok()),
            a.quota_used.and_then(|v| i64::try_from(v).ok()),
            i64::from(a.quota_shared),
            a.health_state,
            a.priority,
            a.last_sync_at,
            a.change_cursor,
            a.created_at,
        ],
    )?;
    Ok(())
}

fn exec_upsert_entries_batch(
    conn: &mut Connection,
    entries: &[EntryRecord],
) -> MetadataResult<u64> {
    let tx = conn.transaction()?;
    let mut written: u64 = 0;
    {
        let mut stmt_native = tx.prepare_cached(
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
                checksum_kind  = CASE
                    WHEN excluded.checksum_kind IS NOT NULL THEN excluded.checksum_kind
                    WHEN excluded.entry_kind = 'file' AND entries.entry_kind = 'file'
                         AND excluded.size_bytes IS NOT NULL
                         AND excluded.size_bytes = entries.size_bytes
                         AND excluded.modified_at IS NOT NULL
                         AND excluded.modified_at = entries.modified_at
                    THEN entries.checksum_kind ELSE NULL END,
                checksum_value = CASE
                    WHEN excluded.checksum_value IS NOT NULL THEN excluded.checksum_value
                    WHEN excluded.entry_kind = 'file' AND entries.entry_kind = 'file'
                         AND excluded.size_bytes IS NOT NULL
                         AND excluded.size_bytes = entries.size_bytes
                         AND excluded.modified_at IS NOT NULL
                         AND excluded.modified_at = entries.modified_at
                    THEN entries.checksum_value ELSE NULL END,
                is_trashed     = excluded.is_trashed,
                is_shared      = excluded.is_shared,
                indexed_at     = excluded.indexed_at",
        )?;
        let mut stmt_path = tx.prepare_cached(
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
                checksum_kind  = CASE
                    WHEN excluded.checksum_kind IS NOT NULL THEN excluded.checksum_kind
                    WHEN excluded.entry_kind = 'file' AND entries.entry_kind = 'file'
                         AND excluded.size_bytes IS NOT NULL
                         AND excluded.size_bytes = entries.size_bytes
                         AND excluded.modified_at IS NOT NULL
                         AND excluded.modified_at = entries.modified_at
                    THEN entries.checksum_kind ELSE NULL END,
                checksum_value = CASE
                    WHEN excluded.checksum_value IS NOT NULL THEN excluded.checksum_value
                    WHEN excluded.entry_kind = 'file' AND entries.entry_kind = 'file'
                         AND excluded.size_bytes IS NOT NULL
                         AND excluded.size_bytes = entries.size_bytes
                         AND excluded.modified_at IS NOT NULL
                         AND excluded.modified_at = entries.modified_at
                    THEN entries.checksum_value ELSE NULL END,
                is_trashed     = excluded.is_trashed,
                is_shared      = excluded.is_shared,
                indexed_at     = excluded.indexed_at",
        )?;

        for e in entries {
            let size_i64 = e.size_bytes.and_then(|v| i64::try_from(v).ok());
            if let Some(ref native_id) = e.native_id {
                stmt_native.execute(params![
                    e.account_id,
                    native_id,
                    e.parent_key,
                    e.name,
                    e.name_folded,
                    e.logical_path,
                    e.entry_kind,
                    size_i64,
                    e.mime_type,
                    e.extension,
                    e.modified_at,
                    e.checksum_kind,
                    e.checksum_value,
                    i64::from(e.is_trashed),
                    i64::from(e.is_shared),
                    e.indexed_at,
                ])?;
            } else {
                stmt_path.execute(params![
                    e.account_id,
                    e.parent_key,
                    e.name,
                    e.name_folded,
                    e.logical_path,
                    e.entry_kind,
                    size_i64,
                    e.mime_type,
                    e.extension,
                    e.modified_at,
                    e.checksum_kind,
                    e.checksum_value,
                    i64::from(e.is_trashed),
                    i64::from(e.is_shared),
                    e.indexed_at,
                ])?;
            }
            written = written.saturating_add(1);
        }
    }
    tx.commit()?;
    Ok(written)
}

pub(crate) fn map_entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EntryRecord> {
    Ok(EntryRecord {
        id: row.get(0)?,
        account_id: row.get(1)?,
        native_id: row.get(2)?,
        parent_key: row.get(3)?,
        name: row.get(4)?,
        name_folded: row.get(5)?,
        logical_path: row.get(6)?,
        entry_kind: row.get(7)?,
        size_bytes: row
            .get::<_, Option<i64>>(8)?
            .and_then(|v| u64::try_from(v).ok()),
        mime_type: row.get(9)?,
        extension: row.get(10)?,
        modified_at: row.get(11)?,
        checksum_kind: row.get(12)?,
        checksum_value: row.get(13)?,
        is_trashed: row.get::<_, i64>(14)? != 0,
        is_shared: row.get::<_, i64>(15)? != 0,
        indexed_at: row.get(16)?,
    })
}

fn read_u64(row: &rusqlite::Row<'_>) -> rusqlite::Result<u64> {
    read_col_u64(row, 0)
}

fn read_col_u64(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let v: i64 = row.get(idx)?;
    Ok(u64::try_from(v).unwrap_or(0))
}
