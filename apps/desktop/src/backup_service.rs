//! In-process automatic backup supervisor connecting `vendor/sd-fs-watcher`
//! filesystem events directly to `drivequilt_sync::BackupScheduler`.
//!
//! Responsibilities:
//! - Watches every enabled backup pair's `local_root` continuously.
//! - Forwards real FS change events to `BackupScheduler::notify_change(pair_id)`.
//! - Detects overdue/missed schedules on startup and triggers them safely.
//! - Detects external drive reconnection (destination transitioning offline -> online)
//!   and automatically re-queues pending/overdue backups.
//! - Publishes live status telemetry for the `DriveQuilt Protection` dashboard.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use drivequilt_core::ProviderId;
use drivequilt_native_index::sd_fs_watcher::{FsWatcher, WatchConfig, WatcherConfig};
use drivequilt_storage::{DriveQuiltConfig, LocalFsProvider, default_config_path};
use drivequilt_sync::{
    BackupPairRuntime, BackupRecoveryStore, BackupRuntimeResolver, BackupScheduler,
    BackupSchedulerEvent, SyncError, SyncStore,
};
use tokio_util::sync::CancellationToken;

use crate::backend::{load_runtime, open_metadata_db};

/// Live destination health snapshot surfaced inside Protection Mode.
#[derive(Debug, Clone)]
pub(crate) struct DestinationHealthItem {
    /// Pair ID.
    pub(crate) pair_id: String,
    /// Remote provider slug.
    pub(crate) remote_account: String,
    /// `true` when reachable right now.
    pub(crate) online: bool,
    /// Optional reason when offline or reconnecting.
    pub(crate) detail: String,
}

/// Live telemetry snapshot exposed to the Iced UI thread.
#[derive(Debug, Clone, Default)]
pub(crate) struct BackupServiceStatus {
    /// Whether the background supervisor loop is running.
    pub(crate) running: bool,
    /// Number of local backup roots currently watched.
    pub(crate) watched_roots: usize,
    /// Total FS change events forwarded to `BackupScheduler`.
    pub(crate) forwarded_events: u64,
    /// Number of missed/overdue schedules detected at last check.
    pub(crate) overdue_count: usize,
    /// Last human-readable event message.
    pub(crate) last_event: Option<String>,
    /// Live destination health per pair.
    pub(crate) destinations: Vec<DestinationHealthItem>,
    /// Monotonic counter bumped whenever UI should refresh backup data.
    pub(crate) change_seq: u64,
}

struct ServiceHandle {
    status: Arc<Mutex<BackupServiceStatus>>,
    cancel: CancellationToken,
}

static HANDLE: OnceLock<ServiceHandle> = OnceLock::new();
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Pauses or resumes automatic scheduled and watcher-triggered backups live.
pub(crate) fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
    if let Some(h) = HANDLE.get()
        && let Ok(mut guard) = h.status.lock()
    {
        guard.last_event = Some(if paused {
            "Automatic protection paused by user.".to_owned()
        } else {
            "Automatic protection resumed.".to_owned()
        });
        guard.change_seq = guard.change_seq.saturating_add(1);
    }
}

/// Returns `true` when automatic background backups are currently paused by the user.
#[must_use]
pub(crate) fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

/// Ensures the background persistent `BackupScheduler` + watcher service is started once.
pub(crate) fn ensure_started() {
    HANDLE.get_or_init(|| {
        let status = Arc::new(Mutex::new(BackupServiceStatus::default()));
        let cancel = CancellationToken::new();
        let st = Arc::clone(&status);
        let tok = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("dq-backup-service".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(run_backup_service(st, tok));
            });
        ServiceHandle { status, cancel }
    });
}

/// Requests graceful shutdown of the in-process backup service.
pub(crate) fn shutdown() {
    if let Some(h) = HANDLE.get() {
        h.cancel.cancel();
    }
}

/// Returns the latest backup supervisor telemetry snapshot.
#[must_use]
pub(crate) fn status_snapshot() -> BackupServiceStatus {
    HANDLE
        .get()
        .and_then(|h| h.status.lock().ok().map(|g| g.clone()))
        .unwrap_or_default()
}

struct DesktopBackupResolver {
    rclone_daemon: tokio::sync::OnceCell<Option<drivequilt_storage::RcloneDaemon>>,
}

#[async_trait::async_trait]
impl BackupRuntimeResolver for DesktopBackupResolver {
    async fn resolve(&self, pair_id: &str) -> Result<BackupPairRuntime, SyncError> {
        let (cfg, registry, _) = load_runtime().map_err(SyncError::NotFound)?;
        let toml_pair = cfg
            .sync_pairs
            .iter()
            .find(|p| p.id.as_str() == pair_id)
            .ok_or_else(|| SyncError::NotFound(format!("sync pair '{pair_id}'")))?;
        let db = open_metadata_db(true).map_err(SyncError::Database)?;
        let pair = SyncStore::from_metadata_db(&db)
            .get_pair(pair_id)
            .await?
            .ok_or_else(|| SyncError::NotFound(format!("sync pair '{pair_id}' in DB")))?;
        let _ = db.close().await;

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
                let combined = format!(
                    "{}/{}",
                    rc.root.trim().trim_matches('/'),
                    toml_pair.remote_root.trim().trim_matches('/')
                );
                let trimmed = combined.trim_matches('/');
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

        Ok(BackupPairRuntime {
            pair,
            local,
            local_fs_path: Some(toml_pair.local_root.display().to_string()),
            remote,
            remote_rclone_spec,
        })
    }

    async fn rclone_daemon(&self) -> Option<drivequilt_storage::RcloneDaemon> {
        self.rclone_daemon
            .get_or_init(|| async { drivequilt_storage::RcloneDaemon::start(None).await.ok() })
            .await
            .clone()
    }
}

async fn run_backup_service(status: Arc<Mutex<BackupServiceStatus>>, cancel: CancellationToken) {
    let Ok(db) = open_metadata_db(true) else {
        return;
    };
    let sync_store = SyncStore::from_metadata_db(&db);
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let _ = db.close().await;

    let st_cb = Arc::clone(&status);
    let on_event = Arc::new(move |ev: BackupSchedulerEvent| {
        if let Ok(mut guard) = st_cb.lock() {
            match ev {
                BackupSchedulerEvent::Started { pair_id, backend } => {
                    guard.last_event = Some(format!("Backing up '{pair_id}' ({backend})…"));
                }
                BackupSchedulerEvent::Completed {
                    pair_id,
                    snapshot,
                    verified,
                    pruned_count,
                } => {
                    guard.last_event = Some(format!(
                        "Backed up '{pair_id}': {} file(s), verified={verified:?}, pruned={pruned_count} (snap {})",
                        snapshot.file_count,
                        &snapshot.id[..snapshot.id.len().min(8)]
                    ));
                    guard.change_seq = guard.change_seq.saturating_add(1);
                }
                BackupSchedulerEvent::PausedGuard { pair_id, reason } => {
                    guard.last_event = Some(format!("Paused guard on '{pair_id}': {reason}"));
                    guard.change_seq = guard.change_seq.saturating_add(1);
                }
                BackupSchedulerEvent::Failed {
                    pair_id,
                    error,
                    retry_at,
                } => {
                    guard.last_event = Some(format!(
                        "Backup failed on '{pair_id}': {error} (retry scheduled: {})",
                        retry_at.is_some()
                    ));
                    guard.change_seq = guard.change_seq.saturating_add(1);
                }
            }
        }
    });

    let scheduler = Arc::new(BackupScheduler::new(
        sync_store,
        rec_store.clone(),
        Arc::new(DesktopBackupResolver {
            rclone_daemon: tokio::sync::OnceCell::new(),
        }),
        Some(on_event),
    ));

    let fs_watcher = FsWatcher::new(WatcherConfig::default());
    let watcher_ok = fs_watcher.start().await.is_ok();
    let mut rx = fs_watcher.subscribe();
    let mut active_watches: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let mut last_online: BTreeMap<String, bool> = BTreeMap::new();

    if let Ok(mut guard) = status.lock() {
        guard.running = true;
    }

    // Check missed/overdue schedules immediately on startup.
    let now_ms = crate::format::now_epoch_ms();
    if let Ok(overdue) = rec_store.list_overdue_schedules(now_ms).await
        && let Ok(mut guard) = status.lock()
    {
        guard.overdue_count = overdue.len();
        if !overdue.is_empty() {
            guard.last_event = Some(format!(
                "Detected {} overdue backup schedule(s) on startup — resuming safely.",
                overdue.len()
            ));
        }
    }

    let mut tick = tokio::time::interval(Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            _ = tick.tick() => {
                // Reconcile watched directories + destination reachability (external drive reconnect).
                sync_watches_and_health(&rec_store, &fs_watcher, watcher_ok, &mut active_watches, &mut last_online, &scheduler, &status).await;
                if !is_paused() {
                    let _ = scheduler.run_due_once(&cancel).await;
                }
            }
            ev_res = rx.recv(), if watcher_ok => {
                if let Ok(ev) = ev_res {
                    let mut matched_pairs = BTreeSet::new();
                    for (root, pair_ids) in &active_watches {
                        if ev.path.starts_with(root) {
                            for pid in pair_ids {
                                matched_pairs.insert(pid.clone());
                            }
                        }
                    }
                    for pid in &matched_pairs {
                        scheduler.notify_change(pid).await;
                    }
                    if !matched_pairs.is_empty()
                        && let Ok(mut guard) = status.lock()
                    {
                        guard.forwarded_events = guard
                            .forwarded_events
                            .saturating_add(matched_pairs.len() as u64);
                    }
                }
            }
        }
    }

    if watcher_ok {
        for root in active_watches.keys() {
            let _ = fs_watcher.unwatch(root).await;
        }
        let _ = fs_watcher.stop().await;
    }
    if let Ok(mut guard) = status.lock() {
        guard.running = false;
        guard.watched_roots = 0;
    }
}

async fn sync_watches_and_health(
    rec_store: &BackupRecoveryStore,
    fs_watcher: &FsWatcher,
    watcher_active: bool,
    active_watches: &mut BTreeMap<PathBuf, Vec<String>>,
    last_online: &mut BTreeMap<String, bool>,
    scheduler: &BackupScheduler,
    status: &Arc<Mutex<BackupServiceStatus>>,
) {
    let Ok(cfg_path) = default_config_path() else {
        return;
    };
    let Ok(cfg) = DriveQuiltConfig::load_from(&cfg_path) else {
        return;
    };
    let saved_schedules = rec_store.list_schedules().await.unwrap_or_default();
    let enabled_watch_pairs: BTreeSet<String> = saved_schedules
        .iter()
        .filter(|s| s.watch_enabled)
        .map(|s| s.pair_id.clone())
        .collect();

    let mut desired: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for pair in &cfg.sync_pairs {
        if pair.enabled
            && enabled_watch_pairs.contains(pair.id.as_str())
            && pair.local_root.is_dir()
        {
            desired
                .entry(pair.local_root.clone())
                .or_default()
                .push(pair.id.to_string());
        }
    }

    if watcher_active {
        let to_remove: Vec<PathBuf> = active_watches
            .keys()
            .filter(|k| !desired.contains_key(*k))
            .cloned()
            .collect();
        for old_root in to_remove {
            let _ = fs_watcher.unwatch(&old_root).await;
            active_watches.remove(&old_root);
        }
        for (root, pair_ids) in desired {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                active_watches.entry(root.clone())
            {
                if fs_watcher
                    .watch(&root, WatchConfig::recursive())
                    .await
                    .is_ok()
                {
                    slot.insert(pair_ids);
                }
            } else {
                active_watches.insert(root, pair_ids);
            }
        }
    }

    // Check destination reachability and detect external drive reconnections!
    let mut dest_items = Vec::new();
    if let Ok((_, registry, _)) = load_runtime() {
        for pair in &cfg.sync_pairs {
            let pid_str = pair.id.to_string();
            let (online, detail) = match registry.get(&pair.remote_account) {
                Ok(provider) => match provider.health().await {
                    drivequilt_core::ProviderHealth::Online => (true, "Online".to_owned()),
                    other => (false, format!("{other:?}")),
                },
                Err(err) => (false, err.to_string()),
            };
            let was_online = last_online.insert(pid_str.clone(), online);
            if online && was_online == Some(false) {
                // Destination just reconnected (e.g., external HDD plugged in)!
                scheduler.notify_change(&pid_str).await;
                if let Ok(mut guard) = status.lock() {
                    guard.last_event = Some(format!(
                        "Destination '{}' reconnected for '{pid_str}' — queued backup check.",
                        pair.remote_account
                    ));
                    guard.change_seq = guard.change_seq.saturating_add(1);
                }
            }
            dest_items.push(DestinationHealthItem {
                pair_id: pid_str,
                remote_account: pair.remote_account.to_string(),
                online,
                detail,
            });
        }
    }

    let now_ms = crate::format::now_epoch_ms();
    let overdue_count = rec_store
        .list_overdue_schedules(now_ms)
        .await
        .map_or(0, |v| v.len());

    if let Ok(mut guard) = status.lock() {
        guard.watched_roots = active_watches.len();
        guard.destinations = dest_items;
        guard.overdue_count = overdue_count;
    }
}
