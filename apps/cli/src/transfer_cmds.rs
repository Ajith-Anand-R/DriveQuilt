//! Phase 4 CLI handlers: durable `move` and `transfer` queue commands
//! using `drivequilt_transfer` + `indicatif` progress reporting on `stderr`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, OverwritePolicy, VirtualPath};
use drivequilt_metadata::{TransferJobState, TransferOpKind};
use drivequilt_transfer::{JobEventCallback, TransferEngine, TransferEngineConfig};
use indicatif::{ProgressBar, ProgressStyle};
use tokio_util::sync::CancellationToken;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;
use crate::metadata_cmds::open_db;

fn make_indicatif_callback(
    enabled: bool,
) -> (Option<JobEventCallback>, Arc<Mutex<Option<ProgressBar>>>) {
    let slot: Arc<Mutex<Option<ProgressBar>>> = Arc::new(Mutex::new(None));
    if !enabled {
        return (None, slot);
    }
    let slot_cb = Arc::clone(&slot);
    let cb: JobEventCallback = Arc::new(move |_id, state, bytes, total| {
        let Ok(mut guard) = slot_cb.lock() else {
            return;
        };
        if matches!(
            state,
            TransferJobState::Completed | TransferJobState::Failed | TransferJobState::Cancelled
        ) {
            if let Some(pb) = guard.take() {
                pb.finish_and_clear();
            }
            return;
        }
        let pb = guard.get_or_insert_with(|| {
            let bar = match total {
                Some(len) if len > 0 => ProgressBar::new(len),
                _ => ProgressBar::new_spinner(),
            };
            if let Ok(style) = ProgressStyle::with_template(
                "{spinner:.green} [{bar:32.cyan/blue}] {bytes}/{total_bytes} ({bytes_per_sec}) {msg}",
            ) {
                bar.set_style(style.progress_chars("=>-"));
            }
            bar
        });
        if let Some(len) = total
            && pb.length() != Some(len)
        {
            pb.set_length(len);
        }
        pb.set_position(bytes);
        pb.set_message(state.as_str().to_owned());
    });
    (Some(cb), slot)
}

/// Parameters for [`cmd_move`].
pub(crate) struct MoveParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) src: &'a str,
    pub(crate) dst: &'a str,
    pub(crate) overwrite: OverwritePolicy,
    pub(crate) buffer_size: usize,
    pub(crate) json: bool,
}

/// Durably moves a file across or within providers:
/// copies -> verifies `BLAKE3` -> persists hash -> deletes source.
pub(crate) async fn cmd_move(
    params: &MoveParams<'_>,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let src_vp = VirtualPath::parse(params.src)?;
    let dst_vp = VirtualPath::parse(params.dst)?;
    let (_cfg, registry, _) = load_ctx(params.config_path)?;
    let db = open_db(params.db_override, true)?;
    let engine = TransferEngine::new(
        db.clone(),
        Arc::new(registry),
        TransferEngineConfig {
            max_concurrent: 1,
            per_provider_limit: 1,
            buffer_size: params.buffer_size,
            verify_blake3: true,
            ..TransferEngineConfig::default()
        },
    );

    let job = engine
        .enqueue_virtual(TransferOpKind::Move, &src_vp, &dst_vp, params.overwrite)
        .await?;
    let (cb, pb_slot) = make_indicatif_callback(!params.json);
    let summary = engine.run_until_idle(cancel, cb).await?;
    if let Ok(mut guard) = pb_slot.lock()
        && let Some(pb) = guard.take()
    {
        pb.finish_and_clear();
    }

    let final_job = db
        .get_transfer_job(job.id.clone())
        .await
        .map_err(DriveQuiltError::from)?;
    if summary.completed == 1 {
        if params.json {
            write_json(&serde_json::json!({
                "job": final_job,
                "summary": summary,
            }))
        } else {
            write_stdout(&format!(
                "Moved {src_vp} -> {dst_vp} (verified, job {})",
                job.id
            ));
            Ok(())
        }
    } else {
        let reason = final_job
            .and_then(|j| j.error_message)
            .unwrap_or_else(|| "move did not complete (source preserved)".to_owned());
        Err(DriveQuiltError::TransferInterrupted {
            bytes_transferred: 0,
            reason,
        })
    }
}

/// Lists durable transfer jobs optionally filtered by state.
pub(crate) async fn cmd_transfer_list(
    db_override: Option<&Path>,
    state_filter: Option<TransferJobState>,
    limit: usize,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, false)?;
    let jobs = db
        .list_transfer_jobs(state_filter, limit)
        .await
        .map_err(DriveQuiltError::from)?;
    if json {
        write_json(&jobs)
    } else if jobs.is_empty() {
        write_stdout("Transfer queue is empty.");
        Ok(())
    } else {
        for j in jobs {
            let total = j
                .total_bytes
                .map_or_else(|| "-".to_owned(), |v| v.to_string());
            write_stdout(&format!(
                "{}  {:<6} {:<10} retries={}  {}/{}  {} -> {}",
                j.id,
                j.op_kind.as_str(),
                j.state.as_str(),
                j.retry_count,
                j.transferred_bytes,
                total,
                j.src_locator,
                j.dst_locator
            ));
        }
        Ok(())
    }
}

/// Enqueues a durable `copy` or `move` job without immediately running it.
pub(crate) async fn cmd_transfer_enqueue(
    config_path: &Path,
    db_override: Option<&Path>,
    op_kind: TransferOpKind,
    src: &str,
    dst: &str,
    overwrite: OverwritePolicy,
    json: bool,
) -> DriveQuiltResult<()> {
    let src_vp = VirtualPath::parse(src)?;
    let dst_vp = VirtualPath::parse(dst)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let db = open_db(db_override, true)?;
    let engine = TransferEngine::new(db, Arc::new(registry), TransferEngineConfig::default());
    let job = engine
        .enqueue_virtual(op_kind, &src_vp, &dst_vp, overwrite)
        .await?;
    if json {
        write_json(&job)
    } else {
        write_stdout(&format!(
            "Enqueued {} job {} ({src_vp} -> {dst_vp})",
            op_kind.as_str(),
            job.id
        ));
        Ok(())
    }
}

/// Parameters for [`cmd_transfer_run`].
pub(crate) struct TransferRunParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) concurrency: usize,
    pub(crate) per_provider: usize,
    pub(crate) max_retries: u32,
    pub(crate) buffer_size: usize,
    pub(crate) json: bool,
}

/// Executes all ready queued jobs using a bounded concurrency pool.
pub(crate) async fn cmd_transfer_run(
    params: &TransferRunParams<'_>,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let (_cfg, registry, _) = load_ctx(params.config_path)?;
    let db = open_db(params.db_override, true)?;
    let engine = TransferEngine::new(
        db,
        Arc::new(registry),
        TransferEngineConfig {
            max_concurrent: params.concurrency.max(1),
            per_provider_limit: params.per_provider.max(1),
            max_retries: params.max_retries,
            buffer_size: params.buffer_size,
            verify_blake3: true,
            ..TransferEngineConfig::default()
        },
    );
    let (cb, pb_slot) = make_indicatif_callback(!params.json && params.concurrency == 1);
    let summary = engine.run_until_idle(cancel, cb).await?;
    if let Ok(mut guard) = pb_slot.lock()
        && let Some(pb) = guard.take()
    {
        pb.finish_and_clear();
    }
    if params.json {
        write_json(&summary)
    } else {
        write_stdout(&format!(
            "Transfer run done: completed={} retried={} failed={} cancelled={} recovered={}",
            summary.completed,
            summary.retried,
            summary.failed,
            summary.cancelled,
            summary.recovered_on_startup
        ));
        Ok(())
    }
}

/// Applies `pause`, `resume`, `cancel`, or `retry` state control to one job ID.
pub(crate) async fn cmd_transfer_control(
    db_override: Option<&Path>,
    job_id: &str,
    target_state: TransferJobState,
    action_label: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, false)?;
    let updated = db
        .control_transfer_job(job_id.to_owned(), target_state)
        .await
        .map_err(DriveQuiltError::from)?;
    if !updated {
        return Err(DriveQuiltError::InvalidConfig {
            reason: format!(
                "job '{job_id}' was not found or cannot transition to {}",
                target_state.as_str()
            ),
        });
    }
    if json {
        write_json(&serde_json::json!({
            "id": job_id,
            "action": action_label,
            "state": target_state.as_str(),
        }))
    } else {
        write_stdout(&format!(
            "Job '{job_id}' -> {} ({action_label})",
            target_state.as_str()
        ));
        Ok(())
    }
}

/// Removes terminal (`completed`, `failed`, `cancelled`) rows from the transfer journal.
pub(crate) async fn cmd_transfer_clear(
    db_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, false)?;
    let cleared = db
        .clear_finished_transfer_jobs()
        .await
        .map_err(DriveQuiltError::from)?;
    if json {
        write_json(&serde_json::json!({ "cleared": cleared }))
    } else {
        write_stdout(&format!("Cleared {cleared} finished transfer job(s)."));
        Ok(())
    }
}
