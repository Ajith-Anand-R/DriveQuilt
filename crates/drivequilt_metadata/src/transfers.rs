//! Durable `transfer_jobs` SQL operations executed on the single-writer thread.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::MetadataResult;
use crate::migrations::unix_epoch_ms;
use crate::models::{TransferJobRecord, TransferJobState, TransferOpKind};

pub(crate) fn exec_enqueue_batch(
    conn: &mut Connection,
    jobs: &[TransferJobRecord],
) -> MetadataResult<()> {
    let tx = conn.transaction()?;
    for job in jobs {
        exec_enqueue_job(&tx, job)?;
    }
    tx.commit()?;
    Ok(())
}

/// Inserts a new queued transfer job row durably into `transfer_jobs`.
pub(crate) fn exec_enqueue_job(conn: &Connection, job: &TransferJobRecord) -> MetadataResult<()> {
    conn.execute(
        "INSERT INTO transfer_jobs (
            id, op_kind, state, src_account_id, src_locator, dst_account_id, dst_locator,
            total_bytes, transferred_bytes, resume_token, expected_hash, error_message,
            retry_count, next_retry_at, routing_reason, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            job.id,
            job.op_kind.as_str(),
            job.state.as_str(),
            job.src_account_id,
            job.src_locator,
            job.dst_account_id,
            job.dst_locator,
            job.total_bytes.and_then(|v| i64::try_from(v).ok()),
            i64::try_from(job.transferred_bytes).unwrap_or(i64::MAX),
            job.resume_token,
            job.expected_hash,
            job.error_message,
            i64::from(job.retry_count),
            job.next_retry_at,
            job.routing_reason,
            job.created_at,
            job.updated_at,
        ],
    )?;
    Ok(())
}

/// Atomically claims the oldest ready `queued` job and marks it `running`.
pub(crate) fn exec_claim_next_job(
    conn: &mut Connection,
    now_ms: i64,
) -> MetadataResult<Option<TransferJobRecord>> {
    let tx = conn.transaction()?;
    let next_id: Option<String> = tx
        .query_row(
            "SELECT id FROM transfer_jobs
             WHERE state = 'queued'
               AND (next_retry_at IS NULL OR next_retry_at <= ?1)
             ORDER BY created_at ASC, id ASC
             LIMIT 1",
            params![now_ms],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = next_id else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE transfer_jobs
         SET state = 'running', updated_at = ?2, next_retry_at = NULL
         WHERE id = ?1",
        params![id, now_ms],
    )?;
    let job = tx.query_row(
        "SELECT id, op_kind, state, src_account_id, src_locator, dst_account_id, dst_locator,
                total_bytes, transferred_bytes, resume_token, expected_hash, error_message,
                retry_count, next_retry_at, routing_reason, created_at, updated_at
         FROM transfer_jobs WHERE id = ?1",
        params![id],
        map_transfer_row,
    )?;
    tx.commit()?;
    Ok(Some(job))
}

/// Updates progress, state, digest, retry counters, and error context for one job.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_update_job(
    conn: &Connection,
    job_id: &str,
    state: TransferJobState,
    total_bytes: Option<u64>,
    transferred_bytes: u64,
    expected_hash: Option<&str>,
    error_message: Option<&str>,
    retry_count: u32,
    next_retry_at: Option<i64>,
) -> MetadataResult<()> {
    let now = unix_epoch_ms();
    conn.execute(
        "UPDATE transfer_jobs
         SET state = ?2,
             total_bytes = COALESCE(?3, total_bytes),
             transferred_bytes = ?4,
             expected_hash = COALESCE(?5, expected_hash),
             error_message = ?6,
             retry_count = ?7,
             next_retry_at = ?8,
             updated_at = ?9
         WHERE id = ?1",
        params![
            job_id,
            state.as_str(),
            total_bytes.and_then(|v| i64::try_from(v).ok()),
            i64::try_from(transferred_bytes).unwrap_or(i64::MAX),
            expected_hash,
            error_message,
            i64::from(retry_count),
            next_retry_at,
            now,
        ],
    )?;
    Ok(())
}

/// Crash-recovery sweep: transitions interrupted `running`/`verifying` jobs back to
/// `queued` (if retries remain) or `failed` (never deletes source files).
pub(crate) fn exec_recover_interrupted(
    conn: &mut Connection,
    max_retries: u32,
    now_ms: i64,
) -> MetadataResult<u64> {
    let tx = conn.transaction()?;
    let max_i64 = i64::from(max_retries);
    let requeued = tx.execute(
        "UPDATE transfer_jobs
         SET state = 'queued',
             retry_count = retry_count + 1,
             next_retry_at = NULL,
             error_message = 'recovered after unexpected interruption',
             updated_at = ?2
         WHERE state IN ('running', 'verifying')
           AND retry_count < ?1",
        params![max_i64, now_ms],
    )?;
    let failed = tx.execute(
        "UPDATE transfer_jobs
         SET state = 'failed',
             error_message = 'interrupted and retry limit exceeded (source file preserved)',
             updated_at = ?2
         WHERE state IN ('running', 'verifying')
           AND retry_count >= ?1",
        params![max_i64, now_ms],
    )?;
    tx.commit()?;
    Ok((requeued + failed) as u64)
}

/// Applies a user-requested control transition (`pause`, `resume`, `cancel`, `retry`).
pub(crate) fn exec_control_job(
    conn: &Connection,
    job_id: &str,
    target_state: TransferJobState,
) -> MetadataResult<bool> {
    let now = unix_epoch_ms();
    let changed = match target_state {
        TransferJobState::Paused => conn.execute(
            "UPDATE transfer_jobs
             SET state = 'paused', updated_at = ?2
             WHERE id = ?1 AND state IN ('queued', 'running')",
            params![job_id, now],
        )?,
        TransferJobState::Queued => conn.execute(
            "UPDATE transfer_jobs
             SET state = 'queued', next_retry_at = NULL, error_message = NULL, updated_at = ?2
             WHERE id = ?1 AND state IN ('paused', 'failed', 'cancelled')",
            params![job_id, now],
        )?,
        TransferJobState::Cancelled => conn.execute(
            "UPDATE transfer_jobs
             SET state = 'cancelled', next_retry_at = NULL, updated_at = ?2
             WHERE id = ?1 AND state IN ('queued', 'running', 'verifying', 'paused')",
            params![job_id, now],
        )?,
        _ => 0,
    };
    Ok(changed > 0)
}

/// Deletes finished (`completed`, `failed`, `cancelled`) jobs from the journal.
pub(crate) fn exec_clear_finished(conn: &Connection) -> MetadataResult<u64> {
    let deleted = conn.execute(
        "DELETE FROM transfer_jobs WHERE state IN ('completed', 'failed', 'cancelled')",
        [],
    )?;
    Ok(deleted as u64)
}

pub(crate) fn map_transfer_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TransferJobRecord> {
    let op_str: String = row.get(1)?;
    let state_str: String = row.get(2)?;
    let retry_i64: i64 = row.get(12)?;
    Ok(TransferJobRecord {
        id: row.get(0)?,
        op_kind: TransferOpKind::from_db(&op_str),
        state: TransferJobState::from_db(&state_str),
        src_account_id: row.get(3)?,
        src_locator: row.get(4)?,
        dst_account_id: row.get(5)?,
        dst_locator: row.get(6)?,
        total_bytes: row
            .get::<_, Option<i64>>(7)?
            .and_then(|v| u64::try_from(v).ok()),
        transferred_bytes: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
        resume_token: row.get(9)?,
        expected_hash: row.get(10)?,
        error_message: row.get(11)?,
        retry_count: u32::try_from(retry_i64).unwrap_or(0),
        next_retry_at: row.get(13)?,
        routing_reason: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}
