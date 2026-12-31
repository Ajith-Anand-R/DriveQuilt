//! Sync execution engine driving two [`StorageProvider`] instances safely with
//! streaming copies, `BLAKE3` verification, atomic conflict preservation, deletion
//! safety guards, and baseline persistence.

use std::collections::BTreeMap;

use drivequilt_core::{
    DriveQuiltError, EntryKind, OverwritePolicy, ProviderPath, TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    StorageProvider, TransferEndpoint, copy_between_providers, hash_provider_file,
};
use time::OffsetDateTime;
use time::macros::format_description;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{SyncError, SyncResult};
use crate::guard::DeletionGuard;
use crate::ignore::{IgnoreMatcher, normalize_rel_path};
use crate::models::{
    BaselineEntry, ConflictResolution, DeletePolicy, SnapshotEntry, SyncAction, SyncConflictKind,
    SyncConflictRecord, SyncExecuteOptions, SyncExecutionReport, SyncPairConfig, SyncPlan,
    SyncRunRecord, SyncRunState, SyncSummary, unix_epoch_ms,
};
use crate::planner::build_sync_plan;
use crate::store::SyncStore;

/// Executes one-way backups and conflict-aware bidirectional syncs backed by [`SyncStore`].
#[derive(Debug, Clone)]
pub struct SyncEngine {
    store: SyncStore,
}

impl SyncEngine {
    /// Creates a new [`SyncEngine`] using the supplied persistent [`SyncStore`].
    #[must_use]
    pub fn new(store: SyncStore) -> Self {
        Self { store }
    }

    /// Returns a reference to the backing [`SyncStore`].
    #[must_use]
    pub fn store(&self) -> &SyncStore {
        &self.store
    }

    /// Scans both providers, loads the persisted baseline, and builds a [`SyncPlan`]
    /// without mutating either storage provider or the metadata database.
    pub async fn plan(
        &self,
        config: &SyncPairConfig,
        local: &dyn StorageProvider,
        remote: &dyn StorageProvider,
        compute_checksums: bool,
        buffer_size: usize,
        cancel: &CancellationToken,
    ) -> SyncResult<SyncPlan> {
        config.validate()?;
        let matcher = build_matcher(config)?;
        let baseline = self.store.load_baselines(&config.id).await?;
        let local_snap = scan_provider(
            local,
            &config.local_root,
            &matcher,
            &config.archive_prefix,
            compute_checksums,
            buffer_size,
            cancel,
        )
        .await?;
        let remote_snap = scan_provider(
            remote,
            &config.remote_root,
            &matcher,
            &config.archive_prefix,
            compute_checksums,
            buffer_size,
            cancel,
        )
        .await?;

        let mut plan = build_sync_plan(config, &local_snap, &remote_snap, &baseline);
        let guard = DeletionGuard::new(config.delete_guard_pct, config.delete_guard_min_files);
        let baseline_files = baseline
            .values()
            .filter(|e| e.entry_kind == EntryKind::File)
            .count();
        plan.summary.guard_triggered = guard.check(
            baseline_files,
            plan.planned_local_deletes(),
            plan.planned_remote_deletes(),
        );
        Ok(plan)
    }

    /// Plans and executes a sync run against `local` and `remote`.
    ///
    /// Guarantees:
    /// - When `options.dry_run` is `true`, **zero** writes occur on either storage
    ///   provider or on `SQLite`.
    /// - When [`DeletionGuard`] trips and `!options.allow_large_delete`, execution
    ///   pauses immediately with [`SyncRunState::PausedGuard`] before any mutation.
    /// - `sync_baselines` is updated **only** after a verified write/rename/delete.
    /// - Conflicting edits never overwrite silently; preserved conflict copies use
    ///   `<stem>.conflict-<device>-<ts><ext>`.
    pub async fn execute(
        &self,
        config: &SyncPairConfig,
        local: &dyn StorageProvider,
        remote: &dyn StorageProvider,
        options: &SyncExecuteOptions,
        cancel: &CancellationToken,
    ) -> SyncResult<SyncExecutionReport> {
        config.validate()?;
        let run_id = Uuid::now_v7().to_string();
        let started_at = unix_epoch_ms();
        let ts_label = options
            .timestamp_label
            .clone()
            .unwrap_or_else(current_timestamp_label);

        let mut plan = self
            .plan(
                config,
                local,
                remote,
                options.compute_checksums_on_scan,
                options.buffer_size,
                cancel,
            )
            .await?;

        let guard_triggered = plan.summary.guard_triggered.clone();

        // Dry-run guarantees zero mutations to storage providers or SQLite.
        if options.dry_run {
            plan.summary.dry_run = true;
            let state = if guard_triggered.is_some() && !options.allow_large_delete {
                SyncRunState::PausedGuard
            } else {
                SyncRunState::Completed
            };
            let summary = plan.summary.clone();
            return Ok(SyncExecutionReport {
                run_id,
                state,
                plan,
                summary,
                conflicts_created: Vec::new(),
                errors: Vec::new(),
            });
        }

        let mut run_record = SyncRunRecord {
            id: run_id.clone(),
            pair_id: config.id.clone(),
            state: SyncRunState::Running,
            dry_run: false,
            pushed_count: 0,
            pulled_count: 0,
            deleted_local_count: 0,
            deleted_remote_count: 0,
            conflict_count: 0,
            guard_triggered: guard_triggered.is_some(),
            error_message: None,
            started_at,
            finished_at: None,
        };
        self.store.begin_run(&run_record).await?;

        // Pause safely before executing anything if deletion guard tripped.
        if let Some(guard_report) = guard_triggered.as_ref()
            && !options.allow_large_delete
        {
            run_record.state = SyncRunState::PausedGuard;
            run_record.guard_triggered = true;
            run_record.error_message = Some(guard_report.message.clone());
            run_record.finished_at = Some(unix_epoch_ms());
            self.store.finish_run(&run_record).await?;

            let summary = plan.summary.clone();
            return Ok(SyncExecutionReport {
                run_id,
                state: SyncRunState::PausedGuard,
                plan,
                summary,
                conflicts_created: Vec::new(),
                errors: vec![guard_report.message.clone()],
            });
        }

        let mut ctx = ExecContext {
            store: &self.store,
            config,
            local,
            remote,
            options,
            run_id: &run_id,
            ts_label: &ts_label,
            cancel,
            summary: SyncSummary {
                dry_run: false,
                guard_triggered,
                ..SyncSummary::default()
            },
            conflicts_created: Vec::new(),
            errors: Vec::new(),
            cancelled: false,
        };

        ctx.run_actions(&plan.actions).await;

        let ExecContext {
            summary,
            conflicts_created,
            errors,
            cancelled,
            ..
        } = ctx;

        self.finalize_run(
            config,
            &mut run_record,
            &plan.stale_baseline_paths,
            &summary,
            &errors,
            cancelled,
        )
        .await?;

        Ok(SyncExecutionReport {
            run_id,
            state: run_record.state,
            plan,
            summary,
            conflicts_created,
            errors,
        })
    }

    async fn finalize_run(
        &self,
        config: &SyncPairConfig,
        run_record: &mut SyncRunRecord,
        stale_baseline_paths: &[String],
        summary: &SyncSummary,
        errors: &[String],
        cancelled: bool,
    ) -> SyncResult<()> {
        if !cancelled && !stale_baseline_paths.is_empty() {
            self.store
                .delete_baseline_paths(&config.id, stale_baseline_paths)
                .await?;
        }

        let finished_at = unix_epoch_ms();
        let final_state = if cancelled {
            SyncRunState::Cancelled
        } else if !errors.is_empty() {
            SyncRunState::Failed
        } else {
            SyncRunState::Completed
        };

        run_record.state = final_state;
        run_record.pushed_count = summary.pushed;
        run_record.pulled_count = summary.pulled;
        run_record.deleted_local_count = summary.deleted_local;
        run_record.deleted_remote_count = summary.deleted_remote;
        run_record.conflict_count = summary.conflicts;
        run_record.error_message = if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        };
        run_record.finished_at = Some(finished_at);
        self.store.finish_run(run_record).await?;

        if final_state == SyncRunState::Completed {
            self.store
                .touch_pair_last_run(&config.id, finished_at)
                .await?;
        }
        Ok(())
    }

    /// Lists recorded conflicts for `pair_id`.
    pub async fn list_conflicts(
        &self,
        pair_id: &str,
        unresolved_only: bool,
    ) -> SyncResult<Vec<SyncConflictRecord>> {
        self.store.list_conflicts(pair_id, unresolved_only).await
    }

    /// Explicitly resolves a stored conflict record according to `resolution`.
    #[allow(clippy::too_many_arguments)]
    pub async fn resolve_conflict(
        &self,
        config: &SyncPairConfig,
        local: &dyn StorageProvider,
        remote: &dyn StorageProvider,
        conflict_id: &str,
        resolution: ConflictResolution,
        options: &SyncExecuteOptions,
        cancel: &CancellationToken,
    ) -> SyncResult<SyncConflictRecord> {
        let mut record = self
            .store
            .get_conflict(conflict_id)
            .await?
            .ok_or_else(|| SyncError::NotFound(format!("conflict '{conflict_id}'")))?;

        if record.pair_id != config.id {
            return Err(SyncError::ConflictResolution(format!(
                "conflict '{conflict_id}' belongs to pair '{}', not '{}'",
                record.pair_id, config.id
            )));
        }
        if record.resolution.is_some() {
            return Err(SyncError::ConflictResolution(format!(
                "conflict '{conflict_id}' is already resolved"
            )));
        }

        let local_path = join_provider_path(&config.local_root, &record.rel_path)?;
        let remote_path = join_provider_path(&config.remote_root, &record.rel_path)?;
        let ts_label = options
            .timestamp_label
            .clone()
            .unwrap_or_else(current_timestamp_label);

        match resolution {
            ConflictResolution::KeepBoth => {
                // Both sides (and any preserved conflict copy) remain intact.
            }
            ConflictResolution::KeepLocal => {
                if local.exists(&local_path).await? {
                    let entry = stream_verified_copy(
                        local,
                        &local_path,
                        remote,
                        &remote_path,
                        &record.rel_path,
                        options,
                        cancel,
                    )
                    .await?;
                    let base = BaselineEntry::from_snapshot(
                        &config.id,
                        &entry.0,
                        record.run_id.clone(),
                        unix_epoch_ms(),
                    );
                    self.store.upsert_baseline(&base).await?;
                } else if remote.exists(&remote_path).await? {
                    delete_or_archive(
                        remote,
                        &config.remote_root,
                        &record.rel_path,
                        config.delete_policy,
                        &config.archive_prefix,
                        &ts_label,
                        options,
                        cancel,
                    )
                    .await?;
                    self.store
                        .delete_baseline_paths(&config.id, std::slice::from_ref(&record.rel_path))
                        .await?;
                }
            }
            ConflictResolution::KeepRemote => {
                if remote.exists(&remote_path).await? {
                    let entry = stream_verified_copy(
                        remote,
                        &remote_path,
                        local,
                        &local_path,
                        &record.rel_path,
                        options,
                        cancel,
                    )
                    .await?;
                    let base = BaselineEntry::from_snapshot(
                        &config.id,
                        &entry.0,
                        record.run_id.clone(),
                        unix_epoch_ms(),
                    );
                    self.store.upsert_baseline(&base).await?;
                } else if local.exists(&local_path).await? {
                    delete_or_archive(
                        local,
                        &config.local_root,
                        &record.rel_path,
                        config.delete_policy,
                        &config.archive_prefix,
                        &ts_label,
                        options,
                        cancel,
                    )
                    .await?;
                    self.store
                        .delete_baseline_paths(&config.id, std::slice::from_ref(&record.rel_path))
                        .await?;
                }
            }
        }

        let resolved_at = unix_epoch_ms();
        self.store
            .resolve_conflict_record(conflict_id, resolution, resolved_at)
            .await?;
        record.resolution = Some(resolution);
        record.resolved_at = Some(resolved_at);
        Ok(record)
    }
}

struct ExecContext<'a> {
    store: &'a SyncStore,
    config: &'a SyncPairConfig,
    local: &'a dyn StorageProvider,
    remote: &'a dyn StorageProvider,
    options: &'a SyncExecuteOptions,
    run_id: &'a str,
    ts_label: &'a str,
    cancel: &'a CancellationToken,
    summary: SyncSummary,
    conflicts_created: Vec<SyncConflictRecord>,
    errors: Vec<String>,
    cancelled: bool,
}

impl ExecContext<'_> {
    async fn run_actions(&mut self, actions: &[SyncAction]) {
        for action in order_actions(actions) {
            if self.cancel.is_cancelled() {
                self.cancelled = true;
                break;
            }
            if let Err(err) = self.execute_action(action).await {
                if matches!(
                    err,
                    SyncError::Cancelled
                        | SyncError::Storage(DriveQuiltError::TransferCancelled { .. })
                ) {
                    self.cancelled = true;
                    break;
                }
                tracing::warn!(pair_id = %self.config.id, error = %err, "sync action failed");
                self.errors.push(err.to_string());
            }
        }
    }

    async fn execute_action(&mut self, action: &SyncAction) -> SyncResult<()> {
        match action {
            SyncAction::Push {
                rel_path, local, ..
            } => self.exec_push(rel_path, local).await,
            SyncAction::Pull {
                rel_path, remote, ..
            } => self.exec_pull(rel_path, remote).await,
            SyncAction::RenameRemote {
                from_path,
                to_path,
                entry,
            } => self.exec_rename_remote(from_path, to_path, entry).await,
            SyncAction::RenameLocal {
                from_path,
                to_path,
                entry,
            } => self.exec_rename_local(from_path, to_path, entry).await,
            SyncAction::DeleteRemote { rel_path, policy } => {
                self.exec_delete_remote(rel_path, *policy).await
            }
            SyncAction::DeleteLocal { rel_path, policy } => {
                self.exec_delete_local(rel_path, *policy).await
            }
            SyncAction::Conflict {
                rel_path,
                kind,
                local,
                remote,
                ..
            } => {
                self.exec_conflict(rel_path, *kind, local.as_deref(), remote.as_deref())
                    .await
            }
            SyncAction::Unchanged { rel_path } => {
                self.summary.unchanged = self.summary.unchanged.saturating_add(1);
                let _ = rel_path;
                Ok(())
            }
        }
    }

    async fn exec_push(&mut self, rel_path: &str, entry: &SnapshotEntry) -> SyncResult<()> {
        let src_path = join_provider_path(&self.config.local_root, rel_path)?;
        let dst_path = join_provider_path(&self.config.remote_root, rel_path)?;

        let verified_entry = if entry.entry_kind == EntryKind::Directory {
            self.remote.create_dir(&dst_path).await?;
            entry.clone()
        } else {
            // In backup mode, ALWAYS preserve the previous remote version in the immutable
            // content-addressed version store before updating the live mirror path.
            if self.config.mode == crate::models::SyncMode::OneWayBackup
                && self.remote.exists(&dst_path).await?
            {
                let prev_meta = self.remote.stat(&dst_path).await.ok();
                let prev_size = prev_meta.as_ref().and_then(|m| m.size_bytes);
                let _ = crate::recovery::archive_version_blob(
                    self.remote,
                    &self.config.remote_root,
                    rel_path,
                    &self.config.archive_prefix,
                    None,
                    prev_size,
                    self.cancel,
                )
                .await?;
            }
            let (snap, bytes) = stream_verified_copy(
                self.local,
                &src_path,
                self.remote,
                &dst_path,
                rel_path,
                self.options,
                self.cancel,
            )
            .await?;
            self.summary.bytes_transferred = self.summary.bytes_transferred.saturating_add(bytes);
            snap
        };

        let base = BaselineEntry::from_snapshot(
            &self.config.id,
            &verified_entry,
            Some(self.run_id.to_owned()),
            unix_epoch_ms(),
        );
        self.store.upsert_baseline(&base).await?;
        self.summary.pushed = self.summary.pushed.saturating_add(1);
        Ok(())
    }

    async fn exec_pull(&mut self, rel_path: &str, entry: &SnapshotEntry) -> SyncResult<()> {
        let src_path = join_provider_path(&self.config.remote_root, rel_path)?;
        let dst_path = join_provider_path(&self.config.local_root, rel_path)?;

        let verified_entry = if entry.entry_kind == EntryKind::Directory {
            self.local.create_dir(&dst_path).await?;
            entry.clone()
        } else {
            let (snap, bytes) = stream_verified_copy(
                self.remote,
                &src_path,
                self.local,
                &dst_path,
                rel_path,
                self.options,
                self.cancel,
            )
            .await?;
            self.summary.bytes_transferred = self.summary.bytes_transferred.saturating_add(bytes);
            snap
        };

        let base = BaselineEntry::from_snapshot(
            &self.config.id,
            &verified_entry,
            Some(self.run_id.to_owned()),
            unix_epoch_ms(),
        );
        self.store.upsert_baseline(&base).await?;
        self.summary.pulled = self.summary.pulled.saturating_add(1);
        Ok(())
    }

    async fn exec_rename_remote(
        &mut self,
        from_path: &str,
        to_path: &str,
        entry: &SnapshotEntry,
    ) -> SyncResult<()> {
        let from_p = join_provider_path(&self.config.remote_root, from_path)?;
        let to_p = join_provider_path(&self.config.remote_root, to_path)?;
        let bytes = rename_or_copy_delete(
            self.remote,
            &from_p,
            &to_p,
            to_path,
            self.options,
            self.cancel,
        )
        .await?;
        self.summary.bytes_transferred = self.summary.bytes_transferred.saturating_add(bytes);

        let now = unix_epoch_ms();
        let new_meta = self.remote.stat(&to_p).await?;
        let mut updated = entry.clone();
        updated.rel_path = to_path.to_owned();
        if let Some(m) = new_meta.modified_at {
            updated.modified_at = Some(offset_to_epoch_ms(m));
        }
        updated.size_bytes = new_meta.size_bytes.or(updated.size_bytes);
        let base = BaselineEntry::from_snapshot(
            &self.config.id,
            &updated,
            Some(self.run_id.to_owned()),
            now,
        );
        self.store.upsert_baseline(&base).await?;
        self.store
            .delete_baseline_paths(&self.config.id, &[from_path.to_owned()])
            .await?;
        self.summary.renamed_remote = self.summary.renamed_remote.saturating_add(1);
        Ok(())
    }

    async fn exec_rename_local(
        &mut self,
        from_path: &str,
        to_path: &str,
        entry: &SnapshotEntry,
    ) -> SyncResult<()> {
        let from_p = join_provider_path(&self.config.local_root, from_path)?;
        let to_p = join_provider_path(&self.config.local_root, to_path)?;
        let bytes = rename_or_copy_delete(
            self.local,
            &from_p,
            &to_p,
            to_path,
            self.options,
            self.cancel,
        )
        .await?;
        self.summary.bytes_transferred = self.summary.bytes_transferred.saturating_add(bytes);

        let now = unix_epoch_ms();
        let new_meta = self.local.stat(&to_p).await?;
        let mut updated = entry.clone();
        updated.rel_path = to_path.to_owned();
        if let Some(m) = new_meta.modified_at {
            updated.modified_at = Some(offset_to_epoch_ms(m));
        }
        updated.size_bytes = new_meta.size_bytes.or(updated.size_bytes);
        let base = BaselineEntry::from_snapshot(
            &self.config.id,
            &updated,
            Some(self.run_id.to_owned()),
            now,
        );
        self.store.upsert_baseline(&base).await?;
        self.store
            .delete_baseline_paths(&self.config.id, &[from_path.to_owned()])
            .await?;
        self.summary.renamed_local = self.summary.renamed_local.saturating_add(1);
        Ok(())
    }

    async fn exec_delete_remote(&mut self, rel_path: &str, policy: DeletePolicy) -> SyncResult<()> {
        if policy == DeletePolicy::Preserve {
            return Ok(());
        }
        delete_or_archive(
            self.remote,
            &self.config.remote_root,
            rel_path,
            policy,
            &self.config.archive_prefix,
            self.ts_label,
            self.options,
            self.cancel,
        )
        .await?;
        self.store
            .delete_baseline_paths(&self.config.id, &[rel_path.to_owned()])
            .await?;
        self.summary.deleted_remote = self.summary.deleted_remote.saturating_add(1);
        Ok(())
    }

    async fn exec_delete_local(&mut self, rel_path: &str, policy: DeletePolicy) -> SyncResult<()> {
        if policy == DeletePolicy::Preserve {
            return Ok(());
        }
        delete_or_archive(
            self.local,
            &self.config.local_root,
            rel_path,
            policy,
            &self.config.archive_prefix,
            self.ts_label,
            self.options,
            self.cancel,
        )
        .await?;
        self.store
            .delete_baseline_paths(&self.config.id, &[rel_path.to_owned()])
            .await?;
        self.summary.deleted_local = self.summary.deleted_local.saturating_add(1);
        Ok(())
    }

    async fn exec_conflict(
        &mut self,
        rel_path: &str,
        kind: SyncConflictKind,
        local_entry: Option<&SnapshotEntry>,
        remote_entry: Option<&SnapshotEntry>,
    ) -> SyncResult<()> {
        let preserved_path = match kind {
            SyncConflictKind::ModifiedModified => {
                // Keep original local at `rel_path` and original remote at `rel_path`.
                // Preserve remote's version alongside local using `<stem>.conflict-<device>-<ts><ext>`.
                if let Some(rem) = remote_entry
                    && rem.entry_kind == EntryKind::File
                {
                    let conflict_rel = find_unique_conflict_path(
                        self.local,
                        &self.config.local_root,
                        rel_path,
                        &self.config.device_label,
                        self.ts_label,
                    )
                    .await?;
                    let src_p = join_provider_path(&self.config.remote_root, rel_path)?;
                    let dst_p = join_provider_path(&self.config.local_root, &conflict_rel)?;
                    let (_, bytes) = stream_verified_copy(
                        self.remote,
                        &src_p,
                        self.local,
                        &dst_p,
                        &conflict_rel,
                        self.options,
                        self.cancel,
                    )
                    .await?;
                    self.summary.bytes_transferred =
                        self.summary.bytes_transferred.saturating_add(bytes);
                    Some(conflict_rel)
                } else {
                    None
                }
            }
            SyncConflictKind::ModifiedDeleted => {
                // Preserve modified local copy untouched at `rel_path`.
                Some(rel_path.to_owned())
            }
            SyncConflictKind::DeletedModified => {
                // Preserve modified remote copy intact, and materialize a conflict copy locally.
                if let Some(rem) = remote_entry
                    && rem.entry_kind == EntryKind::File
                {
                    let conflict_rel = find_unique_conflict_path(
                        self.local,
                        &self.config.local_root,
                        rel_path,
                        &self.config.device_label,
                        self.ts_label,
                    )
                    .await?;
                    let src_p = join_provider_path(&self.config.remote_root, rel_path)?;
                    let dst_p = join_provider_path(&self.config.local_root, &conflict_rel)?;
                    let (_, bytes) = stream_verified_copy(
                        self.remote,
                        &src_p,
                        self.local,
                        &dst_p,
                        &conflict_rel,
                        self.options,
                        self.cancel,
                    )
                    .await?;
                    self.summary.bytes_transferred =
                        self.summary.bytes_transferred.saturating_add(bytes);
                    Some(conflict_rel)
                } else {
                    Some(rel_path.to_owned())
                }
            }
            SyncConflictKind::TypeMismatch => None,
        };

        let record = SyncConflictRecord {
            id: Uuid::now_v7().to_string(),
            pair_id: self.config.id.clone(),
            run_id: Some(self.run_id.to_owned()),
            rel_path: rel_path.to_owned(),
            conflict_kind: kind,
            local_size: local_entry.and_then(|e| e.size_bytes),
            remote_size: remote_entry.and_then(|e| e.size_bytes),
            local_modified_at: local_entry.and_then(|e| e.modified_at),
            remote_modified_at: remote_entry.and_then(|e| e.modified_at),
            local_checksum: local_entry.and_then(|e| e.checksum_value.clone()),
            remote_checksum: remote_entry.and_then(|e| e.checksum_value.clone()),
            preserved_path,
            resolution: None,
            resolved_at: None,
            created_at: unix_epoch_ms(),
        };
        self.store.record_conflict(&record).await?;
        self.conflicts_created.push(record);
        self.summary.conflicts = self.summary.conflicts.saturating_add(1);
        Ok(())
    }
}

/// Formats a deterministic conflict-copy relative path:
/// `<stem>.conflict-<device>-<ts><ext>`.
#[must_use]
pub fn format_conflict_path(rel_path: &str, device_label: &str, ts_label: &str) -> String {
    let normalized = normalize_rel_path(rel_path);
    let safe_device = sanitize_label(device_label);
    let safe_ts = sanitize_label(ts_label);

    let (parent, name) = match normalized.rsplit_once('/') {
        Some((p, n)) => (Some(p), n),
        None => (None, normalized.as_str()),
    };

    let (stem, ext) = split_stem_ext(name);
    let conflict_name = format!("{stem}.conflict-{safe_device}-{safe_ts}{ext}");
    match parent {
        Some(p) => format!("{p}/{conflict_name}"),
        None => conflict_name,
    }
}

async fn find_unique_conflict_path(
    provider: &dyn StorageProvider,
    root: &str,
    rel_path: &str,
    device_label: &str,
    ts_label: &str,
) -> SyncResult<String> {
    let candidate = format_conflict_path(rel_path, device_label, ts_label);
    let p = join_provider_path(root, &candidate)?;
    if !provider.exists(&p).await? {
        return Ok(candidate);
    }

    for suffix in 1..=100u32 {
        let bumped_ts = format!("{ts_label}-{suffix}");
        let alt = format_conflict_path(rel_path, device_label, &bumped_ts);
        let alt_p = join_provider_path(root, &alt)?;
        if !provider.exists(&alt_p).await? {
            return Ok(alt);
        }
    }

    let uuid_ts = format!("{ts_label}-{}", Uuid::now_v7().simple());
    Ok(format_conflict_path(rel_path, device_label, &uuid_ts))
}

async fn stream_verified_copy(
    src: &dyn StorageProvider,
    src_path: &ProviderPath,
    dst: &dyn StorageProvider,
    dst_path: &ProviderPath,
    rel_path: &str,
    options: &SyncExecuteOptions,
    cancel: &CancellationToken,
) -> SyncResult<(SnapshotEntry, u64)> {
    ensure_parent_dir(dst, dst_path).await?;

    let src_id = src.descriptor().id;
    let dst_id = dst.descriptor().id;
    let src_vp = VirtualPath::from_parts(&src_id, src_path);
    let dst_vp = VirtualPath::from_parts(&dst_id, dst_path);

    let xfer_opts = TransferOptions {
        buffer_size: options.buffer_size,
        overwrite: OverwritePolicy::Overwrite,
        verify_blake3: options.verify_blake3,
    };

    let summary = copy_between_providers(
        TransferEndpoint {
            provider: src,
            path: src_path,
            label: &src_vp,
        },
        TransferEndpoint {
            provider: dst,
            path: dst_path,
            label: &dst_vp,
        },
        &xfer_opts,
        cancel,
        None,
    )
    .await?;

    let dst_meta = dst.stat(dst_path).await?;
    let (checksum_kind, checksum_value) = if let Some(cs) = summary.checksum {
        (Some("blake3".to_owned()), Some(cs.value))
    } else if let Some(cs) = dst_meta.checksum {
        (
            Some(format!("{:?}", cs.algorithm).to_ascii_lowercase()),
            Some(cs.value),
        )
    } else {
        (None, None)
    };

    let snap = SnapshotEntry {
        rel_path: rel_path.to_owned(),
        entry_kind: EntryKind::File,
        size_bytes: dst_meta.size_bytes.or(Some(summary.bytes_transferred)),
        modified_at: dst_meta.modified_at.map(offset_to_epoch_ms),
        checksum_kind,
        checksum_value,
        native_id: dst_meta.file_id.map(|id| id.to_string()),
    };

    Ok((snap, summary.bytes_transferred))
}

async fn rename_or_copy_delete(
    provider: &dyn StorageProvider,
    from: &ProviderPath,
    to: &ProviderPath,
    to_rel: &str,
    options: &SyncExecuteOptions,
    cancel: &CancellationToken,
) -> SyncResult<u64> {
    ensure_parent_dir(provider, to).await?;
    if provider.capabilities().rename {
        provider.rename(from, to, OverwritePolicy::Fail).await?;
        return Ok(0);
    }

    let (_, bytes) =
        stream_verified_copy(provider, from, provider, to, to_rel, options, cancel).await?;
    // Delete source ONLY after verified copy succeeds.
    provider.delete_file(from).await?;
    Ok(bytes)
}

#[allow(clippy::too_many_arguments)]
async fn delete_or_archive(
    provider: &dyn StorageProvider,
    root: &str,
    rel_path: &str,
    policy: DeletePolicy,
    archive_prefix: &str,
    ts_label: &str,
    options: &SyncExecuteOptions,
    cancel: &CancellationToken,
) -> SyncResult<()> {
    let target = join_provider_path(root, rel_path)?;
    let meta = match provider.stat(&target).await {
        Ok(m) => m,
        Err(DriveQuiltError::NotFound { .. }) => return Ok(()),
        Err(err) => return Err(err.into()),
    };

    match policy {
        DeletePolicy::Preserve => Ok(()),
        DeletePolicy::Mirror => {
            if meta.kind == EntryKind::Directory {
                provider.delete_empty_dir(&target).await?;
            } else {
                provider.delete_file(&target).await?;
            }
            Ok(())
        }
        DeletePolicy::TrashOrArchive => {
            if meta.kind == EntryKind::Directory {
                // Only remove empty directories; archived files carry their parent path.
                match provider.delete_empty_dir(&target).await {
                    Ok(()) | Err(DriveQuiltError::DirectoryNotEmpty { .. }) => return Ok(()),
                    Err(err) => return Err(err.into()),
                }
            }
            let archive_rel = format!(
                "{}/{}/{}",
                normalize_rel_path(archive_prefix),
                sanitize_label(ts_label),
                normalize_rel_path(rel_path)
            );
            let archive_path = join_provider_path(root, &archive_rel)?;
            let _ = rename_or_copy_delete(
                provider,
                &target,
                &archive_path,
                &archive_rel,
                options,
                cancel,
            )
            .await?;
            Ok(())
        }
    }
}

async fn ensure_parent_dir(provider: &dyn StorageProvider, path: &ProviderPath) -> SyncResult<()> {
    if let Some(parent) = path.parent()
        && !parent.is_root()
    {
        provider.create_dir(&parent).await?;
    }
    Ok(())
}

async fn scan_provider(
    provider: &dyn StorageProvider,
    root: &str,
    matcher: &IgnoreMatcher,
    archive_prefix: &str,
    compute_checksums: bool,
    buffer_size: usize,
    cancel: &CancellationToken,
) -> SyncResult<BTreeMap<String, SnapshotEntry>> {
    let root_path = parse_root_path(root)?;
    if !provider.exists(&root_path).await? {
        return Ok(BTreeMap::new());
    }

    let mut result = BTreeMap::new();
    let mut stack = vec![root_path.clone()];

    while let Some(dir_path) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(SyncError::Cancelled);
        }

        let entries = match provider.list(&dir_path).await {
            Ok(list) => list,
            Err(DriveQuiltError::NotFound { .. }) => continue,
            Err(err) => return Err(err.into()),
        };

        for meta in entries {
            let Some(rel_path) = strip_root_prefix(&root_path, &meta.path) else {
                continue;
            };
            if rel_path.is_empty() {
                continue;
            }
            let is_dir = meta.kind == EntryKind::Directory;
            if is_archive_path(&rel_path, archive_prefix) || matcher.is_ignored(&rel_path, is_dir) {
                continue;
            }

            if is_dir {
                stack.push(meta.path.clone());
                continue;
            }
            if meta.kind != EntryKind::File {
                continue;
            }

            let (checksum_kind, checksum_value) = if let Some(cs) = meta.checksum {
                (
                    Some(format!("{:?}", cs.algorithm).to_ascii_lowercase()),
                    Some(cs.value),
                )
            } else if compute_checksums {
                let hex = hash_provider_file(provider, &meta.path, buffer_size, cancel).await?;
                (Some("blake3".to_owned()), Some(hex))
            } else {
                (None, None)
            };

            result.insert(
                rel_path.clone(),
                SnapshotEntry {
                    rel_path,
                    entry_kind: EntryKind::File,
                    size_bytes: meta.size_bytes,
                    modified_at: meta.modified_at.map(offset_to_epoch_ms),
                    checksum_kind,
                    checksum_value,
                    native_id: meta.file_id.map(|id| id.to_string()),
                },
            );
        }
    }

    Ok(result)
}

fn build_matcher(config: &SyncPairConfig) -> SyncResult<IgnoreMatcher> {
    let mut patterns = config.ignore_patterns.clone();
    let archive = normalize_rel_path(&config.archive_prefix);
    if !archive.is_empty() {
        patterns.push(format!("{archive}/"));
    }
    IgnoreMatcher::with_defaults(patterns)
}

fn is_archive_path(rel_path: &str, archive_prefix: &str) -> bool {
    let norm_archive = normalize_rel_path(archive_prefix);
    if norm_archive.is_empty() {
        return false;
    }
    rel_path == norm_archive || rel_path.starts_with(&format!("{norm_archive}/"))
}

fn order_actions(actions: &[SyncAction]) -> Vec<&SyncAction> {
    let mut renames = Vec::new();
    let mut conflicts = Vec::new();
    let mut transfers = Vec::new();
    let mut deletes = Vec::new();
    let mut unchanged = Vec::new();

    for action in actions {
        match action {
            SyncAction::RenameLocal { .. } | SyncAction::RenameRemote { .. } => {
                renames.push(action);
            }
            SyncAction::Conflict { .. } => conflicts.push(action),
            SyncAction::Push { .. } | SyncAction::Pull { .. } => transfers.push(action),
            SyncAction::DeleteLocal { .. } | SyncAction::DeleteRemote { .. } => {
                deletes.push(action);
            }
            SyncAction::Unchanged { .. } => unchanged.push(action),
        }
    }

    renames.extend(conflicts);
    renames.extend(transfers);
    renames.extend(deletes);
    renames.extend(unchanged);
    renames
}

fn parse_root_path(root: &str) -> SyncResult<ProviderPath> {
    let norm = normalize_rel_path(root);
    if norm.is_empty() {
        Ok(ProviderPath::root())
    } else {
        ProviderPath::parse(&norm).map_err(|err| SyncError::InvalidPath {
            path: root.to_owned(),
            reason: err.to_string(),
        })
    }
}

fn join_provider_path(root: &str, rel_path: &str) -> SyncResult<ProviderPath> {
    let norm_root = normalize_rel_path(root);
    let norm_rel = normalize_rel_path(rel_path);
    let joined = if norm_root.is_empty() {
        norm_rel
    } else if norm_rel.is_empty() {
        norm_root
    } else {
        format!("{norm_root}/{norm_rel}")
    };
    if joined.is_empty() {
        return Ok(ProviderPath::root());
    }
    ProviderPath::parse(&joined).map_err(|err| SyncError::InvalidPath {
        path: joined,
        reason: err.to_string(),
    })
}

fn strip_root_prefix(root: &ProviderPath, entry: &ProviderPath) -> Option<String> {
    if root.is_root() {
        return Some(entry.as_str().to_owned());
    }
    let prefix = format!("{}/", root.as_str());
    entry.as_str().strip_prefix(&prefix).map(ToOwned::to_owned)
}

fn split_stem_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(idx) if idx > 0 => (&name[..idx], &name[idx..]),
        _ => (name, ""),
    }
}

fn sanitize_label(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "device".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn current_timestamp_label() -> String {
    let fmt = format_description!("[year][month][day]T[hour][minute][second]Z");
    OffsetDateTime::now_utc()
        .format(&fmt)
        .unwrap_or_else(|_| unix_epoch_ms().to_string())
}

fn offset_to_epoch_ms(dt: OffsetDateTime) -> i64 {
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_path_formatting_handles_extensions_and_dotfiles() {
        assert_eq!(
            format_conflict_path("docs/report.pdf", "my laptop", "20261230T120000Z"),
            "docs/report.conflict-my-laptop-20261230T120000Z.pdf"
        );
        assert_eq!(
            format_conflict_path("README", "pc-1", "20261230T120000Z"),
            "README.conflict-pc-1-20261230T120000Z"
        );
        assert_eq!(
            format_conflict_path("sub/.env", "dev", "t1"),
            "sub/.env.conflict-dev-t1"
        );
    }
}
