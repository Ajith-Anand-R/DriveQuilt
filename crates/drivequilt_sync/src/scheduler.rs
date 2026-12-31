//! Automatic backup scheduler, debounced watcher trigger, retry supervisor,
//! and post-backup snapshot / verification / retention orchestrator.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use drivequilt_storage::{RcloneDaemon, RcloneSyncOptions, StorageProvider};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::backup::{
    BackupEngineBackend, BackupRecoveryStore, BackupScheduleConfig, BackupSnapshotRecord,
    secs_to_ms,
};
use crate::engine::SyncEngine;
use crate::error::{SyncError, SyncResult};
use crate::models::{
    DeletePolicy, SyncExecuteOptions, SyncPairConfig, SyncRunState, unix_epoch_ms,
};
use crate::recovery::{create_snapshot, prune_snapshots, verify_snapshot};
use crate::store::SyncStore;

/// Events emitted by [`BackupScheduler`] for live CLI/UI observability.
#[derive(Debug, Clone)]
pub enum BackupSchedulerEvent {
    /// A scheduled or watcher-triggered backup run started.
    Started {
        /// Sync pair identifier.
        pair_id: String,
        /// Engine used (`native` or `rclone`).
        backend: BackupEngineBackend,
    },
    /// A backup completed cleanly and recorded a recovery snapshot.
    Completed {
        /// Sync pair identifier.
        pair_id: String,
        /// Created recovery snapshot.
        snapshot: BackupSnapshotRecord,
        /// Verification passed (if enabled).
        verified: Option<bool>,
        /// Number of old snapshots pruned by retention policy.
        pruned_count: usize,
    },
    /// Deletion guard paused the run before any destructive change.
    PausedGuard {
        /// Sync pair identifier.
        pair_id: String,
        /// Human-readable guard reason.
        reason: String,
    },
    /// A run failed; reports whether an exponential-backoff retry is scheduled.
    Failed {
        /// Sync pair identifier.
        pair_id: String,
        /// Redacted error message.
        error: String,
        /// Next retry timestamp (Unix epoch ms) when retries remain.
        retry_at: Option<i64>,
    },
}

/// Resolved runtime context for executing a single backup pair.
pub struct BackupPairRuntime {
    /// Persisted sync pair configuration.
    pub pair: SyncPairConfig,
    /// Local storage provider (usually rooted at the user's folder).
    pub local: Arc<dyn StorageProvider>,
    /// Optional local OS filesystem path (used when delegating to `rclone` RC).
    pub local_fs_path: Option<String>,
    /// Remote storage provider (`OpenDAL`, Google Drive, `WebDAV`, Local, or Rclone).
    pub remote: Arc<dyn StorageProvider>,
    /// Optional remote `rclone` spec (e.g., `dq_b2:backups/docs` or local dir path).
    pub remote_rclone_spec: Option<String>,
}

/// Trait supplying live storage providers for scheduled backup pairs.
#[async_trait::async_trait]
pub trait BackupRuntimeResolver: Send + Sync {
    /// Resolves `pair_id` into live local/remote providers.
    async fn resolve(&self, pair_id: &str) -> SyncResult<BackupPairRuntime>;

    /// Optional shared `rclone` RC daemon for `BackupEngineBackend::Rclone`.
    async fn rclone_daemon(&self) -> Option<RcloneDaemon> {
        None
    }
}

/// Callback invoked for each [`BackupSchedulerEvent`].
pub type SchedulerEventCallback = Arc<dyn Fn(BackupSchedulerEvent) + Send + Sync>;

/// Automatic background backup supervisor supporting:
/// - timer-based periodic schedules (`interval_secs`)
/// - debounced filesystem-change triggers (`notify_change`)
/// - single-flight per-pair locking (zero overlapping runs)
/// - exponential retry backoff persisted in `SQLite`
/// - immutable post-backup snapshot creation, optional integrity verification,
///   and retention pruning
/// - honest `DeletionGuard` pause handling (never silently overrides)
pub struct BackupScheduler {
    sync_store: SyncStore,
    recovery_store: BackupRecoveryStore,
    resolver: Arc<dyn BackupRuntimeResolver>,
    pending_changes: Mutex<BTreeMap<String, i64>>,
    in_flight: Mutex<BTreeSet<String>>,
    on_event: Option<SchedulerEventCallback>,
}

impl BackupScheduler {
    /// Creates a new [`BackupScheduler`] backed by `sync_store` and `recovery_store`.
    #[must_use]
    pub fn new(
        sync_store: SyncStore,
        recovery_store: BackupRecoveryStore,
        resolver: Arc<dyn BackupRuntimeResolver>,
        on_event: Option<SchedulerEventCallback>,
    ) -> Self {
        Self {
            sync_store,
            recovery_store,
            resolver,
            pending_changes: Mutex::new(BTreeMap::new()),
            in_flight: Mutex::new(BTreeSet::new()),
            on_event,
        }
    }

    /// Signals a local filesystem change for `pair_id` (debounced by `schedule.debounce_secs`).
    pub async fn notify_change(&self, pair_id: &str) {
        let now = unix_epoch_ms();
        self.pending_changes
            .lock()
            .await
            .insert(pair_id.to_owned(), now);
    }

    /// Runs the supervision loop until `cancel` is triggered.
    pub async fn run_until_cancelled(&self, poll_interval: Duration, cancel: CancellationToken) {
        loop {
            if cancel.is_cancelled() {
                break;
            }
            if let Err(err) = self.run_due_once(&cancel).await {
                tracing::warn!(error = %err, "backup scheduler tick encountered error");
            }
            tokio::select! {
                () = cancel.cancelled() => break,
                () = tokio::time::sleep(poll_interval) => {}
            }
        }
    }

    /// Evaluates every configured schedule once and runs all due or debounced pairs.
    /// Returns the list of `pair_id`s that were attempted in this tick.
    pub async fn run_due_once(&self, cancel: &CancellationToken) -> SyncResult<Vec<String>> {
        let schedules = self.recovery_store.list_schedules().await?;
        let now = unix_epoch_ms();
        let mut attempted = Vec::new();

        for mut sched in schedules {
            if cancel.is_cancelled() {
                break;
            }
            if !self.is_due(&sched, now).await {
                continue;
            }
            if !self.try_acquire_pair(&sched.pair_id).await {
                continue;
            }

            attempted.push(sched.pair_id.clone());
            self.pending_changes.lock().await.remove(&sched.pair_id);
            self.execute_scheduled_pair(&mut sched, cancel).await;
            self.in_flight.lock().await.remove(&sched.pair_id);
        }

        Ok(attempted)
    }

    /// Executes a single scheduled backup immediately (respects single-flight lock).
    pub async fn run_pair_now(
        &self,
        pair_id: &str,
        cancel: &CancellationToken,
    ) -> SyncResult<BackupSnapshotRecord> {
        let mut sched = self
            .recovery_store
            .get_schedule(pair_id)
            .await?
            .unwrap_or_else(|| BackupScheduleConfig::new(pair_id, 3600));
        if !self.try_acquire_pair(pair_id).await {
            return Err(SyncError::InvalidConfig {
                reason: format!("backup pair '{pair_id}' is already running"),
            });
        }
        let result = self.run_pair_inner(&mut sched, cancel).await;
        self.in_flight.lock().await.remove(pair_id);
        result
    }

    async fn is_due(&self, sched: &BackupScheduleConfig, now: i64) -> bool {
        if let Some(next) = sched.next_run_at
            && now >= next
        {
            return true;
        }
        if sched.watch_enabled
            && let Some(&changed_at) = self.pending_changes.lock().await.get(&sched.pair_id)
        {
            let quiet_ms = secs_to_ms(sched.debounce_secs);
            if now.saturating_sub(changed_at) >= quiet_ms {
                return true;
            }
        }
        false
    }

    async fn try_acquire_pair(&self, pair_id: &str) -> bool {
        self.in_flight.lock().await.insert(pair_id.to_owned())
    }

    async fn execute_scheduled_pair(
        &self,
        sched: &mut BackupScheduleConfig,
        cancel: &CancellationToken,
    ) {
        self.emit(BackupSchedulerEvent::Started {
            pair_id: sched.pair_id.clone(),
            backend: sched.engine_backend,
        });

        let now = unix_epoch_ms();
        match self.run_pair_inner(sched, cancel).await {
            Ok(_snapshot) => {
                sched.consecutive_failures = 0;
                sched.last_error = None;
                sched.last_success_at = Some(now);
                sched.next_run_at = (sched.interval_secs > 0)
                    .then(|| now.saturating_add(secs_to_ms(sched.interval_secs)));
                sched.updated_at = now;
                let _ = self.recovery_store.upsert_schedule(sched).await;
            }
            Err(SyncError::DeletionGuard(msg)) => {
                sched.last_error = Some(msg.clone());
                sched.next_run_at = (sched.interval_secs > 0)
                    .then(|| now.saturating_add(secs_to_ms(sched.interval_secs)));
                sched.updated_at = now;
                let _ = self.recovery_store.upsert_schedule(sched).await;
                self.emit(BackupSchedulerEvent::PausedGuard {
                    pair_id: sched.pair_id.clone(),
                    reason: msg,
                });
            }
            Err(err) => {
                sched.consecutive_failures = sched.consecutive_failures.saturating_add(1);
                let err_text = err.to_string();
                sched.last_error = Some(err_text.clone());
                let retry_at = if sched.consecutive_failures <= sched.max_retries {
                    Some(now.saturating_add(sched.retry_delay_ms(sched.consecutive_failures)))
                } else {
                    (sched.interval_secs > 0)
                        .then(|| now.saturating_add(secs_to_ms(sched.interval_secs)))
                };
                sched.next_run_at = retry_at;
                sched.updated_at = now;
                let _ = self.recovery_store.upsert_schedule(sched).await;
                self.emit(BackupSchedulerEvent::Failed {
                    pair_id: sched.pair_id.clone(),
                    error: err_text,
                    retry_at,
                });
            }
        }
    }

    async fn run_pair_inner(
        &self,
        sched: &mut BackupScheduleConfig,
        cancel: &CancellationToken,
    ) -> SyncResult<BackupSnapshotRecord> {
        let runtime = self.resolver.resolve(&sched.pair_id).await?;
        if !runtime.pair.enabled {
            return Err(SyncError::InvalidConfig {
                reason: format!("sync pair '{}' is paused", runtime.pair.id),
            });
        }

        let run_id = match sched.engine_backend {
            BackupEngineBackend::Native => self.execute_native_backup(&runtime, cancel).await?,
            BackupEngineBackend::Rclone => self.execute_rclone_backup(&runtime, cancel).await?,
        };

        let snapshot = create_snapshot(
            &self.recovery_store,
            &runtime.pair,
            runtime.remote.as_ref(),
            run_id,
            Some("auto".to_owned()),
            sched.verify_after_backup,
            cancel,
        )
        .await?;

        let verified = if sched.verify_after_backup {
            let vrep = verify_snapshot(
                &self.recovery_store,
                &runtime.pair,
                runtime.remote.as_ref(),
                &snapshot.id,
                true,
                cancel,
            )
            .await?;
            Some(vrep.is_healthy())
        } else {
            None
        };

        let pruned = prune_snapshots(
            &self.recovery_store,
            &runtime.pair,
            runtime.remote.as_ref(),
            sched.retention_keep_versions,
            sched.retention_max_age_days,
        )
        .await?;

        self.emit(BackupSchedulerEvent::Completed {
            pair_id: sched.pair_id.clone(),
            snapshot: snapshot.clone(),
            verified,
            pruned_count: pruned.pruned_snapshot_ids.len(),
        });

        Ok(snapshot)
    }

    async fn execute_native_backup(
        &self,
        runtime: &BackupPairRuntime,
        cancel: &CancellationToken,
    ) -> SyncResult<Option<String>> {
        let engine = SyncEngine::new(self.sync_store.clone());
        let report = engine
            .execute(
                &runtime.pair,
                runtime.local.as_ref(),
                runtime.remote.as_ref(),
                &SyncExecuteOptions::default(),
                cancel,
            )
            .await?;
        match report.state {
            SyncRunState::Completed => Ok(Some(report.run_id)),
            SyncRunState::PausedGuard => Err(SyncError::DeletionGuard(report.errors.join("; "))),
            SyncRunState::Cancelled => Err(SyncError::Cancelled),
            SyncRunState::Failed | SyncRunState::Running => Err(SyncError::InvalidConfig {
                reason: format!("backup run failed: {}", report.errors.join("; ")),
            }),
        }
    }

    async fn execute_rclone_backup(
        &self,
        runtime: &BackupPairRuntime,
        cancel: &CancellationToken,
    ) -> SyncResult<Option<String>> {
        let daemon =
            self.resolver
                .rclone_daemon()
                .await
                .ok_or_else(|| {
                    SyncError::InvalidConfig {
                reason:
                    "rclone engine requested for backup, but no rclone binary/daemon is available"
                        .to_owned(),
            }
                })?;
        let src_fs = runtime
            .local_fs_path
            .clone()
            .ok_or_else(|| SyncError::InvalidConfig {
                reason: "rclone backup requires a local filesystem source path".to_owned(),
            })?;
        let dst_fs =
            runtime
                .remote_rclone_spec
                .clone()
                .ok_or_else(|| SyncError::InvalidConfig {
                    reason: "rclone backup requires a configured rclone remote destination"
                        .to_owned(),
                })?;
        let op = if runtime.pair.delete_policy == DeletePolicy::Mirror {
            "sync"
        } else {
            "copy"
        };
        let filter_rules = runtime
            .pair
            .ignore_patterns
            .iter()
            .map(|pat| format!("- {pat}"))
            .collect();
        let archive_prefix = crate::ignore::normalize_rel_path(&runtime.pair.archive_prefix);
        let run_stamp = unix_epoch_ms();
        let backup_dir = if archive_prefix.is_empty() {
            format!(
                "{}/rclone-history/{run_stamp}",
                dst_fs.trim_end_matches(['/', '\\'])
            )
        } else {
            format!(
                "{}/{archive_prefix}/rclone-history/{run_stamp}",
                dst_fs.trim_end_matches(['/', '\\'])
            )
        };
        let opts = RcloneSyncOptions {
            src_fs,
            dst_fs,
            create_empty_src_dirs: true,
            dry_run: false,
            backup_dir: Some(backup_dir),
            checksum: true,
            max_delete: if op == "sync" { Some(100) } else { None },
            filter_rules,
            transfers: None,
            checkers: None,
        };
        daemon
            .run_sync_operation(op, &opts, cancel)
            .await
            .map_err(SyncError::Storage)?;
        let _ = self
            .sync_store
            .touch_pair_last_run(&runtime.pair.id, unix_epoch_ms())
            .await;
        Ok(None)
    }

    fn emit(&self, event: BackupSchedulerEvent) {
        if let Some(ref cb) = self.on_event {
            cb(event);
        }
    }
}
