//! Non-blocking async backend bridge for `DriveQuilt` Desktop.
//!
//! All filesystem, network, keyring, and `SQLite` operations run on Tokio tasks
//! invoked via `iced::Task::perform` — zero blocking calls ever touch the UI thread.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use drivequilt_auth::{
    CredentialId, CredentialStore, GoogleDriveScope, OsKeyringStore, TokenManager,
};
use drivequilt_core::{
    AccountId, EntryKind, OverwritePolicy, ProviderHealth, ProviderId, ProviderPath, QuotaStatus,
    VirtualPath,
};
use drivequilt_metadata::{
    DbStats, IndexMode, IndexOptions, MetadataDb, TransferJobRecord, TransferJobState,
    TransferOpKind, default_db_path, index_provider,
};
use drivequilt_search::{DEFAULT_PAGE_SIZE, SearchEngine, SearchHit};
use drivequilt_storage::{
    DriveQuiltConfig, GdriveAccountConfig, GoogleDriveConfig, GoogleDriveProvider, LocalFsProvider,
    LocalProviderConfig, NetworkPolicy, StorageRegistry, WebDavConfig, WebDavProvider,
    default_config_path,
};
use drivequilt_transfer::{TransferEngine, TransferEngineConfig};
use tokio_util::sync::CancellationToken;

/// Snapshot of a single configured provider displayed in Dashboard & Accounts.
#[derive(Debug, Clone)]
pub(crate) struct ProviderSummary {
    /// Stable provider slug.
    pub(crate) id: String,
    /// Human-readable display label.
    pub(crate) name: String,
    /// Backend category (`local_fs`, `google_drive`, `webdav`, `alpha_cloud`).
    pub(crate) kind: String,
    /// Non-secret location description.
    pub(crate) location: String,
    /// Live health badge string.
    pub(crate) health: String,
    /// Whether the provider is online.
    pub(crate) is_online: bool,
    /// Total quota bytes when known.
    pub(crate) total_bytes: Option<u64>,
    /// Used quota bytes when known.
    pub(crate) used_bytes: Option<u64>,
    /// Whether quota is shared (e.g., Google Drive + Gmail + Photos).
    pub(crate) is_shared: bool,
}

/// Complete dashboard snapshot loaded asynchronously.
#[derive(Debug, Clone)]
pub(crate) struct DashboardSnapshot {
    /// OS credential vault availability.
    pub(crate) vault_available: bool,
    /// All configured providers with live health and quota.
    pub(crate) providers: Vec<ProviderSummary>,
    /// Combined estimated available capacity.
    pub(crate) estimated_available_bytes: u64,
    /// True when any provider lacks fixed quota or is offline/unauthenticated.
    pub(crate) is_incomplete_estimate: bool,
    /// Aggregate metadata database statistics.
    pub(crate) db_stats: Option<DbStats>,
}

/// Row displayed inside the Unified File Explorer.
#[derive(Debug, Clone)]
pub(crate) struct ExplorerEntry {
    /// Display name.
    pub(crate) name: String,
    /// Full unified virtual path (e.g., `/docs/reports/q4.pdf`).
    pub(crate) virtual_path: String,
    /// Whether this entry is a directory (navigable).
    pub(crate) is_dir: bool,
    /// Kind label (`dir`, `file`, `vdoc`, `link`, `provider`).
    pub(crate) kind_label: String,
    /// File size when known.
    pub(crate) size_bytes: Option<u64>,
    /// Optional modified epoch ms.
    pub(crate) modified_at: Option<i64>,
}

/// Listing payload returned for a virtual directory.
#[derive(Debug, Clone)]
pub(crate) struct ExplorerListing {
    /// Normalized virtual path listed.
    pub(crate) path: String,
    /// True when served from offline `SQLite` metadata cache.
    pub(crate) is_offline_cache: bool,
    /// Direct child entries.
    pub(crate) entries: Vec<ExplorerEntry>,
}

/// Search response payload for the Global Search screen.
#[derive(Debug, Clone)]
pub(crate) struct SearchOutcome {
    /// Matching rows (bounded page `<= 50`).
    pub(crate) hits: Vec<SearchHit>,
    /// Whether additional rows exist beyond this page.
    pub(crate) has_more: bool,
    /// `SQLite` query execution time in microseconds.
    pub(crate) elapsed_us: u64,
}

fn load_runtime() -> Result<(DriveQuiltConfig, StorageRegistry, Vec<ProviderSummary>), String> {
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default()
        .build_http_client()
        .map_err(|e| e.to_string())?;
    let tokens = TokenManager::new(Arc::clone(&store), http.clone());
    let registry = StorageRegistry::new();
    let mut offline = Vec::new();

    for local in &cfg.local_providers {
        match LocalFsProvider::new(local.id.clone(), local.name.clone(), &local.root_path) {
            Ok(p) => {
                if let Err(err) = registry.register(Arc::new(p)) {
                    offline.push(unavail_summary(
                        local.id.as_str(),
                        &local.name,
                        "local_fs",
                        &local.root_path.display().to_string(),
                        &err.to_string(),
                    ));
                }
            }
            Err(err) => offline.push(unavail_summary(
                local.id.as_str(),
                &local.name,
                "local_fs",
                &local.root_path.display().to_string(),
                &err.to_string(),
            )),
        }
    }

    for gd in &cfg.gdrive_providers {
        let loc = format!(
            "gdrive://{} ({})",
            gd.drive_id.as_deref().unwrap_or("My Drive"),
            gd.scope.as_uri()
        );
        match tokens.load_client_config(&gd.oauth_client_ref) {
            Ok(oauth_client) => {
                let mut gcfg = GoogleDriveConfig::production(
                    gd.id.clone(),
                    gd.name.clone(),
                    gd.credential_ref.clone(),
                    oauth_client,
                    gd.scope,
                );
                gcfg.drive_id.clone_from(&gd.drive_id);
                let provider = GoogleDriveProvider::new(gcfg, http.clone(), tokens.clone());
                if let Err(err) = registry.register(Arc::new(provider)) {
                    offline.push(unavail_summary(
                        gd.id.as_str(),
                        &gd.name,
                        "google_drive",
                        &loc,
                        &err.to_string(),
                    ));
                }
            }
            Err(_) => offline.push(ProviderSummary {
                id: gd.id.to_string(),
                name: gd.name.clone(),
                kind: "google_drive".to_owned(),
                location: loc,
                health: "needs_reauth".to_owned(),
                is_online: false,
                total_bytes: None,
                used_bytes: None,
                is_shared: true,
            }),
        }
    }

    for wd in &cfg.webdav_providers {
        register_webdav_provider(wd, &store, &registry, &mut offline);
    }

    Ok((cfg, registry, offline))
}

fn register_webdav_provider(
    wd: &drivequilt_storage::WebdavAccountConfig,
    store: &Arc<dyn CredentialStore>,
    registry: &StorageRegistry,
    offline: &mut Vec<ProviderSummary>,
) {
    let kind = if wd.is_alpha_cloud {
        "alpha_cloud"
    } else {
        "webdav"
    };
    let Ok(password) = store.load(&wd.credential_ref) else {
        offline.push(ProviderSummary {
            id: wd.id.to_string(),
            name: wd.name.clone(),
            kind: kind.to_owned(),
            location: wd.endpoint.clone(),
            health: "needs_reauth".to_owned(),
            is_online: false,
            total_bytes: None,
            used_bytes: None,
            is_shared: false,
        });
        return;
    };
    let wcfg = WebDavConfig {
        id: wd.id.clone(),
        display_name: wd.name.clone(),
        endpoint: wd.endpoint.clone(),
        root: wd.root.clone(),
        username: wd.username.clone(),
        password,
        allow_insecure_http: wd.allow_insecure_http,
        disable_depth_infinity: wd.disable_depth_infinity,
        is_alpha_cloud: wd.is_alpha_cloud,
        network: NetworkPolicy::default(),
    };
    match WebDavProvider::new(wcfg) {
        Ok(p) => {
            if let Err(err) = registry.register(Arc::new(p)) {
                offline.push(unavail_summary(
                    wd.id.as_str(),
                    &wd.name,
                    kind,
                    &wd.endpoint,
                    &err.to_string(),
                ));
            }
        }
        Err(err) => offline.push(unavail_summary(
            wd.id.as_str(),
            &wd.name,
            kind,
            &wd.endpoint,
            &err.to_string(),
        )),
    }
}

fn unavail_summary(id: &str, name: &str, kind: &str, loc: &str, reason: &str) -> ProviderSummary {
    ProviderSummary {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
        location: loc.to_owned(),
        health: format!("unavailable: {reason}"),
        is_online: false,
        total_bytes: None,
        used_bytes: None,
        is_shared: false,
    }
}

fn open_metadata_db(verify: bool) -> Result<MetadataDb, String> {
    let db_path = default_db_path().map_err(|e| e.to_string())?;
    if verify {
        let report = MetadataDb::open_with_recovery(&db_path).map_err(|e| e.to_string())?;
        Ok(report.db)
    } else {
        MetadataDb::open(&db_path, false).map_err(|e| e.to_string())
    }
}

/// Loads providers, quotas, vault status, and metadata DB stats asynchronously.
pub(crate) async fn load_dashboard() -> Result<DashboardSnapshot, String> {
    let vault_available = OsKeyringStore::default().is_available().is_ok();
    let (cfg, registry, mut providers) = load_runtime()?;

    let mut seen_drive_perms = BTreeSet::new();
    let mut est_avail: u64 = 0;
    let mut incomplete = !providers.is_empty();

    if let Ok(descriptors) = registry.descriptors() {
        for desc in descriptors {
            let Ok(provider) = registry.get(&desc.id) else {
                continue;
            };
            let health = provider.health().await;
            let is_online = health == ProviderHealth::Online;
            let quota = provider.quota().await.ok().unwrap_or_default();
            let mut dedup = false;
            if let Some(gd) = cfg.find_gdrive(&desc.id)
                && let Some(perm) = &gd.remote_permission_id
                && !seen_drive_perms.insert(perm.clone())
            {
                dedup = true;
            }
            if quota.status != QuotaStatus::Available {
                incomplete = true;
            } else if !dedup {
                est_avail = est_avail.saturating_add(quota.available_bytes.unwrap_or(0));
            }
            let health_label = match health {
                ProviderHealth::Online => "online".to_owned(),
                ProviderHealth::NeedsReauth => "needs_reauth".to_owned(),
                ProviderHealth::Offline { reason } => format!("offline ({reason})"),
                ProviderHealth::Degraded { reason } => format!("degraded ({reason})"),
                ProviderHealth::Unavailable { reason } => format!("unavailable ({reason})"),
            };
            providers.push(ProviderSummary {
                id: desc.id.to_string(),
                name: desc.display_name,
                kind: desc.kind.to_string(),
                location: desc.location,
                health: health_label,
                is_online,
                total_bytes: quota.total_bytes,
                used_bytes: quota.used_bytes,
                is_shared: quota.is_shared,
            });
        }
    }
    providers.sort_by(|a, b| a.id.cmp(&b.id));

    let db_stats = match open_metadata_db(false) {
        Ok(db) => {
            let s = db.stats().await.ok();
            let _ = db.close().await;
            s
        }
        Err(_) => None,
    };

    Ok(DashboardSnapshot {
        vault_available,
        providers,
        estimated_available_bytes: est_avail,
        is_incomplete_estimate: incomplete,
        db_stats,
    })
}

/// Lists `/` or a virtual directory, transparently falling back to offline `SQLite` metadata.
pub(crate) async fn list_virtual_dir(path: String) -> Result<ExplorerListing, String> {
    let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
    let (cfg, registry, _) = load_runtime()?;

    if vp.is_root() {
        return Ok(build_root_listing(&cfg));
    }

    if let Ok((provider, rel_path)) = registry.resolve(&vp)
        && let Ok(listed) = provider.list(&rel_path).await
    {
        let entries = listed
            .into_iter()
            .map(|m| {
                let rel = m.path.as_str().trim_matches('/');
                let full_vp = format!("/{}/{}", provider.descriptor().id, rel);
                let is_dir = m.kind == EntryKind::Directory;
                let kind_label = match m.kind {
                    EntryKind::Directory => "dir",
                    EntryKind::File => "file",
                    EntryKind::VirtualDocument => "vdoc",
                    EntryKind::Symlink => "link",
                }
                .to_owned();
                ExplorerEntry {
                    name: m.name,
                    virtual_path: full_vp,
                    is_dir,
                    kind_label,
                    size_bytes: m.size_bytes,
                    modified_at: m
                        .modified_at
                        .and_then(|t| i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()),
                }
            })
            .collect();
        return Ok(ExplorerListing {
            path: vp.to_string(),
            is_offline_cache: false,
            entries,
        });
    }

    list_offline_fallback(&vp).await
}

fn build_root_listing(cfg: &DriveQuiltConfig) -> ExplorerListing {
    let mut entries: Vec<ExplorerEntry> = Vec::new();
    for l in &cfg.local_providers {
        entries.push(ExplorerEntry {
            name: format!("{} ({})", l.id, l.name),
            virtual_path: format!("/{}", l.id),
            is_dir: true,
            kind_label: "local".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for g in &cfg.gdrive_providers {
        entries.push(ExplorerEntry {
            name: format!("{} ({})", g.id, g.name),
            virtual_path: format!("/{}", g.id),
            is_dir: true,
            kind_label: "gdrive".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for w in &cfg.webdav_providers {
        entries.push(ExplorerEntry {
            name: format!("{} ({})", w.id, w.name),
            virtual_path: format!("/{}", w.id),
            is_dir: true,
            kind_label: if w.is_alpha_cloud {
                "alpha_cloud".to_owned()
            } else {
                "webdav".to_owned()
            },
            size_bytes: None,
            modified_at: None,
        });
    }
    entries.sort_by(|a, b| a.virtual_path.cmp(&b.virtual_path));
    ExplorerListing {
        path: "/".to_owned(),
        is_offline_cache: false,
        entries,
    }
}

async fn list_offline_fallback(vp: &VirtualPath) -> Result<ExplorerListing, String> {
    let (pid, rel_path) = vp
        .resolve()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "cannot resolve namespace root".to_owned())?;
    let parent_key = if rel_path.as_str().is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", rel_path.as_str().trim_matches('/'))
    };
    let db = open_metadata_db(false)?;
    let cached = db
        .list_children_offline(pid.to_string(), parent_key, false, 500, 0)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    let entries = cached
        .into_iter()
        .map(|e| ExplorerEntry {
            name: e.name,
            virtual_path: format!("/{pid}{}", e.logical_path),
            is_dir: e.entry_kind == "dir",
            kind_label: e.entry_kind,
            size_bytes: e.size_bytes,
            modified_at: e.modified_at,
        })
        .collect();
    Ok(ExplorerListing {
        path: vp.to_string(),
        is_offline_cache: true,
        entries,
    })
}

/// Runs a global `SQLite` FTS5 search query off the UI thread.
pub(crate) async fn run_search(query: String, offset: usize) -> Result<SearchOutcome, String> {
    let db = open_metadata_db(false)?;
    let engine = SearchEngine::new(db.clone());
    let page = engine
        .search(&query, DEFAULT_PAGE_SIZE, offset)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(SearchOutcome {
        hits: page.hits,
        has_more: page.has_more,
        elapsed_us: page.elapsed_us,
    })
}

/// Indexes all online providers into `SQLite` + FTS5.
pub(crate) async fn index_all_providers() -> Result<String, String> {
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let cancel = CancellationToken::new();
    let opts = IndexOptions {
        mode: IndexMode::Shallow,
        ..IndexOptions::default()
    };
    let mut total_written: u64 = 0;
    let mut count = 0usize;
    for desc in registry.descriptors().map_err(|e| e.to_string())? {
        let provider = registry.get(&desc.id).map_err(|e| e.to_string())?;
        let summary = index_provider(
            &db,
            provider.as_ref(),
            &ProviderPath::root(),
            &opts,
            &cancel,
        )
        .await
        .map_err(|e| e.to_string())?;
        total_written = total_written.saturating_add(summary.entries_written);
        count += 1;
    }
    let _ = db.checkpoint_truncate().await;
    let _ = db.close().await;
    Ok(format!(
        "Indexed {count} provider(s): {total_written} entries updated."
    ))
}

/// Lists durable transfer jobs from `SQLite`.
pub(crate) async fn list_transfers() -> Result<Vec<TransferJobRecord>, String> {
    let db = open_metadata_db(false)?;
    let jobs = db
        .list_transfer_jobs(None, 100)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(jobs)
}

/// Enqueues a durable `copy` or `move` transfer job.
pub(crate) async fn enqueue_transfer(
    op_kind: TransferOpKind,
    src: String,
    dst: String,
) -> Result<String, String> {
    let src_vp = VirtualPath::parse(&src).map_err(|e| e.to_string())?;
    let dst_vp = VirtualPath::parse(&dst).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let engine = TransferEngine::new(
        db.clone(),
        Arc::new(registry),
        TransferEngineConfig::default(),
    );
    let job = engine
        .enqueue_virtual(op_kind, &src_vp, &dst_vp, OverwritePolicy::Fail)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!("Queued {} job {}", op_kind.as_str(), job.id))
}

/// Executes all ready queued transfer jobs until idle.
pub(crate) async fn run_transfer_queue() -> Result<String, String> {
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let engine = TransferEngine::new(
        db.clone(),
        Arc::new(registry),
        TransferEngineConfig::default(),
    );
    let summary = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!(
        "Queue finished: {} completed, {} retried, {} failed, {} recovered.",
        summary.completed, summary.retried, summary.failed, summary.recovered_on_startup
    ))
}

/// Updates a job's lifecycle state (`pause`, `resume`, `cancel`, `retry`).
pub(crate) async fn control_transfer(
    job_id: String,
    target: TransferJobState,
) -> Result<String, String> {
    let db = open_metadata_db(false)?;
    let ok = db
        .control_transfer_job(job_id.clone(), target)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    if ok {
        Ok(format!("Job updated to {}.", target.as_str()))
    } else {
        Err("Job cannot transition to that state.".to_owned())
    }
}

/// Deletes finished (`completed`, `failed`, `cancelled`) jobs from the journal.
pub(crate) async fn clear_finished_transfers() -> Result<String, String> {
    let db = open_metadata_db(false)?;
    let n = db
        .clear_finished_transfer_jobs()
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!("Cleared {n} finished job(s)."))
}

/// Creates a directory inside a provider.
pub(crate) async fn create_virtual_dir(path: String) -> Result<String, String> {
    let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = load_runtime()?;
    let (provider, rel) = registry.resolve(&vp).map_err(|e| e.to_string())?;
    provider.create_dir(&rel).await.map_err(|e| e.to_string())?;
    Ok(format!("Created directory {vp}"))
}

/// Safely deletes a single confirmed file or empty directory.
pub(crate) async fn delete_virtual_entry(path: String, is_dir: bool) -> Result<String, String> {
    let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = load_runtime()?;
    let (provider, rel) = registry.resolve(&vp).map_err(|e| e.to_string())?;
    if is_dir {
        provider
            .delete_empty_dir(&rel)
            .await
            .map_err(|e| e.to_string())?;
    } else {
        provider
            .delete_file(&rel)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(format!("Deleted {vp}"))
}

/// Opens a native OS folder picker dialog via `rfd`.
pub(crate) async fn pick_local_folder() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Select Local Storage Folder for DriveQuilt")
        .pick_folder()
        .await
        .map(|h| h.path().to_path_buf())
}

/// Registers a new local filesystem provider in `config.toml`.
pub(crate) async fn add_local_provider(
    id: String,
    name: String,
    path: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
        let label = if name.trim().is_empty() {
            pid.to_string()
        } else {
            name.trim().to_owned()
        };
        let root_path = PathBuf::from(path.trim());
        let validated =
            LocalFsProvider::new(pid.clone(), &label, &root_path).map_err(|e| e.to_string())?;
        let canonical = validated.canonical_root().to_path_buf();
        let cfg_path = default_config_path().map_err(|e| e.to_string())?;
        let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
        cfg.add_local(LocalProviderConfig {
            id: pid.clone(),
            name: label,
            root_path: canonical,
        })
        .map_err(|e| e.to_string())?;
        cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
        Ok(format!("Added local provider '{pid}'."))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Registers a new Google Drive account entry (defaulting to restricted `drive.file` scope).
pub(crate) async fn add_gdrive_account(
    id: String,
    name: String,
    full_access: bool,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
        let label = if name.trim().is_empty() {
            pid.to_string()
        } else {
            name.trim().to_owned()
        };
        let scope = if full_access {
            GoogleDriveScope::DriveFull
        } else {
            GoogleDriveScope::DriveFile
        };
        let account_id = AccountId::new();
        let credential_ref =
            CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let oauth_client_ref = CredentialId::for_oauth_client("google-desktop-default");
        let cfg_path = default_config_path().map_err(|e| e.to_string())?;
        let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
        cfg.add_gdrive(GdriveAccountConfig {
            id: pid.clone(),
            name: label,
            account_id,
            credential_ref,
            oauth_client_ref,
            scope,
            drive_id: None,
            remote_email: None,
            remote_permission_id: None,
        })
        .map_err(|e| e.to_string())?;
        cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
        Ok(format!(
            "Added Google Drive '{pid}' ({}). Run `drivequilt provider login {pid}` to sign in via browser.",
            scope.summary()
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Removes a provider from `config.toml` and deletes local vault credentials (never deletes files).
pub(crate) async fn remove_provider(id: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
        let cfg_path = default_config_path().map_err(|e| e.to_string())?;
        let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
        let removed_cred = cfg.remove_any(&pid).map_err(|e| e.to_string())?;
        cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
        if let Some(cred_id) = removed_cred {
            let store = OsKeyringStore::default();
            let _ = store.delete(&cred_id);
        }
        Ok(format!(
            "Removed provider '{pid}' (files on disk/cloud untouched)."
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}
