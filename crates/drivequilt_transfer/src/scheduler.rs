//! Durable transfer job scheduler with bounded global + per-provider concurrency,
//! `backon` jittered exponential backoff, crash recovery, and verified safe `move`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use backon::{BackoffBuilder, ExponentialBuilder};
use drivequilt_core::{
    ChecksumAlgorithm, DEFAULT_BUFFER_SIZE, DriveQuiltError, DriveQuiltResult, EntryKind,
    OverwritePolicy, ProviderPath, TransferOptions, TransferProgress, VirtualPath,
};
use drivequilt_metadata::{MetadataDb, TransferJobRecord, TransferJobState, TransferOpKind};
use drivequilt_storage::{
    ProgressCallback, StorageProvider, StorageRegistry, TransferEndpoint,
    copy_between_providers_checked, download_to_local_file, upload_local_file,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Optional callback notifying UI/CLI callers when a job changes state or streams bytes.
pub type JobEventCallback = Arc<dyn Fn(&str, TransferJobState, u64, Option<u64>) + Send + Sync>;

/// Tunable parameters for [`TransferEngine`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferEngineConfig {
    /// Maximum concurrent active jobs across all providers.
    pub max_concurrent: usize,
    /// Maximum concurrent active jobs touching any single provider.
    pub per_provider_limit: usize,
    /// Maximum retry attempts before a job transitions to `failed`.
    pub max_retries: u32,
    /// Bounded streaming buffer size in bytes.
    pub buffer_size: usize,
    /// Always verify `BLAKE3` digest (`move` forces verification regardless of this flag).
    pub verify_blake3: bool,
    /// Base backoff delay for first retry in milliseconds.
    pub base_retry_ms: u64,
    /// Maximum backoff delay cap in milliseconds.
    pub max_retry_ms: u64,
}

impl Default for TransferEngineConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 4,
            per_provider_limit: 2,
            max_retries: 3,
            buffer_size: DEFAULT_BUFFER_SIZE,
            verify_blake3: true,
            base_retry_ms: 500,
            max_retry_ms: 30_000,
        }
    }
}

/// Summary returned by [`TransferEngine::run_until_idle`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferEngineSummary {
    /// Jobs that reached `completed`.
    pub completed: u64,
    /// Jobs requeued for retry after a transient failure.
    pub retried: u64,
    /// Jobs that reached `failed`.
    pub failed: u64,
    /// Jobs interrupted/cancelled during this run.
    pub cancelled: u64,
    /// Jobs recovered from a prior crash on startup.
    pub recovered_on_startup: u64,
}

/// Durable transfer scheduler backed by [`MetadataDb`] and [`StorageRegistry`].
#[derive(Clone)]
pub struct TransferEngine {
    db: MetadataDb,
    registry: Arc<StorageRegistry>,
    cfg: TransferEngineConfig,
    provider_locks: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl TransferEngine {
    /// Creates a new durable transfer engine.
    #[must_use]
    pub fn new(db: MetadataDb, registry: Arc<StorageRegistry>, cfg: TransferEngineConfig) -> Self {
        Self {
            db,
            registry,
            cfg,
            provider_locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Runs startup crash recovery on any jobs left in `running` or `verifying`.
    pub async fn recover_on_startup(&self) -> DriveQuiltResult<u64> {
        self.db
            .recover_interrupted_jobs(self.cfg.max_retries, now_epoch_ms())
            .await
            .map_err(DriveQuiltError::from)
    }

    /// Durably enqueues a `copy` or `move` job between virtual paths.
    pub async fn enqueue_virtual(
        &self,
        op_kind: TransferOpKind,
        src: &VirtualPath,
        dst: &VirtualPath,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<TransferJobRecord> {
        if !matches!(op_kind, TransferOpKind::Copy | TransferOpKind::Move) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "enqueue_virtual expects copy or move, got {}",
                    op_kind.as_str()
                ),
            });
        }
        let src_id = src
            .resolve()?
            .map(|(id, _)| id.to_string())
            .ok_or_else(|| DriveQuiltError::InvalidVirtualPath {
                path: src.to_string(),
                reason: "cannot transfer namespace root".to_owned(),
            })?;
        let dst_id = dst
            .resolve()?
            .map(|(id, _)| id.to_string())
            .ok_or_else(|| DriveQuiltError::InvalidVirtualPath {
                path: dst.to_string(),
                reason: "cannot transfer to namespace root".to_owned(),
            })?;

        let now = now_epoch_ms();
        let job = TransferJobRecord {
            id: Uuid::now_v7().to_string(),
            op_kind,
            state: TransferJobState::Queued,
            src_account_id: Some(src_id),
            src_locator: src.to_string(),
            dst_account_id: Some(dst_id),
            dst_locator: dst.to_string(),
            total_bytes: None,
            transferred_bytes: 0,
            resume_token: None,
            expected_hash: None,
            error_message: None,
            retry_count: 0,
            next_retry_at: None,
            routing_reason: Some(encode_overwrite_policy(overwrite).to_owned()),
            created_at: now,
            updated_at: now,
        };
        self.db.enqueue_transfer_job(job.clone()).await?;
        Ok(job)
    }

    /// Durably enqueues a local OS file `upload` or `download` job.
    pub async fn enqueue_local_transfer(
        &self,
        op_kind: TransferOpKind,
        src_locator: String,
        src_account_id: Option<String>,
        dst_locator: String,
        dst_account_id: Option<String>,
        overwrite: OverwritePolicy,
    ) -> DriveQuiltResult<TransferJobRecord> {
        if !matches!(op_kind, TransferOpKind::Upload | TransferOpKind::Download) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "enqueue_local_transfer expects upload or download, got {}",
                    op_kind.as_str()
                ),
            });
        }
        let now = now_epoch_ms();
        let job = TransferJobRecord {
            id: Uuid::now_v7().to_string(),
            op_kind,
            state: TransferJobState::Queued,
            src_account_id,
            src_locator,
            dst_account_id,
            dst_locator,
            total_bytes: None,
            transferred_bytes: 0,
            resume_token: None,
            expected_hash: None,
            error_message: None,
            retry_count: 0,
            next_retry_at: None,
            routing_reason: Some(encode_overwrite_policy(overwrite).to_owned()),
            created_at: now,
            updated_at: now,
        };
        self.db.enqueue_transfer_job(job.clone()).await?;
        Ok(job)
    }

    /// Executes all ready queued jobs using a bounded concurrency pool until idle or cancelled.
    pub async fn run_until_idle(
        &self,
        cancel: &CancellationToken,
        on_event: Option<JobEventCallback>,
    ) -> DriveQuiltResult<TransferEngineSummary> {
        let mut summary = TransferEngineSummary {
            recovered_on_startup: self.recover_on_startup().await?,
            ..TransferEngineSummary::default()
        };

        let max_conc = self.cfg.max_concurrent.max(1);
        let global_sem = Arc::new(Semaphore::new(max_conc));
        let mut tasks: JoinSet<DriveQuiltResult<JobOutcome>> = JoinSet::new();
        let mut worker_error = None;

        'queue: loop {
            if cancel.is_cancelled() {
                break;
            }

            // Reclaim any finished worker results first.
            while let Some(res) = tasks.try_join_next() {
                if let Err(err) = record_outcome(&mut summary, res) {
                    worker_error = Some(err);
                    break 'queue;
                }
            }

            if global_sem.available_permits() == 0 {
                if let Some(res) = tasks.join_next().await
                    && let Err(err) = record_outcome(&mut summary, res)
                {
                    worker_error = Some(err);
                    break;
                }
                continue;
            }

            let now = now_epoch_ms();
            let next_job = match self.db.claim_next_transfer_job(now).await {
                Ok(job) => job,
                Err(err) => {
                    worker_error = Some(err.into());
                    break;
                }
            };
            if let Some(job) = next_job {
                let permit = Arc::clone(&global_sem)
                    .acquire_owned()
                    .await
                    .map_err(|e| DriveQuiltError::Internal(format!("semaphore closed: {e}")))?;
                let engine = self.clone();
                let tok = cancel.clone();
                let cb = on_event.clone();
                tasks.spawn(async move {
                    let _global_permit = permit;
                    engine.execute_claimed_job(job, tok, cb).await
                });
                continue;
            }

            // Nothing ready right now. Wait for active jobs, or sleep briefly if delayed retries exist.
            if !tasks.is_empty() {
                if let Some(res) = tasks.join_next().await
                    && let Err(err) = record_outcome(&mut summary, res)
                {
                    worker_error = Some(err);
                    break;
                }
                continue;
            }

            if let Some(wait_ms) = self.next_pending_retry_wait_ms(now).await? {
                let sleep_dur = Duration::from_millis(wait_ms.clamp(10, 5_000));
                tokio::select! {
                    () = tokio::time::sleep(sleep_dur) => {},
                    () = cancel.cancelled() => break,
                }
                continue;
            }

            break;
        }

        while let Some(res) = tasks.join_next().await {
            if let Err(err) = record_outcome(&mut summary, res) {
                worker_error.get_or_insert(err);
            }
        }

        if let Some(err) = worker_error {
            return Err(err);
        }

        Ok(summary)
    }

    async fn next_pending_retry_wait_ms(&self, now_ms: i64) -> DriveQuiltResult<Option<u64>> {
        let queued = self
            .db
            .list_transfer_jobs(Some(TransferJobState::Queued), 100)
            .await?;
        let earliest = queued.into_iter().filter_map(|j| j.next_retry_at).min();
        Ok(earliest.map(|ts| u64::try_from((ts - now_ms).max(0)).unwrap_or(0)))
    }

    async fn acquire_provider_permits(
        &self,
        job: &TransferJobRecord,
    ) -> DriveQuiltResult<Vec<OwnedSemaphorePermit>> {
        let mut keys: Vec<String> = Vec::new();
        if let Some(ref s) = job.src_account_id {
            keys.push(s.clone());
        }
        if let Some(ref d) = job.dst_account_id {
            keys.push(d.clone());
        }
        // Sort & deduplicate to guarantee deadlock-free lock acquisition order.
        keys.sort();
        keys.dedup();

        let limit = self.cfg.per_provider_limit.max(1);
        let mut permits = Vec::with_capacity(keys.len());
        for key in keys {
            let sem = {
                let mut map = self.provider_locks.lock().await;
                Arc::clone(
                    map.entry(key)
                        .or_insert_with(|| Arc::new(Semaphore::new(limit))),
                )
            };
            let p = sem.acquire_owned().await.map_err(|e| {
                DriveQuiltError::Internal(format!("provider semaphore closed: {e}"))
            })?;
            permits.push(p);
        }
        Ok(permits)
    }

    async fn execute_claimed_job(
        &self,
        job: TransferJobRecord,
        cancel: CancellationToken,
        on_event: Option<JobEventCallback>,
    ) -> DriveQuiltResult<JobOutcome> {
        let _permits = match self.acquire_provider_permits(&job).await {
            Ok(p) => p,
            Err(err) => return self.handle_job_failure(&job, &err, on_event.as_ref()).await,
        };

        if let Some(cb) = &on_event {
            cb(
                &job.id,
                TransferJobState::Running,
                job.transferred_bytes,
                job.total_bytes,
            );
        }

        let res = self.run_job_body(&job, &cancel, on_event.as_ref()).await;
        match res {
            Ok((bytes_done, digest, index_warning)) => {
                self.db
                    .update_transfer_job(
                        job.id.clone(),
                        TransferJobState::Completed,
                        Some(bytes_done),
                        bytes_done,
                        digest,
                        index_warning,
                        job.retry_count,
                        None,
                    )
                    .await?;
                if let Some(cb) = &on_event {
                    cb(
                        &job.id,
                        TransferJobState::Completed,
                        bytes_done,
                        Some(bytes_done),
                    );
                }
                Ok(JobOutcome::Completed)
            }
            Err(DriveQuiltError::TransferCancelled { .. }) => {
                self.db
                    .update_transfer_job(
                        job.id.clone(),
                        TransferJobState::Cancelled,
                        job.total_bytes,
                        job.transferred_bytes,
                        None,
                        Some("cancelled by caller".to_owned()),
                        job.retry_count,
                        None,
                    )
                    .await?;
                if let Some(cb) = &on_event {
                    cb(
                        &job.id,
                        TransferJobState::Cancelled,
                        job.transferred_bytes,
                        job.total_bytes,
                    );
                }
                Ok(JobOutcome::Cancelled)
            }
            Err(err) => self.handle_job_failure(&job, &err, on_event.as_ref()).await,
        }
    }

    async fn run_job_body(
        &self,
        job: &TransferJobRecord,
        cancel: &CancellationToken,
        on_event: Option<&JobEventCallback>,
    ) -> DriveQuiltResult<(u64, Option<String>, Option<String>)> {
        let overwrite = job
            .routing_reason
            .as_deref()
            .map_or(OverwritePolicy::Fail, decode_overwrite_policy);
        let identity = source_identity(job, overwrite)?;
        let must_verify =
            self.cfg.verify_blake3 || job.op_kind == TransferOpKind::Move || identity.is_some();
        let opts = TransferOptions {
            buffer_size: self.cfg.buffer_size,
            overwrite,
            verify_blake3: must_verify,
        };

        let progress_cb: Option<ProgressCallback> = on_event.map(|cb| {
            let cb_owned = Arc::clone(cb);
            let job_id = job.id.clone();
            Arc::new(move |p: TransferProgress| {
                cb_owned(
                    &job_id,
                    TransferJobState::Running,
                    p.bytes_transferred,
                    p.total_bytes,
                );
            }) as ProgressCallback
        });

        match job.op_kind {
            TransferOpKind::Copy | TransferOpKind::Move | TransferOpKind::Replicate => {
                self.run_copy_or_move_job(
                    job,
                    &opts,
                    identity,
                    cancel,
                    progress_cb.as_ref(),
                    on_event,
                )
                .await
            }
            TransferOpKind::Upload => {
                self.run_upload_job(job, &opts, cancel, progress_cb.as_ref())
                    .await
            }
            TransferOpKind::Download => {
                let src_vp = VirtualPath::parse(&job.src_locator)?;
                let (source_provider, src_rel) = self.registry.resolve(&src_vp)?;
                let summary = download_to_local_file(
                    TransferEndpoint {
                        provider: source_provider.as_ref(),
                        path: &src_rel,
                        label: &src_vp,
                    },
                    Path::new(&job.dst_locator),
                    &opts,
                    cancel,
                    progress_cb.as_ref(),
                )
                .await?;
                Ok((
                    summary.bytes_transferred,
                    summary.checksum.map(|c| c.value),
                    None,
                ))
            }
        }
    }

    async fn run_copy_or_move_job(
        &self,
        job: &TransferJobRecord,
        opts: &TransferOptions,
        identity: Option<&str>,
        cancel: &CancellationToken,
        progress_cb: Option<&ProgressCallback>,
        on_event: Option<&JobEventCallback>,
    ) -> DriveQuiltResult<(u64, Option<String>, Option<String>)> {
        let src_vp = VirtualPath::parse(&job.src_locator)?;
        let dst_vp = VirtualPath::parse(&job.dst_locator)?;
        let (source_provider, src_rel) = self.registry.resolve(&src_vp)?;
        let (target_provider, dst_rel) = self.registry.resolve(&dst_vp)?;

        let move_source = if job.op_kind == TransferOpKind::Move {
            Some(source_provider.stat(&src_rel).await?)
        } else {
            None
        };

        // Unified Operation Manager fast path: when both endpoints are local filesystem
        // providers and neither path is a symlink, delegate directly to `drivequilt_native_ops`
        // (`CopyFile2` unbuffered/restartable/atomic-replace on Windows).
        if job.op_kind != TransferOpKind::Move
            && let Some(outcome) = self
                .try_native_local_copy(
                    source_provider.as_ref(),
                    target_provider.as_ref(),
                    &src_rel,
                    &dst_rel,
                    &dst_vp,
                    opts,
                    identity,
                    cancel,
                    progress_cb,
                )
                .await?
        {
            return Ok(outcome);
        }

        let summary = copy_between_providers_checked(
            TransferEndpoint {
                provider: source_provider.as_ref(),
                path: &src_rel,
                label: &src_vp,
            },
            TransferEndpoint {
                provider: target_provider.as_ref(),
                path: &dst_rel,
                label: &dst_vp,
            },
            opts,
            cancel,
            progress_cb,
            identity,
        )
        .await?;

        let digest_hex = summary.checksum.as_ref().map(|c| c.value.clone());
        let verified_blake3 = summary
            .checksum
            .as_ref()
            .filter(|c| c.algorithm == ChecksumAlgorithm::Blake3)
            .map(|c| c.value.as_str());
        let mut warnings = Vec::new();
        if !summary.skipped
            && let Some(hex) = verified_blake3
            && let Some(warn) = self
                .register_completed_destination(
                    target_provider.as_ref(),
                    &dst_rel,
                    summary.bytes_transferred,
                    hex,
                )
                .await
        {
            warnings.push(warn);
        }
        if job.op_kind == TransferOpKind::Move && !summary.skipped {
            // DATA SAFETY INVARIANT: persist `verifying` + verified BLAKE3 hash
            // BEFORE deleting the source file.
            let Some(ref hex) = digest_hex else {
                return Err(DriveQuiltError::IntegrityMismatch {
                    path: dst_vp.to_string(),
                    expected: "verified BLAKE3 digest".to_owned(),
                    actual: "none returned".to_owned(),
                });
            };
            self.journal_move_verification(job, summary.bytes_transferred, hex, on_event)
                .await?;
            if let Some(original) = move_source.as_ref() {
                crate::source_guard::revalidate_move_source(
                    source_provider.as_ref(),
                    original,
                    hex,
                    self.cfg.buffer_size,
                    cancel,
                )
                .await?;
            }
            source_provider.delete_file(&src_rel).await?;
            if let Some(warn) = self
                .remove_moved_source_from_index(
                    source_provider.as_ref(),
                    &src_rel,
                    move_source.as_ref(),
                )
                .await
            {
                warnings.push(warn);
            }
        }
        let index_warning = (!warnings.is_empty()).then(|| warnings.join("; "));
        Ok((summary.bytes_transferred, digest_hex, index_warning))
    }

    #[allow(clippy::too_many_arguments)]
    async fn try_native_local_copy(
        &self,
        source_provider: &dyn StorageProvider,
        target_provider: &dyn StorageProvider,
        src_rel: &ProviderPath,
        dst_rel: &ProviderPath,
        dst_vp: &VirtualPath,
        opts: &TransferOptions,
        identity: Option<&str>,
        cancel: &CancellationToken,
        progress_cb: Option<&ProgressCallback>,
    ) -> DriveQuiltResult<Option<(u64, Option<String>, Option<String>)>> {
        let (Some(src_root), Some(dst_root)) = (
            source_provider.native_local_root(),
            target_provider.native_local_root(),
        ) else {
            return Ok(None);
        };
        let src_os = join_provider_path(src_root, src_rel);
        let dst_os = join_provider_path(dst_root, dst_rel);
        let src_safe = src_os.starts_with(src_root)
            && !src_rel.as_str().contains(".drivequilt-stage")
            && std::fs::symlink_metadata(&src_os)
                .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink());
        let dst_parent_safe = dst_os.parent().is_some_and(|p| p.starts_with(dst_root))
            && !dst_rel.as_str().contains(".drivequilt-stage");
        let dst_is_link =
            std::fs::symlink_metadata(&dst_os).is_ok_and(|m| m.file_type().is_symlink());
        let distinct =
            source_provider.descriptor().id != target_provider.descriptor().id || src_os != dst_os;
        if !(src_safe && dst_parent_safe && !dst_is_link && distinct) {
            return Ok(None);
        }

        let conflict = match opts.overwrite {
            OverwritePolicy::Fail => drivequilt_native_ops::ConflictPolicy::Fail,
            OverwritePolicy::Skip => drivequilt_native_ops::ConflictPolicy::Skip,
            OverwritePolicy::Overwrite => drivequilt_native_ops::ConflictPolicy::Replace,
        };
        let verify = if opts.verify_blake3 || identity.is_some() {
            drivequilt_native_ops::VerifyMode::FullBlake3
        } else {
            drivequilt_native_ops::VerifyMode::Quick
        };
        let native_opts = drivequilt_native_ops::CopyOptions {
            conflict,
            verify,
            threads: 2,
            expected_blake3: identity.and_then(parse_blake3_hex),
        };
        let ctrl = drivequilt_native_ops::OpControl::new();
        if cancel.is_cancelled() {
            ctrl.request_cancel();
        }
        let ctrl_bridge = Arc::clone(&ctrl);
        let cancel_watch = cancel.clone();
        let watcher = tokio::spawn(async move {
            cancel_watch.cancelled().await;
            ctrl_bridge.request_cancel();
        });
        let cb_opt = progress_cb.cloned();
        let native_res = tokio::task::spawn_blocking(move || {
            let progress_adapter = cb_opt.as_ref().map(|cb| {
                let cb_ref = Arc::clone(cb);
                move |p: drivequilt_native_ops::OpProgress| {
                    cb_ref(TransferProgress {
                        bytes_transferred: p.bytes_done,
                        total_bytes: (p.bytes_total > 0).then_some(p.bytes_total),
                    });
                }
            });
            let pf: Option<drivequilt_native_ops::ProgressFn<'_>> = progress_adapter
                .as_ref()
                .map(|f| f as drivequilt_native_ops::ProgressFn<'_>);
            drivequilt_native_ops::copy_file(&src_os, &dst_os, &native_opts, &ctrl, pf)
        })
        .await
        .map_err(|e| DriveQuiltError::Internal(format!("native copy task failed: {e}")))?;
        watcher.abort();
        let copied = native_res.map_err(|err| map_native_op_error(err, dst_vp))?;
        let index_warning = if !copied.skipped
            && let Some(ref hex) = copied.blake3_hex
        {
            self.register_completed_destination(target_provider, dst_rel, copied.bytes, hex)
                .await
        } else {
            None
        };
        Ok(Some((copied.bytes, copied.blake3_hex, index_warning)))
    }

    async fn run_upload_job(
        &self,
        job: &TransferJobRecord,
        opts: &TransferOptions,
        cancel: &CancellationToken,
        progress_cb: Option<&ProgressCallback>,
    ) -> DriveQuiltResult<(u64, Option<String>, Option<String>)> {
        let dst_vp = VirtualPath::parse(&job.dst_locator)?;
        let (target_provider, dst_rel) = self.registry.resolve(&dst_vp)?;
        let summary = upload_local_file(
            Path::new(&job.src_locator),
            TransferEndpoint {
                provider: target_provider.as_ref(),
                path: &dst_rel,
                label: &dst_vp,
            },
            opts,
            cancel,
            progress_cb,
        )
        .await?;
        let index_warning = if !summary.skipped
            && let Some(c) = summary
                .checksum
                .as_ref()
                .filter(|c| c.algorithm == ChecksumAlgorithm::Blake3)
        {
            self.register_completed_destination(
                target_provider.as_ref(),
                &dst_rel,
                summary.bytes_transferred,
                &c.value,
            )
            .await
        } else {
            None
        };
        Ok((
            summary.bytes_transferred,
            summary.checksum.map(|c| c.value),
            index_warning,
        ))
    }

    async fn register_completed_destination(
        &self,
        provider: &dyn StorageProvider,
        dst_rel: &ProviderPath,
        bytes_transferred: u64,
        blake3_hex: &str,
    ) -> Option<String> {
        let meta = match provider.stat(dst_rel).await {
            Ok(meta) => meta,
            Err(err) => {
                tracing::warn!(
                    provider = %provider.descriptor().id,
                    path = %dst_rel,
                    error = %err,
                    "completed transfer succeeded but destination stat for index registration failed"
                );
                return Some(format!(
                    "transfer succeeded, but updating the local index failed: {err}"
                ));
            }
        };
        if meta.kind != EntryKind::File
            || meta.size_bytes != Some(bytes_transferred)
            || (meta.modified_at.is_none() && meta.etag.is_none())
        {
            return None;
        }
        if let Err(err) = self
            .db
            .register_verified_transfer(
                provider.descriptor().id.to_string(),
                meta,
                blake3_hex.to_owned(),
                now_epoch_ms(),
            )
            .await
        {
            tracing::warn!(
                provider = %provider.descriptor().id,
                path = %dst_rel,
                error = %err,
                "completed transfer succeeded but content identity registration failed"
            );
            return Some(format!(
                "transfer succeeded, but recording verified content identity failed: {err}"
            ));
        }
        None
    }

    async fn remove_moved_source_from_index(
        &self,
        provider: &dyn StorageProvider,
        src_rel: &ProviderPath,
        move_source: Option<&drivequilt_core::EntryMetadata>,
    ) -> Option<String> {
        let logical_path = format!("/{}", src_rel.as_str().trim_matches('/'));
        let native_id = move_source
            .and_then(|meta| meta.file_id.as_ref())
            .map(ToString::to_string);
        if let Err(err) = self
            .db
            .remove_indexed_file(
                provider.descriptor().id.to_string(),
                logical_path,
                native_id,
            )
            .await
        {
            tracing::warn!(
                provider = %provider.descriptor().id,
                path = %src_rel,
                error = %err,
                "move succeeded but removing deleted source from index failed"
            );
            return Some(format!(
                "move succeeded, but removing the deleted source from the local index failed: {err}"
            ));
        }
        None
    }

    async fn journal_move_verification(
        &self,
        job: &TransferJobRecord,
        bytes: u64,
        hash: &str,
        on_event: Option<&JobEventCallback>,
    ) -> DriveQuiltResult<()> {
        self.db
            .update_transfer_job(
                job.id.clone(),
                TransferJobState::Verifying,
                Some(bytes),
                bytes,
                Some(hash.to_owned()),
                None,
                job.retry_count,
                None,
            )
            .await?;
        if let Some(callback) = on_event {
            callback(&job.id, TransferJobState::Verifying, bytes, Some(bytes));
        }
        Ok(())
    }

    async fn handle_job_failure(
        &self,
        job: &TransferJobRecord,
        err: &DriveQuiltError,
        on_event: Option<&JobEventCallback>,
    ) -> DriveQuiltResult<JobOutcome> {
        let retryable = is_retryable_error(err) && job.retry_count < self.cfg.max_retries;
        let msg = err.to_string();
        if retryable {
            let next_attempt = job.retry_count.saturating_add(1);
            let delay_ms = compute_backoff_ms(
                self.cfg.base_retry_ms,
                self.cfg.max_retry_ms,
                job.retry_count,
            );
            let retry_at = now_epoch_ms().saturating_add(i64::try_from(delay_ms).unwrap_or(5_000));
            tracing::warn!(
                job_id = %job.id,
                attempt = next_attempt,
                delay_ms,
                error = %msg,
                "transfer job failed transiently; scheduled retry"
            );
            self.db
                .update_transfer_job(
                    job.id.clone(),
                    TransferJobState::Queued,
                    job.total_bytes,
                    job.transferred_bytes,
                    None,
                    Some(msg),
                    next_attempt,
                    Some(retry_at),
                )
                .await?;
            if let Some(cb) = on_event {
                cb(
                    &job.id,
                    TransferJobState::Queued,
                    job.transferred_bytes,
                    job.total_bytes,
                );
            }
            Ok(JobOutcome::Retried)
        } else {
            tracing::error!(job_id = %job.id, error = %msg, "transfer job failed permanently");
            self.db
                .update_transfer_job(
                    job.id.clone(),
                    TransferJobState::Failed,
                    job.total_bytes,
                    job.transferred_bytes,
                    None,
                    Some(msg),
                    job.retry_count,
                    None,
                )
                .await?;
            if let Some(cb) = on_event {
                cb(
                    &job.id,
                    TransferJobState::Failed,
                    job.transferred_bytes,
                    job.total_bytes,
                );
            }
            Ok(JobOutcome::Failed)
        }
    }
}

enum JobOutcome {
    Completed,
    Retried,
    Failed,
    Cancelled,
}

fn record_outcome(
    summary: &mut TransferEngineSummary,
    res: Result<DriveQuiltResult<JobOutcome>, tokio::task::JoinError>,
) -> DriveQuiltResult<()> {
    let outcome =
        res.map_err(|err| DriveQuiltError::Internal(format!("transfer worker failed: {err}")))??;
    match outcome {
        JobOutcome::Completed => summary.completed = summary.completed.saturating_add(1),
        JobOutcome::Retried => summary.retried = summary.retried.saturating_add(1),
        JobOutcome::Failed => summary.failed = summary.failed.saturating_add(1),
        JobOutcome::Cancelled => summary.cancelled = summary.cancelled.saturating_add(1),
    }
    Ok(())
}

/// Computes a jittered exponential retry delay using `backon::ExponentialBuilder`.
#[must_use]
pub fn compute_backoff_ms(base_ms: u64, max_ms: u64, attempt_index: u32) -> u64 {
    let mut backoff = ExponentialBuilder::default()
        .with_min_delay(Duration::from_millis(base_ms.max(10)))
        .with_max_delay(Duration::from_millis(max_ms.max(base_ms).max(10)))
        .with_max_times(64)
        .with_jitter()
        .build();
    let mut delay = Duration::from_millis(base_ms.max(10));
    for _ in 0..=attempt_index {
        if let Some(next) = backoff.next() {
            delay = next;
        }
    }
    u64::try_from(delay.as_millis()).unwrap_or(max_ms)
}

/// Encodes an [`OverwritePolicy`] as a compact `transfer_jobs.routing_reason` string.
#[must_use]
pub const fn encode_overwrite_policy(policy: OverwritePolicy) -> &'static str {
    match policy {
        OverwritePolicy::Fail => "overwrite=fail",
        OverwritePolicy::Skip => "overwrite=skip",
        OverwritePolicy::Overwrite => "overwrite=overwrite",
    }
}

/// Decodes an [`OverwritePolicy`] from `transfer_jobs.routing_reason` (defaults to `Fail`).
#[must_use]
pub fn decode_overwrite_policy(tag: &str) -> OverwritePolicy {
    if tag.contains("overwrite=overwrite") {
        OverwritePolicy::Overwrite
    } else if tag.contains("overwrite=skip") {
        OverwritePolicy::Skip
    } else {
        OverwritePolicy::Fail
    }
}

fn decode_source_identity(tag: Option<&str>) -> DriveQuiltResult<Option<&str>> {
    let mut identities = tag
        .into_iter()
        .flat_map(|tag| tag.split(';'))
        .filter_map(|field| field.strip_prefix("source-blake3="));
    let Some(identity) = identities.next() else {
        return Ok(None);
    };
    if identities.next().is_some()
        || identity.len() != 64
        || !identity
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(DriveQuiltError::InvalidConfig {
            reason: "queued copy has an invalid source content identity".to_owned(),
        });
    }
    Ok(Some(identity))
}

fn source_identity(
    job: &TransferJobRecord,
    overwrite: OverwritePolicy,
) -> DriveQuiltResult<Option<&str>> {
    let identity = decode_source_identity(job.routing_reason.as_deref())?;
    if identity.is_some()
        && (job.op_kind != TransferOpKind::Copy || overwrite != OverwritePolicy::Fail)
    {
        return Err(DriveQuiltError::InvalidConfig {
            reason: "content-bound placement jobs must be non-overwriting copies".to_owned(),
        });
    }
    Ok(identity)
}

const fn is_retryable_error(err: &DriveQuiltError) -> bool {
    matches!(
        err,
        DriveQuiltError::TransferInterrupted { .. }
            | DriveQuiltError::ProviderUnavailable { .. }
            | DriveQuiltError::Io { .. }
    )
}

fn join_provider_path(root: &Path, rel: &ProviderPath) -> std::path::PathBuf {
    let mut out = root.to_path_buf();
    for seg in rel.segments() {
        out.push(seg);
    }
    out
}

fn parse_blake3_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn map_native_op_error(
    err: drivequilt_native_ops::NativeOpError,
    _dst_vp: &VirtualPath,
) -> DriveQuiltError {
    match err {
        drivequilt_native_ops::NativeOpError::Cancelled => DriveQuiltError::TransferCancelled {
            bytes_transferred: 0,
        },
        drivequilt_native_ops::NativeOpError::AlreadyExists { path } => {
            DriveQuiltError::AlreadyExists {
                path: path.display().to_string(),
            }
        }
        drivequilt_native_ops::NativeOpError::NotFound { path } => DriveQuiltError::NotFound {
            path: path.display().to_string(),
        },
        drivequilt_native_ops::NativeOpError::AccessDenied { path } => {
            DriveQuiltError::PermissionDenied {
                path: path.display().to_string(),
            }
        }
        drivequilt_native_ops::NativeOpError::VerificationFailed { path, reason } => {
            DriveQuiltError::IntegrityMismatch {
                path: path.display().to_string(),
                expected: "matching BLAKE3 digest".to_owned(),
                actual: reason,
            }
        }
        other => DriveQuiltError::Internal(other.to_string()),
    }
}

pub(crate) fn now_epoch_ms() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(secs.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{JobOutcome, TransferEngineSummary, decode_source_identity, record_outcome};
    use drivequilt_core::DriveQuiltError;

    #[test]
    fn source_identity_tags_are_strict() {
        let digest = "a".repeat(64);
        let tag = format!("overwrite=fail;source-blake3={digest}");
        assert_eq!(
            decode_source_identity(Some(&tag)).expect("valid"),
            Some(digest.as_str())
        );
        for invalid in [
            "overwrite=fail;source-blake3=short".to_owned(),
            format!(
                "overwrite=fail;source-blake3={};source-blake3={digest}",
                "b".repeat(64)
            ),
            format!("overwrite=fail;source-blake3={}", "A".repeat(64)),
        ] {
            assert!(decode_source_identity(Some(&invalid)).is_err());
        }
        assert_eq!(
            decode_source_identity(Some("overwrite=fail")).expect("legacy"),
            None
        );
    }

    #[test]
    fn failed_journal_update_is_not_counted_as_completed() {
        let mut summary = TransferEngineSummary::default();
        let result = record_outcome(
            &mut summary,
            Ok(Err(DriveQuiltError::Internal(
                "journal unavailable".to_owned(),
            ))),
        );
        assert!(matches!(result, Err(DriveQuiltError::Internal(_))));
        assert_eq!(summary.completed, 0);
        assert_eq!(summary.failed, 0);
        assert!(record_outcome(&mut summary, Ok(Ok(JobOutcome::Completed))).is_ok());
        assert_eq!(summary.completed, 1);
    }
}
