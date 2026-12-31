//! CLI handlers for automatic backup scheduling, daemon supervision,
//! point-in-time recovery snapshots, integrity verification, retention pruning,
//! and verified full/selective restore.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, ProviderId};
use drivequilt_storage::{DriveQuiltConfig, LocalFsProvider, RcloneDaemon, RcloneStorageProvider};
use drivequilt_sync::{
    BackupEngineBackend, BackupPairRuntime, BackupRecoveryStore, BackupRuntimeResolver,
    BackupScheduleConfig, BackupScheduler, BackupSchedulerEvent, RestoreConflictMode,
    RestoreOptions, SyncError, SyncStore, create_snapshot, prune_snapshots, restore_snapshot,
    secs_to_ms, verify_snapshot,
};
use tokio_util::sync::CancellationToken;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;
use crate::metadata_cmds::open_db;

fn sync_err(err: &SyncError) -> DriveQuiltError {
    DriveQuiltError::Internal(err.to_string())
}

fn unix_ms() -> i64 {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(dur.as_millis()).unwrap_or(i64::MAX)
}

/// Parameters for `sync schedule`.
pub(crate) struct ScheduleParams<'a> {
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) pair_id: &'a str,
    pub(crate) interval_secs: u64,
    pub(crate) watch: bool,
    pub(crate) debounce_secs: u64,
    pub(crate) backend: BackupEngineBackend,
    pub(crate) keep_versions: u32,
    pub(crate) max_age_days: u32,
    pub(crate) verify_after: bool,
    pub(crate) max_retries: u32,
    pub(crate) json: bool,
}

pub(crate) async fn cmd_sync_schedule(params: &ScheduleParams<'_>) -> DriveQuiltResult<()> {
    let db = open_db(params.db_override, true)?;
    let sync_store = SyncStore::from_metadata_db(&db);
    let _ = sync_store
        .get_pair(params.pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{}'", params.pair_id),
        })?;
    let store = BackupRecoveryStore::from_metadata_db(&db);
    let now = unix_ms();
    let sched = BackupScheduleConfig {
        pair_id: params.pair_id.to_owned(),
        interval_secs: params.interval_secs,
        watch_enabled: params.watch,
        debounce_secs: params.debounce_secs,
        engine_backend: params.backend,
        retention_keep_versions: params.keep_versions,
        retention_max_age_days: params.max_age_days,
        verify_after_backup: params.verify_after,
        max_retries: params.max_retries,
        retry_backoff_secs: 60,
        next_run_at: (params.interval_secs > 0)
            .then(|| now.saturating_add(secs_to_ms(params.interval_secs))),
        last_success_at: None,
        last_error: None,
        consecutive_failures: 0,
        updated_at: now,
    };
    store
        .upsert_schedule(&sched)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if params.json {
        write_json(&sched)
    } else {
        write_stdout(&format!(
            "Scheduled automatic backup for '{}': interval={}s watch={} backend={} keep={} max_age={}d verify={}",
            sched.pair_id,
            sched.interval_secs,
            sched.watch_enabled,
            sched.engine_backend,
            sched.retention_keep_versions,
            sched.retention_max_age_days,
            sched.verify_after_backup
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_unschedule(
    db_override: Option<&Path>,
    pair_id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let removed = BackupRecoveryStore::from_metadata_db(&db)
        .delete_schedule(pair_id)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        write_json(&serde_json::json!({ "pair_id": pair_id, "removed": removed }))
    } else if removed {
        write_stdout(&format!(
            "Removed automatic backup schedule for '{pair_id}'. Existing snapshots were kept."
        ));
        Ok(())
    } else {
        write_stdout(&format!("No schedule existed for '{pair_id}'."));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_schedules(
    db_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let schedules = BackupRecoveryStore::from_metadata_db(&db)
        .list_schedules()
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&schedules);
    }
    if schedules.is_empty() {
        write_stdout("No automatic backup schedules configured.");
        return Ok(());
    }
    for s in schedules {
        write_stdout(&format!(
            "{} — interval={}s watch={} backend={} keep={} max_age={}d failures={} last_error={}",
            s.pair_id,
            s.interval_secs,
            s.watch_enabled,
            s.engine_backend,
            s.retention_keep_versions,
            s.retention_max_age_days,
            s.consecutive_failures,
            s.last_error.as_deref().unwrap_or("none")
        ));
    }
    Ok(())
}

struct CliBackupResolver {
    config_path: PathBuf,
    db_path: PathBuf,
    rclone_daemon: tokio::sync::OnceCell<Option<RcloneDaemon>>,
}

#[async_trait::async_trait]
impl BackupRuntimeResolver for CliBackupResolver {
    async fn resolve(&self, pair_id: &str) -> Result<BackupPairRuntime, SyncError> {
        let cfg = DriveQuiltConfig::load_from(&self.config_path).map_err(SyncError::Storage)?;
        let (_old_cfg, registry, _unavail) =
            load_ctx(&self.config_path).map_err(SyncError::Storage)?;
        let toml_pair = cfg
            .sync_pairs
            .iter()
            .find(|p| p.id.as_str() == pair_id)
            .ok_or_else(|| SyncError::NotFound(format!("sync pair '{pair_id}'")))?;
        let sync_store = SyncStore::new(&self.db_path);
        let pair = sync_store
            .get_pair(pair_id)
            .await?
            .ok_or_else(|| SyncError::NotFound(format!("sync pair '{pair_id}' in DB")))?;
        let local = Arc::new(
            LocalFsProvider::new(
                ProviderId::new("sync-local").map_err(SyncError::Storage)?,
                "Sync Local",
                &toml_pair.local_root,
            )
            .map_err(SyncError::Storage)?,
        );
        let remote = registry
            .get(&toml_pair.remote_account)
            .map_err(SyncError::Storage)?;

        let remote_rclone_spec = cfg
            .find_rclone(&toml_pair.remote_account)
            .map(|rc| {
                let name = drivequilt_storage::rclone::sanitize_remote_name(rc.id.as_str());
                let combined_root = format!(
                    "{}/{}",
                    rc.root.trim().trim_matches('/'),
                    toml_pair.remote_root.trim().trim_matches('/')
                );
                let trimmed = combined_root.trim_matches('/');
                if trimmed.is_empty() {
                    format!("{name}:")
                } else {
                    format!("{name}:{trimmed}")
                }
            })
            .or_else(|| {
                cfg.find_local(&toml_pair.remote_account).map(|loc| {
                    let sub = toml_pair.remote_root.trim().trim_matches('/');
                    if sub.is_empty() {
                        loc.root_path.display().to_string()
                    } else {
                        loc.root_path.join(sub).display().to_string()
                    }
                })
            });
        let _ = std::marker::PhantomData::<RcloneStorageProvider>;

        Ok(BackupPairRuntime {
            pair,
            local,
            local_fs_path: Some(toml_pair.local_root.display().to_string()),
            remote,
            remote_rclone_spec,
        })
    }

    async fn rclone_daemon(&self) -> Option<RcloneDaemon> {
        self.rclone_daemon
            .get_or_init(|| async { RcloneDaemon::start(None).await.ok() })
            .await
            .clone()
    }
}

pub(crate) async fn cmd_sync_daemon(
    config_path: &Path,
    db_override: Option<&Path>,
    once: bool,
    poll_secs: u64,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let db_path = db.path().to_path_buf();
    let sync_store = SyncStore::from_metadata_db(&db);
    let recovery_store = BackupRecoveryStore::from_metadata_db(&db);
    let resolver = Arc::new(CliBackupResolver {
        config_path: config_path.to_path_buf(),
        db_path,
        rclone_daemon: tokio::sync::OnceCell::new(),
    });
    let on_event = (!json).then(|| {
        Arc::new(|ev: BackupSchedulerEvent| match ev {
            BackupSchedulerEvent::Started { pair_id, backend } => {
                tracing::info!(%pair_id, %backend, "backup started");
            }
            BackupSchedulerEvent::Completed {
                pair_id,
                snapshot,
                verified,
                pruned_count,
            } => {
                tracing::info!(
                    %pair_id,
                    snapshot_id = %snapshot.id,
                    files = snapshot.file_count,
                    bytes = snapshot.total_bytes,
                    ?verified,
                    pruned_count,
                    "backup completed"
                );
            }
            BackupSchedulerEvent::PausedGuard { pair_id, reason } => {
                tracing::warn!(%pair_id, %reason, "backup paused by deletion safety guard");
            }
            BackupSchedulerEvent::Failed {
                pair_id,
                error,
                retry_at,
            } => {
                tracing::error!(%pair_id, %error, ?retry_at, "backup failed");
            }
        }) as Arc<dyn Fn(BackupSchedulerEvent) + Send + Sync>
    });

    let scheduler = BackupScheduler::new(sync_store, recovery_store, resolver, on_event);
    let cancel = CancellationToken::new();

    if once {
        let attempted = scheduler
            .run_due_once(&cancel)
            .await
            .map_err(|e| sync_err(&e))?;
        db.close().await.map_err(DriveQuiltError::from)?;
        if json {
            return write_json(&serde_json::json!({ "attempted_pairs": attempted }));
        }
        write_stdout(&format!(
            "Scheduler tick complete: {} due backup job(s) evaluated.",
            attempted.len()
        ));
        return Ok(());
    }

    if !json {
        write_stdout(&format!(
            "Automatic backup daemon running (poll={}s). Press Ctrl+C to stop.",
            poll_secs.max(1)
        ));
    }
    let cancel_sig = cancel.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        cancel_sig.cancel();
    });
    scheduler
        .run_until_cancelled(Duration::from_secs(poll_secs.max(1)), cancel)
        .await;
    db.close().await.map_err(DriveQuiltError::from)?;
    Ok(())
}

pub(crate) async fn cmd_sync_snapshots(
    db_override: Option<&Path>,
    pair_id: &str,
    limit: usize,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let snaps = BackupRecoveryStore::from_metadata_db(&db)
        .list_snapshots(pair_id, limit)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&snaps);
    }
    if snaps.is_empty() {
        write_stdout(&format!("No recovery snapshots recorded for '{pair_id}'."));
        return Ok(());
    }
    for s in snaps {
        write_stdout(&format!(
            "{} files={} bytes={} verified={} label={} blake3={}",
            s.id,
            s.file_count,
            s.total_bytes,
            s.verified_at.is_some(),
            s.label.as_deref().unwrap_or("-"),
            &s.manifest_blake3[..s.manifest_blake3.len().min(12)]
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_sync_snapshot_create(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    label: Option<&str>,
    deep_hash: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(config_path)?;
    let toml_pair = cfg
        .sync_pairs
        .iter()
        .find(|p| p.id.as_str() == pair_id)
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        })?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let db = open_db(db_override, true)?;
    let pair = SyncStore::from_metadata_db(&db)
        .get_pair(pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}' in DB"),
        })?;
    let store = BackupRecoveryStore::from_metadata_db(&db);
    let snap = create_snapshot(
        &store,
        &pair,
        remote.as_ref(),
        None,
        label.map(ToOwned::to_owned),
        deep_hash,
        &CancellationToken::new(),
    )
    .await
    .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&snap)
    } else {
        write_stdout(&format!(
            "Created snapshot '{}' ({} files, {} bytes, blake3={}).",
            snap.id, snap.file_count, snap.total_bytes, snap.manifest_blake3
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_snapshot_verify(
    config_path: &Path,
    db_override: Option<&Path>,
    snapshot_id: &str,
    deep: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(config_path)?;
    let db = open_db(db_override, true)?;
    let store = BackupRecoveryStore::from_metadata_db(&db);
    let snap = store
        .get_snapshot(snapshot_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("snapshot '{snapshot_id}'"),
        })?;
    let toml_pair = cfg
        .sync_pairs
        .iter()
        .find(|p| p.id.as_str() == snap.pair_id)
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{}'", snap.pair_id),
        })?;
    let pair = SyncStore::from_metadata_db(&db)
        .get_pair(&snap.pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{}' in DB", snap.pair_id),
        })?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let report = verify_snapshot(
        &store,
        &pair,
        remote.as_ref(),
        snapshot_id,
        deep,
        &CancellationToken::new(),
    )
    .await
    .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&report)
    } else {
        write_stdout(&format!(
            "Snapshot '{}' verification: healthy={} verified={} missing={} size_mismatch={} checksum_mismatch={} errors={}",
            report.snapshot_id,
            report.is_healthy(),
            report.verified_files,
            report.missing.len(),
            report.size_mismatch.len(),
            report.checksum_mismatch.len(),
            report.errors.len()
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_snapshot_prune(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    keep_override: Option<u32>,
    max_age_override: Option<u32>,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(config_path)?;
    let toml_pair = cfg
        .sync_pairs
        .iter()
        .find(|p| p.id.as_str() == pair_id)
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        })?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let db = open_db(db_override, true)?;
    let store = BackupRecoveryStore::from_metadata_db(&db);
    let pair = SyncStore::from_metadata_db(&db)
        .get_pair(pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}' in DB"),
        })?;
    let sched = store
        .get_schedule(pair_id)
        .await
        .map_err(|e| sync_err(&e))?;
    let keep = keep_override
        .or_else(|| sched.as_ref().map(|s| s.retention_keep_versions))
        .unwrap_or(drivequilt_sync::DEFAULT_RETENTION_KEEP_VERSIONS);
    let max_age = max_age_override
        .or_else(|| sched.as_ref().map(|s| s.retention_max_age_days))
        .unwrap_or(drivequilt_sync::DEFAULT_RETENTION_MAX_AGE_DAYS);
    let report = prune_snapshots(&store, &pair, remote.as_ref(), keep, max_age)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&report)
    } else {
        write_stdout(&format!(
            "Pruned {} snapshot(s), kept {}, removed {} unreferenced archive file(s).",
            report.pruned_snapshot_ids.len(),
            report.kept_snapshots,
            report.removed_archive_files
        ));
        Ok(())
    }
}

pub(crate) struct RestoreParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) snapshot_id: &'a str,
    pub(crate) target_dir: &'a Path,
    pub(crate) path_filter: Option<&'a str>,
    pub(crate) conflict_mode: RestoreConflictMode,
    pub(crate) dry_run: bool,
    pub(crate) no_verify: bool,
    pub(crate) json: bool,
}

pub(crate) async fn cmd_sync_restore(params: &RestoreParams<'_>) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(params.config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(params.config_path)?;
    let db = open_db(params.db_override, true)?;
    let store = BackupRecoveryStore::from_metadata_db(&db);
    let snap = store
        .get_snapshot(params.snapshot_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("snapshot '{}'", params.snapshot_id),
        })?;
    let toml_pair = cfg
        .sync_pairs
        .iter()
        .find(|p| p.id.as_str() == snap.pair_id)
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{}'", snap.pair_id),
        })?;
    let pair = SyncStore::from_metadata_db(&db)
        .get_pair(&snap.pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{}' in DB", snap.pair_id),
        })?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let opts = RestoreOptions {
        path_filter: params.path_filter.map(ToOwned::to_owned),
        conflict_mode: params.conflict_mode,
        dry_run: params.dry_run,
        verify_blake3: !params.no_verify,
        timestamp_label: None,
    };
    let report = restore_snapshot(
        &store,
        &pair,
        remote.as_ref(),
        params.snapshot_id,
        params.target_dir,
        &opts,
        &CancellationToken::new(),
    )
    .await
    .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if params.json {
        write_json(&report)
    } else {
        let label = if params.dry_run {
            "Restore preview"
        } else {
            "Restore"
        };
        write_stdout(&format!(
            "{label} '{}': state={} restored={} skipped={} failed={} bytes={}",
            params.snapshot_id,
            report.run.state,
            report.run.restored_count,
            report.run.skipped_count,
            report.run.failed_count,
            report.run.bytes_restored
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_restores(
    db_override: Option<&Path>,
    pair_id: &str,
    limit: usize,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let runs = BackupRecoveryStore::from_metadata_db(&db)
        .list_restore_runs(pair_id, limit)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&runs);
    }
    if runs.is_empty() {
        write_stdout(&format!("No restore runs recorded for '{pair_id}'."));
        return Ok(());
    }
    for r in runs {
        write_stdout(&format!(
            "{} snapshot={} state={} restored={} skipped={} failed={} target={}",
            r.id,
            r.snapshot_id,
            r.state,
            r.restored_count,
            r.skipped_count,
            r.failed_count,
            r.target_root
        ));
    }
    Ok(())
}
