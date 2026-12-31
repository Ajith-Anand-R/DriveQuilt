//! Non-blocking async backend bridge for `DriveQuilt` Desktop.
//!
//! All filesystem, network, keyring, OAuth, and `SQLite` operations run on Tokio tasks
//! invoked via `iced::Task` — zero blocking calls ever touch the UI thread.
//! Credentials are strictly stored in the OS keyring and never logged or displayed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use drivequilt_auth::{
    CredentialId, CredentialStore, DEFAULT_CALLBACK_TIMEOUT, GoogleDriveScope, LoopbackListener,
    OAuthClientConfig, OsKeyringStore, PkceSession, TokenManager, build_authorization_url,
    exchange_authorization_code, open_system_browser,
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
    LocalProviderConfig, NetworkPolicy, StorageProvider, StorageRegistry, WebDavConfig,
    WebDavProvider, WebdavAccountConfig, default_config_path,
};
use drivequilt_transfer::{JobEventCallback, TransferEngine, TransferEngineConfig};
use iced::futures::{SinkExt, StreamExt};
use tokio_util::sync::CancellationToken;

use crate::format::file_category;

/// Default vault key name for the BYO Google Desktop OAuth client configuration.
const DEFAULT_GOOGLE_CLIENT_NAME: &str = "google-desktop-default";

/// Maximum byte length loaded for inline text preview in the Explorer details panel.
const MAX_PREVIEW_BYTES: usize = 16 * 1024;

/// Snapshot of a single configured provider displayed across the app.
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
    /// Whether the provider requires authentication / reauthentication.
    pub(crate) needs_reauth: bool,
    /// Total quota bytes when known.
    pub(crate) total_bytes: Option<u64>,
    /// Used quota bytes when known.
    pub(crate) used_bytes: Option<u64>,
    /// Available quota bytes when known.
    pub(crate) available_bytes: Option<u64>,
    /// Whether quota is shared (e.g., Google Drive + Gmail + Photos).
    pub(crate) is_shared: bool,
    /// Non-secret quota status label.
    pub(crate) quota_status: String,
    /// Optional cached remote account email (Google Drive).
    pub(crate) remote_email: Option<String>,
    /// Optional scope summary (Google Drive).
    pub(crate) scope_label: Option<String>,
}

/// Recent indexed file row displayed on Dashboard and Recent Files screens.
#[derive(Debug, Clone)]
pub(crate) struct RecentFileEntry {
    /// Provider slug.
    pub(crate) account_label: String,
    /// Provider display name.
    pub(crate) provider_name: String,
    /// File display name.
    pub(crate) name: String,
    /// Full unified virtual path.
    pub(crate) virtual_path: String,
    /// Size in bytes when known.
    pub(crate) size_bytes: Option<u64>,
    /// Modified timestamp (epoch ms).
    pub(crate) modified_at: Option<i64>,
    /// Indexed timestamp (epoch ms).
    pub(crate) indexed_at: i64,
    /// Whether owning account was offline at last check.
    pub(crate) is_offline: bool,
}

/// Summary of one historical indexing run from `index_runs`.
#[derive(Debug, Clone)]
pub(crate) struct IndexRunItem {
    /// Account label.
    pub(crate) account_label: String,
    /// Scan mode (`shallow`, `content`).
    pub(crate) mode: String,
    /// State (`running`, `completed`, `cancelled`, `failed`).
    pub(crate) state: String,
    /// Entries written.
    pub(crate) entries_written: u64,
    /// Bytes scanned.
    pub(crate) bytes_scanned: u64,
    /// Start epoch ms.
    pub(crate) started_at: i64,
    /// Finish epoch ms if finished.
    pub(crate) finished_at: Option<i64>,
}

/// Storage breakdown row for charts and tables.
#[derive(Debug, Clone)]
pub(crate) struct DistributionRow {
    /// Label (provider name, category, or extension).
    pub(crate) label: String,
    /// Number of indexed files in this bucket.
    pub(crate) file_count: u64,
    /// Sum of indexed bytes in this bucket.
    pub(crate) bytes: u64,
}

/// Duplicate-size candidate group (size match only; not content-verified).
#[derive(Debug, Clone)]
pub(crate) struct DuplicateGroup {
    /// File size in bytes.
    pub(crate) size_bytes: u64,
    /// Number of indexed files sharing this exact size.
    pub(crate) count: u64,
    /// Upper-bound potential reclaimable bytes (`size * (count - 1)`).
    pub(crate) potential_reclaim_bytes: u64,
    /// Representative filename.
    pub(crate) sample_name: String,
}

/// Complete analytics snapshot loaded from `SQLite`.
#[derive(Debug, Clone, Default)]
pub(crate) struct AnalyticsSnapshot {
    /// Aggregate database stats.
    pub(crate) db_stats: Option<DbStats>,
    /// Bytes & file counts per provider account.
    pub(crate) by_provider: Vec<DistributionRow>,
    /// Bytes & file counts per consumer file category.
    pub(crate) by_category: Vec<DistributionRow>,
    /// Top extensions by byte footprint.
    pub(crate) top_extensions: Vec<DistributionRow>,
    /// Top duplicate-size candidate groups.
    pub(crate) duplicate_groups: Vec<DuplicateGroup>,
    /// Recent indexing runs.
    pub(crate) recent_runs: Vec<IndexRunItem>,
}

/// Complete dashboard snapshot loaded asynchronously.
#[derive(Debug, Clone)]
pub(crate) struct DashboardSnapshot {
    /// OS credential vault availability.
    pub(crate) vault_available: bool,
    /// Whether BYO Google Desktop OAuth client credentials exist in the vault.
    pub(crate) oauth_client_configured: bool,
    /// All configured providers with live health and quota.
    pub(crate) providers: Vec<ProviderSummary>,
    /// Sum of known total capacity across deduplicated providers.
    pub(crate) known_total_bytes: u64,
    /// Sum of known used capacity across deduplicated providers.
    pub(crate) known_used_bytes: u64,
    /// Sum of known available capacity across deduplicated providers.
    pub(crate) known_available_bytes: u64,
    /// Number of providers with unknown/unavailable/offline quota.
    pub(crate) unknown_quota_count: usize,
    /// Number of providers reporting shared quota (e.g. Google Workspace/One).
    pub(crate) shared_quota_count: usize,
    /// True when any provider lacks fixed quota or is offline/unauthenticated.
    pub(crate) is_incomplete_estimate: bool,
    /// Aggregate metadata database statistics.
    pub(crate) db_stats: Option<DbStats>,
    /// Recent indexed files.
    pub(crate) recent_files: Vec<RecentFileEntry>,
    /// Recent indexing runs.
    pub(crate) recent_runs: Vec<IndexRunItem>,
    /// Storage distribution by provider (from indexed entries).
    pub(crate) indexed_by_provider: Vec<DistributionRow>,
    /// On-disk metadata DB path.
    pub(crate) db_path: String,
    /// On-disk config path.
    pub(crate) config_path: String,
}

/// Row displayed inside the Unified File Explorer.
#[derive(Debug, Clone)]
pub(crate) struct ExplorerEntry {
    /// Display name.
    pub(crate) name: String,
    /// Full unified virtual path (e.g., `/docs/reports/q4.pdf`).
    pub(crate) virtual_path: String,
    /// Owning provider slug (or `None` only for unexpected root rows).
    pub(crate) provider_id: String,
    /// Whether this entry is a directory (navigable).
    pub(crate) is_dir: bool,
    /// Kind label (`dir`, `file`, `vdoc`, `link`, `local_fs`, `google_drive`, `webdav`, `alpha_cloud`).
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

/// Bounded text preview result for Explorer details panel.
#[derive(Debug, Clone)]
pub(crate) struct FilePreview {
    /// Virtual path that was previewed.
    pub(crate) virtual_path: String,
    /// UTF-8 preview body (truncated safely at [`MAX_PREVIEW_BYTES`]).
    pub(crate) text: String,
    /// Whether the file was larger than the preview limit.
    pub(crate) truncated: bool,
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

/// Live progress update emitted while the durable transfer queue executes.
#[derive(Debug, Clone)]
pub(crate) enum TransferStreamEvent {
    /// A single job reported progress or state change.
    Progress {
        /// Job ID.
        job_id: String,
        /// Current state.
        state: TransferJobState,
        /// Bytes transferred so far.
        transferred_bytes: u64,
        /// Total expected bytes when known.
        total_bytes: Option<u64>,
    },
    /// Queue execution finished cleanly or failed.
    Finished(Result<String, String>),
}

/// Persisted non-secret desktop UI preferences.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct UiPreferences {
    /// `"dark"`, `"light"`, or `"system"`.
    #[serde(default = "default_theme_pref")]
    pub(crate) theme_mode: String,
    /// Start with sidebar collapsed.
    #[serde(default)]
    pub(crate) sidebar_collapsed: bool,
    /// `"list"` or `"grid"`.
    #[serde(default = "default_view_pref")]
    pub(crate) explorer_view: String,
    /// `"shallow"` or `"content"`.
    #[serde(default = "default_index_pref")]
    pub(crate) index_mode: String,
    /// Pinned favorite virtual paths shown in the sidebar.
    #[serde(default)]
    pub(crate) favorites: Vec<String>,
    /// Whether dual-pane browsing is enabled in Explorer.
    #[serde(default)]
    pub(crate) dual_pane_enabled: bool,
    /// Keep running in the system tray for background backups when the window is closed.
    #[serde(default)]
    pub(crate) close_to_tray: bool,
}

fn default_theme_pref() -> String {
    "dark".to_owned()
}
fn default_view_pref() -> String {
    "list".to_owned()
}
fn default_index_pref() -> String {
    "shallow".to_owned()
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme_mode: default_theme_pref(),
            sidebar_collapsed: false,
            explorer_view: default_view_pref(),
            index_mode: default_index_pref(),
            favorites: Vec::new(),
            dual_pane_enabled: false,
            close_to_tray: false,
        }
    }
}

fn ui_prefs_path() -> Result<PathBuf, String> {
    let cfg = default_config_path().map_err(|e| e.to_string())?;
    let parent = cfg
        .parent()
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    Ok(parent.join("ui_prefs.toml"))
}

/// Loads non-secret UI preferences (defaults cleanly if missing or unreadable).
#[must_use]
pub(crate) fn load_ui_prefs() -> UiPreferences {
    let Ok(path) = ui_prefs_path() else {
        return UiPreferences::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UiPreferences::default();
    };
    toml::from_str(&raw).unwrap_or_default()
}

/// Persists non-secret UI preferences atomically.
pub(crate) async fn save_ui_prefs(prefs: UiPreferences) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let path = ui_prefs_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = toml::to_string_pretty(&prefs).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn load_runtime()
-> Result<(DriveQuiltConfig, StorageRegistry, Vec<ProviderSummary>), String> {
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default()
        .build_http_client()
        .map_err(|e| e.to_string())?;
    let (registry, unavail) = drivequilt_storage::load_configured_registry(&cfg, &store, &http);
    let offline = unavail
        .into_iter()
        .map(|u| match u.health {
            ProviderHealth::NeedsReauth => {
                let gd = cfg.gdrive_providers.iter().find(|g| g.id == u.id);
                let wd = cfg.webdav_providers.iter().find(|w| w.id == u.id);
                ProviderSummary {
                    id: u.id.to_string(),
                    name: u.display_name,
                    kind: u.kind,
                    location: u.location,
                    health: "needs_reauth".to_owned(),
                    is_online: false,
                    needs_reauth: true,
                    total_bytes: None,
                    used_bytes: None,
                    available_bytes: None,
                    is_shared: gd.is_some(),
                    quota_status: if gd.is_some() {
                        "Unavailable (OAuth sign-in required)".to_owned()
                    } else {
                        "Credentials missing".to_owned()
                    },
                    remote_email: gd
                        .and_then(|g| g.remote_email.clone())
                        .or_else(|| wd.map(|w| w.username.clone())),
                    scope_label: gd.map(|g| g.scope.summary().to_owned()),
                }
            }
            other => unavail_summary(
                u.id.as_str(),
                &u.display_name,
                &u.kind,
                &u.location,
                &format!("{other:?}"),
            ),
        })
        .collect();

    Ok((cfg, registry, offline))
}

fn unavail_summary(id: &str, name: &str, kind: &str, loc: &str, reason: &str) -> ProviderSummary {
    ProviderSummary {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
        location: loc.to_owned(),
        health: format!("unavailable: {reason}"),
        is_online: false,
        needs_reauth: false,
        total_bytes: None,
        used_bytes: None,
        available_bytes: None,
        is_shared: false,
        quota_status: "Unavailable".to_owned(),
        remote_email: None,
        scope_label: None,
    }
}

pub(crate) fn open_metadata_db(verify: bool) -> Result<MetadataDb, String> {
    let db_path = default_db_path().map_err(|e| e.to_string())?;
    if verify {
        let report = MetadataDb::open_with_recovery(&db_path).map_err(|e| e.to_string())?;
        Ok(report.db)
    } else {
        MetadataDb::open(&db_path, false).map_err(|e| e.to_string())
    }
}

/// A cached lookup target; indexed IDs disambiguate duplicate provider filenames.
pub(crate) enum FileLookup {
    Path(String),
    Entry(i64),
}

/// Reads known copies and size-only candidates without constructing providers.
pub(crate) async fn lookup_file_copies(
    target: FileLookup,
) -> Result<drivequilt_metadata::FileCopies, String> {
    let db = tokio::task::spawn_blocking(|| open_metadata_db(false))
        .await
        .map_err(|e| e.to_string())??;
    let result = async {
        let id = match target {
            FileLookup::Entry(id) => id,
            FileLookup::Path(path) => {
                let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
                let (account, rel) = vp
                    .resolve()
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "Select an indexed regular file.".to_owned())?;
                db.indexed_file_at(
                    account.to_string(),
                    format!("/{}", rel.as_str().trim_matches('/')),
                )
                .await
                .map_err(|e| e.to_string())?
                .entry
                .id
            }
        };
        db.lookup_file_copies(id, 50)
            .await
            .map_err(|e| e.to_string())
    }
    .await;
    close_copies_db(db, result).await
}

/// Explicit verification reads one complete file, then refreshes the cached panel.
pub(crate) async fn verify_file_copies(
    entry_id: i64,
    focus_id: i64,
    cancel: CancellationToken,
) -> Result<drivequilt_metadata::FileCopies, String> {
    let db = tokio::task::spawn_blocking(|| open_metadata_db(false))
        .await
        .map_err(|e| e.to_string())??;
    let result = async {
        let selected = db
            .lookup_file_copies(entry_id, 1)
            .await
            .map_err(|e| e.to_string())?
            .selected;
        let label = selected.account_label;
        let provider = tokio::task::spawn_blocking(move || {
            let (_, registry, _) = load_runtime()?;
            registry
                .get(&ProviderId::new(label).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        drivequilt_metadata::verify_indexed_file(&db, provider.as_ref(), entry_id, &cancel)
            .await
            .map_err(|e| e.to_string())?;
        db.lookup_file_copies(focus_id, 50)
            .await
            .map_err(|e| e.to_string())
    }
    .await;
    close_copies_db(db, result).await
}

async fn close_copies_db(
    db: MetadataDb,
    result: Result<drivequilt_metadata::FileCopies, String>,
) -> Result<drivequilt_metadata::FileCopies, String> {
    match (result, db.close().await) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(format!("Could not close the file index: {error}")),
        (Err(error), Err(close)) => {
            Err(format!("{error}; could not close the file index: {close}"))
        }
    }
}

fn format_health(health: ProviderHealth) -> (String, bool, bool) {
    match health {
        ProviderHealth::Online => ("online".to_owned(), true, false),
        ProviderHealth::NeedsReauth => ("needs_reauth".to_owned(), false, true),
        ProviderHealth::Offline { reason } => (format!("offline: {reason}"), false, false),
        ProviderHealth::Degraded { reason } => (format!("degraded: {reason}"), true, false),
        ProviderHealth::Unavailable { reason } => (format!("unavailable: {reason}"), false, false),
    }
}

fn format_quota_status(status: QuotaStatus) -> String {
    match status {
        QuotaStatus::Available => "Reported".to_owned(),
        QuotaStatus::Unknown => "Quota unknown".to_owned(),
        QuotaStatus::Unlimited => "Unlimited / unmetered".to_owned(),
    }
}

/// Loads providers, quotas, vault status, metadata DB stats, recent files, and index runs.
pub(crate) async fn load_dashboard() -> Result<DashboardSnapshot, String> {
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let vault_available = store.is_available().is_ok();
    let tokens = TokenManager::new(Arc::clone(&store), reqwest::Client::new());
    let oauth_client_configured = tokens
        .load_client_config(&CredentialId::for_oauth_client(DEFAULT_GOOGLE_CLIENT_NAME))
        .is_ok();
    let config_path = default_config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let db_path = default_db_path()
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    let (cfg, registry, mut providers) = load_runtime()?;

    let mut seen_drive_perms = BTreeSet::new();
    let mut known_total: u64 = 0;
    let mut known_used: u64 = 0;
    let mut known_avail: u64 = 0;
    let mut unknown_count = providers.len();
    let mut shared_count = providers.iter().filter(|p| p.is_shared).count();
    let mut incomplete = !providers.is_empty();

    if let Ok(descriptors) = registry.descriptors() {
        for desc in descriptors {
            let Ok(provider) = registry.get(&desc.id) else {
                continue;
            };
            let (health_label, is_online, needs_reauth) = format_health(provider.health().await);
            let quota = provider.quota().await.ok().unwrap_or_default();
            let mut dedup = false;
            let mut remote_email = None;
            let mut scope_label = None;

            if let Some(gd) = cfg.find_gdrive(&desc.id) {
                remote_email.clone_from(&gd.remote_email);
                scope_label = Some(gd.scope.summary().to_owned());
                if let Some(perm) = &gd.remote_permission_id
                    && !seen_drive_perms.insert(perm.clone())
                {
                    dedup = true;
                }
            } else if let Some(wd) = cfg.find_webdav(&desc.id) {
                remote_email = Some(wd.username.clone());
            }

            if quota.is_shared && !dedup {
                shared_count += 1;
            }
            if quota.status != QuotaStatus::Available {
                incomplete = true;
                unknown_count += 1;
            } else if !dedup {
                if let Some(t) = quota.total_bytes {
                    known_total = known_total.saturating_add(t);
                } else {
                    incomplete = true;
                }
                if let Some(u) = quota.used_bytes {
                    known_used = known_used.saturating_add(u);
                }
                if let Some(a) = quota.available_bytes {
                    known_avail = known_avail.saturating_add(a);
                }
            }

            providers.push(ProviderSummary {
                id: desc.id.to_string(),
                name: desc.display_name,
                kind: desc.kind.to_string(),
                location: desc.location,
                health: health_label,
                is_online,
                needs_reauth,
                total_bytes: quota.total_bytes,
                used_bytes: quota.used_bytes,
                available_bytes: quota.available_bytes,
                is_shared: quota.is_shared,
                quota_status: format_quota_status(quota.status),
                remote_email,
                scope_label,
            });
        }
    }
    providers.sort_by(|a, b| a.id.cmp(&b.id));

    let (db_stats, recent_files, recent_runs, indexed_by_provider) = match open_metadata_db(false) {
        Ok(db) => {
            let stats = db.stats().await.ok();
            let recents = query_recent_files(&db, 12).await.unwrap_or_default();
            let runs = query_recent_runs(&db, 8).await.unwrap_or_default();
            let by_prov = query_by_provider(&db).await.unwrap_or_default();
            let _ = db.close().await;
            (stats, recents, runs, by_prov)
        }
        Err(_) => (None, Vec::new(), Vec::new(), Vec::new()),
    };

    Ok(DashboardSnapshot {
        vault_available,
        oauth_client_configured,
        providers,
        known_total_bytes: known_total,
        known_used_bytes: known_used,
        known_available_bytes: known_avail,
        unknown_quota_count: unknown_count,
        shared_quota_count: shared_count,
        is_incomplete_estimate: incomplete,
        db_stats,
        recent_files,
        recent_runs,
        indexed_by_provider,
        db_path,
        config_path,
    })
}

/// Loads recent indexed files for the dedicated Recent Files screen.
pub(crate) async fn load_recent_files(limit: usize) -> Result<Vec<RecentFileEntry>, String> {
    let db = open_metadata_db(false)?;
    let out = query_recent_files(&db, limit).await;
    let _ = db.close().await;
    out
}

async fn query_recent_files(db: &MetadataDb, limit: usize) -> Result<Vec<RecentFileEntry>, String> {
    let db = db.clone();
    let capped = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT a.label, a.display_name, e.name, e.logical_path, e.extension,
                        e.size_bytes, e.modified_at, e.indexed_at, a.health_state
                 FROM entries e
                 JOIN accounts a ON a.id = e.account_id
                 WHERE e.entry_kind = 'file' AND e.is_trashed = 0
                 ORDER BY COALESCE(e.modified_at, e.indexed_at) DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([capped], |row| {
                let label: String = row.get(0)?;
                let logical: String = row.get(3)?;
                let health: String = row.get(8)?;
                Ok(RecentFileEntry {
                    virtual_path: format!("/{label}{logical}"),
                    account_label: label,
                    provider_name: row.get(1)?,
                    name: row.get(2)?,
                    size_bytes: row
                        .get::<_, Option<i64>>(5)?
                        .and_then(|v| u64::try_from(v).ok()),
                    modified_at: row.get(6)?,
                    indexed_at: row.get(7)?,
                    is_offline: health != "online",
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn query_recent_runs(db: &MetadataDb, limit: usize) -> Result<Vec<IndexRunItem>, String> {
    let db = db.clone();
    let capped = i64::try_from(limit.clamp(1, 50)).unwrap_or(10);
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT a.label, r.mode, r.state, r.entries_written, r.bytes_scanned,
                        r.started_at, r.finished_at
                 FROM index_runs r
                 JOIN accounts a ON a.id = r.account_id
                 ORDER BY r.started_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([capped], |row| {
                Ok(IndexRunItem {
                    account_label: row.get(0)?,
                    mode: row.get(1)?,
                    state: row.get(2)?,
                    entries_written: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                    bytes_scanned: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                    started_at: row.get(5)?,
                    finished_at: row.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn query_by_provider(db: &MetadataDb) -> Result<Vec<DistributionRow>, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT a.display_name, a.provider_kind,
                        COUNT(e.id),
                        COALESCE(SUM(CASE WHEN e.entry_kind = 'file' AND e.is_trashed = 0
                                          THEN COALESCE(e.size_bytes, 0) ELSE 0 END), 0)
                 FROM accounts a
                 LEFT JOIN entries e ON e.account_id = a.id AND e.entry_kind = 'file' AND e.is_trashed = 0
                 GROUP BY a.id
                 ORDER BY 4 DESC, a.display_name ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(DistributionRow {
                    label: row.get(0)?,
                    file_count: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    bytes: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Loads real storage analytics directly from `SQLite` metadata.
pub(crate) async fn load_analytics() -> Result<AnalyticsSnapshot, String> {
    let db = open_metadata_db(false)?;
    let db_stats = db.stats().await.ok();
    let by_provider = query_by_provider(&db).await.unwrap_or_default();
    let recent_runs = query_recent_runs(&db, 15).await.unwrap_or_default();

    let db_clone = db.clone();
    let (by_category, top_extensions, duplicate_groups) =
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let conn = db_clone.open_reader().map_err(|e| e.to_string())?;

            // Extension aggregation -> rolled into categories & top extensions.
            let mut ext_stmt = conn
                .prepare(
                    "SELECT COALESCE(LOWER(extension), ''), COUNT(*), COALESCE(SUM(size_bytes), 0)
                     FROM entries
                     WHERE entry_kind = 'file' AND is_trashed = 0
                     GROUP BY COALESCE(LOWER(extension), '')
                     ORDER BY 3 DESC",
                )
                .map_err(|e| e.to_string())?;
            let ext_rows = ext_stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                        u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut cat_map: BTreeMap<&'static str, (u64, u64)> = BTreeMap::new();
            let mut top_exts = Vec::new();
            for row in ext_rows {
                let (ext, count, bytes) = row.map_err(|e| e.to_string())?;
                let cat = file_category(if ext.is_empty() {
                    None
                } else {
                    Some(ext.as_str())
                });
                let entry = cat_map.entry(cat).or_insert((0, 0));
                entry.0 = entry.0.saturating_add(count);
                entry.1 = entry.1.saturating_add(bytes);
                if top_exts.len() < 12 {
                    top_exts.push(DistributionRow {
                        label: if ext.is_empty() {
                            "(no ext)".to_owned()
                        } else {
                            format!(".{ext}")
                        },
                        file_count: count,
                        bytes,
                    });
                }
            }

            let mut by_cat: Vec<DistributionRow> = cat_map
                .into_iter()
                .map(|(cat, (count, bytes))| DistributionRow {
                    label: cat.to_owned(),
                    file_count: count,
                    bytes,
                })
                .collect();
            by_cat.sort_by_key(|row| std::cmp::Reverse(row.bytes));

            let mut dup_stmt = conn
                .prepare(
                    "SELECT size_bytes, COUNT(*), MIN(name)
                     FROM entries
                     WHERE entry_kind = 'file' AND is_trashed = 0 AND size_bytes > 0
                     GROUP BY size_bytes
                     HAVING COUNT(*) >= 2
                     ORDER BY size_bytes * (COUNT(*) - 1) DESC
                     LIMIT 10",
                )
                .map_err(|e| e.to_string())?;
            let dup_rows = dup_stmt
                .query_map([], |row| {
                    let size = u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0);
                    let count = u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0);
                    let sample_name: String = row.get(2)?;
                    Ok(DuplicateGroup {
                        size_bytes: size,
                        count,
                        potential_reclaim_bytes: size.saturating_mul(count.saturating_sub(1)),
                        sample_name,
                    })
                })
                .map_err(|e| e.to_string())?;
            let mut dups = Vec::new();
            for d in dup_rows {
                dups.push(d.map_err(|e| e.to_string())?);
            }
            Ok((by_cat, top_exts, dups))
        })
        .await
        .map_err(|e| e.to_string())??;

    let _ = db.close().await;
    Ok(AnalyticsSnapshot {
        db_stats,
        by_provider,
        by_category,
        top_extensions,
        duplicate_groups,
        recent_runs,
    })
}

/// Lists `/`, a direct OS path (`C:\...`), or a virtual directory, falling back to offline `SQLite` metadata.
pub(crate) async fn list_virtual_dir(path: String) -> Result<ExplorerListing, String> {
    if crate::local_devices::is_os_path(&path) {
        return crate::local_devices::list_os_dir(path, false).await;
    }
    let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
    let (cfg, registry, _) = load_runtime()?;

    if vp.is_root() {
        return Ok(build_root_listing(&cfg));
    }

    if let Ok((provider, rel_path)) = registry.resolve(&vp)
        && let Ok(listed) = provider.list(&rel_path).await
    {
        let pid = provider.descriptor().id.to_string();
        let entries = listed
            .into_iter()
            .map(|m| {
                let rel = m.path.as_str().trim_matches('/');
                let full_vp = format!("/{pid}/{rel}");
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
                    provider_id: pid.clone(),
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
            name: l.name.clone(),
            virtual_path: format!("/{}", l.id),
            provider_id: l.id.to_string(),
            is_dir: true,
            kind_label: "local_fs".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for g in &cfg.gdrive_providers {
        entries.push(ExplorerEntry {
            name: g.name.clone(),
            virtual_path: format!("/{}", g.id),
            provider_id: g.id.to_string(),
            is_dir: true,
            kind_label: "google_drive".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for w in &cfg.webdav_providers {
        entries.push(ExplorerEntry {
            name: w.name.clone(),
            virtual_path: format!("/{}", w.id),
            provider_id: w.id.to_string(),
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
    for s in &cfg.s3_providers {
        let kind_label = match s.flavor {
            drivequilt_storage::S3CompatFlavor::S3 => "s3",
            drivequilt_storage::S3CompatFlavor::CloudflareR2 => "cloudflare_r2",
            drivequilt_storage::S3CompatFlavor::BackblazeB2 => "backblaze_b2",
        };
        entries.push(ExplorerEntry {
            name: s.name.clone(),
            virtual_path: format!("/{}", s.id),
            provider_id: s.id.to_string(),
            is_dir: true,
            kind_label: kind_label.to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for o in &cfg.onedrive_providers {
        entries.push(ExplorerEntry {
            name: o.name.clone(),
            virtual_path: format!("/{}", o.id),
            provider_id: o.id.to_string(),
            is_dir: true,
            kind_label: "onedrive".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for d in &cfg.dropbox_providers {
        entries.push(ExplorerEntry {
            name: d.name.clone(),
            virtual_path: format!("/{}", d.id),
            provider_id: d.id.to_string(),
            is_dir: true,
            kind_label: "dropbox".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for sf in &cfg.sftp_providers {
        entries.push(ExplorerEntry {
            name: sf.name.clone(),
            virtual_path: format!("/{}", sf.id),
            provider_id: sf.id.to_string(),
            is_dir: true,
            kind_label: "sftp".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for h in &cfg.http_providers {
        entries.push(ExplorerEntry {
            name: h.name.clone(),
            virtual_path: format!("/{}", h.id),
            provider_id: h.id.to_string(),
            is_dir: true,
            kind_label: "http".to_owned(),
            size_bytes: None,
            modified_at: None,
        });
    }
    for f in &cfg.ftp_providers {
        entries.push(ExplorerEntry {
            name: f.name.clone(),
            virtual_path: format!("/{}", f.id),
            provider_id: f.id.to_string(),
            is_dir: true,
            kind_label: "ftp".to_owned(),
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
    let pid_str = pid.to_string();
    let parent_key = if rel_path.as_str().is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", rel_path.as_str().trim_matches('/'))
    };
    let db = open_metadata_db(false)?;
    let cached = db
        .list_children_offline(pid_str.clone(), parent_key, false, 1000, 0)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    let entries = cached
        .into_iter()
        .map(|e| ExplorerEntry {
            name: e.name,
            virtual_path: format!("/{pid_str}{}", e.logical_path),
            provider_id: pid_str.clone(),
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

/// Safely reads up to 16 KiB of UTF-8 text preview from a local OS or provider file.
pub(crate) async fn preview_file_content(virtual_path: String) -> Result<FilePreview, String> {
    if crate::local_devices::is_os_path(&virtual_path) {
        return crate::local_devices::read_os_preview(virtual_path).await;
    }
    let (provider, rel) = tokio::task::spawn_blocking({
        let virtual_path = virtual_path.clone();
        move || {
            let vp = VirtualPath::parse(&virtual_path).map_err(|e| e.to_string())?;
            let (pid, rel) = vp
                .resolve()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "cannot preview namespace root".to_owned())?;
            let cfg_path = default_config_path().map_err(|e| e.to_string())?;
            let cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
            let Some(local) = cfg.find_local(&pid) else {
                return Err(
                    "Inline preview is currently available for local storage files.".to_owned(),
                );
            };
            let provider =
                LocalFsProvider::new(local.id.clone(), local.name.clone(), &local.root_path)
                    .map_err(|e| e.to_string())?;
            Ok::<_, String>((provider, rel))
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    let (text, truncated) = read_local_preview(&provider, &rel).await?;
    Ok(FilePreview {
        virtual_path,
        text,
        truncated,
    })
}

async fn read_local_preview(
    provider: &LocalFsProvider,
    rel: &ProviderPath,
) -> Result<(String, bool), String> {
    let meta = provider.stat(rel).await.map_err(|e| e.to_string())?;
    if meta.kind != EntryKind::File {
        return Err("Selected path is not a regular file.".to_owned());
    }
    let mut stream = provider
        .read_stream(rel, None)
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(MAX_PREVIEW_BYTES + 1);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        let remaining = MAX_PREVIEW_BYTES + 1 - buf.len();
        buf.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if buf.len() > MAX_PREVIEW_BYTES {
            break;
        }
    }
    let truncated = buf.len() > MAX_PREVIEW_BYTES;
    let text = String::from_utf8_lossy(&buf[..buf.len().min(MAX_PREVIEW_BYTES)]).into_owned();
    Ok((text, truncated))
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

/// Indexes all online providers into `SQLite` + FTS5 using the requested mode.
pub(crate) async fn index_all_providers(content_mode: bool) -> Result<String, String> {
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let cancel = CancellationToken::new();
    let opts = IndexOptions {
        mode: if content_mode {
            IndexMode::Content
        } else {
            IndexMode::Shallow
        },
        ..IndexOptions::default()
    };
    let mut total_written: u64 = 0;
    let mut count = 0usize;
    let mut errors = Vec::new();
    for desc in registry.descriptors().map_err(|e| e.to_string())? {
        let provider = registry.get(&desc.id).map_err(|e| e.to_string())?;
        match index_provider(
            &db,
            provider.as_ref(),
            &ProviderPath::root(),
            &opts,
            &cancel,
        )
        .await
        {
            Ok(summary) => {
                total_written = total_written.saturating_add(summary.entries_written);
                count += 1;
            }
            Err(err) => {
                errors.push(format!("{}: {err}", desc.id));
            }
        }
    }
    let _ = db.checkpoint_truncate().await;
    let _ = db.close().await;
    if count == 0 && !errors.is_empty() {
        return Err(format!("Indexing failed: {}", errors.join("; ")));
    }
    if errors.is_empty() {
        Ok(format!(
            "Indexed {count} provider(s): {total_written} entries updated."
        ))
    } else {
        Ok(format!(
            "Indexed {count} provider(s) ({total_written} entries); {} skipped.",
            errors.len()
        ))
    }
}

/// Lists durable transfer jobs from `SQLite`.
pub(crate) async fn list_transfers() -> Result<Vec<TransferJobRecord>, String> {
    let db = open_metadata_db(false)?;
    let jobs = db
        .list_transfer_jobs(None, 200)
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

/// Enqueues a durable batch of `copy` or `move` jobs sequentially on a single DB connection
/// so SQLite write contention and early-queue-start races cannot occur.
pub(crate) async fn enqueue_transfer_batch(
    op_kind: TransferOpKind,
    pairs: Vec<(String, String)>,
) -> Result<String, String> {
    if pairs.is_empty() {
        return Err("No items selected for transfer.".to_owned());
    }
    let (_cfg, registry, _) = load_runtime()?;
    let registry = Arc::new(registry);
    let db = open_metadata_db(true)?;
    let engine = TransferEngine::new(db.clone(), registry, TransferEngineConfig::default());
    let mut queued = 0usize;
    let mut errors = Vec::new();
    for (src, dst) in pairs {
        let src_vp = match VirtualPath::parse(&src) {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("{src}: {e}"));
                continue;
            }
        };
        let dst_vp = match VirtualPath::parse(&dst) {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("{dst}: {e}"));
                continue;
            }
        };
        match engine
            .enqueue_virtual(op_kind, &src_vp, &dst_vp, OverwritePolicy::Fail)
            .await
        {
            Ok(_) => queued += 1,
            Err(e) => errors.push(format!("{src} -> {dst}: {e}")),
        }
    }
    let _ = db.close().await;
    if errors.is_empty() {
        Ok(format!(
            "Queued {queued} {} job(s) and started transfer queue.",
            op_kind.as_str()
        ))
    } else if queued > 0 {
        Ok(format!(
            "Queued {queued} {} job(s) ({} failed: {}).",
            op_kind.as_str(),
            errors.len(),
            errors.join("; ")
        ))
    } else {
        Err(format!(
            "Could not queue any {} job: {}",
            op_kind.as_str(),
            errors.join("; ")
        ))
    }
}

/// Enqueues a durable local OS file upload into a virtual destination path.
pub(crate) async fn enqueue_upload(
    local_path: PathBuf,
    dst_vp_str: String,
) -> Result<String, String> {
    let dst_vp = VirtualPath::parse(&dst_vp_str).map_err(|e| e.to_string())?;
    let (dst_id, _) = dst_vp
        .resolve()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Select a provider folder before uploading.".to_owned())?;
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let engine = TransferEngine::new(
        db.clone(),
        Arc::new(registry),
        TransferEngineConfig::default(),
    );
    let job = engine
        .enqueue_local_transfer(
            TransferOpKind::Upload,
            local_path.display().to_string(),
            None,
            dst_vp.to_string(),
            Some(dst_id.to_string()),
            OverwritePolicy::Fail,
        )
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!("Queued upload job {}", job.id))
}

/// Enqueues a durable download from a virtual file path to a local OS path.
pub(crate) async fn enqueue_download(
    src_vp_str: String,
    local_path: PathBuf,
) -> Result<String, String> {
    let src_vp = VirtualPath::parse(&src_vp_str).map_err(|e| e.to_string())?;
    let (src_id, _) = src_vp
        .resolve()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Cannot download namespace root.".to_owned())?;
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let engine = TransferEngine::new(
        db.clone(),
        Arc::new(registry),
        TransferEngineConfig::default(),
    );
    let job = engine
        .enqueue_local_transfer(
            TransferOpKind::Download,
            src_vp.to_string(),
            Some(src_id.to_string()),
            local_path.display().to_string(),
            None,
            OverwritePolicy::Fail,
        )
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!("Queued download job {}", job.id))
}

/// Streams live progress updates from [`TransferEngine::run_until_idle`] back to the UI.
pub(crate) fn run_transfer_queue_stream() -> impl iced::futures::Stream<Item = TransferStreamEvent>
{
    iced::stream::channel(32, async |mut output| {
        let setup = (|| {
            let (_cfg, registry, _) = load_runtime()?;
            let db = open_metadata_db(true)?;
            Ok::<_, String>((registry, db))
        })();

        let (registry, db) = match setup {
            Ok(pair) => pair,
            Err(err) => {
                let _ = output.send(TransferStreamEvent::Finished(Err(err))).await;
                return;
            }
        };

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<TransferStreamEvent>();
        let last_emit = Arc::new(std::sync::Mutex::new((
            Instant::now(),
            None::<TransferJobState>,
        )));
        let cb: JobEventCallback = Arc::new(move |job_id, state, transferred, total| {
            let should_send = if let Ok(mut guard) = last_emit.lock() {
                let state_changed = guard.1 != Some(state);
                let elapsed = guard.0.elapsed() >= Duration::from_millis(80);
                if state_changed || elapsed {
                    guard.0 = Instant::now();
                    guard.1 = Some(state);
                    true
                } else {
                    false
                }
            } else {
                true
            };
            if should_send {
                let _ = tx.send(TransferStreamEvent::Progress {
                    job_id: job_id.to_owned(),
                    state,
                    transferred_bytes: transferred,
                    total_bytes: total,
                });
            }
        });

        let engine = TransferEngine::new(
            db.clone(),
            Arc::new(registry),
            TransferEngineConfig::default(),
        );
        let run_handle = tokio::spawn(async move {
            let res = engine
                .run_until_idle(&CancellationToken::new(), Some(cb))
                .await
                .map_err(|e| e.to_string());
            let _ = db.close().await;
            res
        });

        while let Some(ev) = rx.recv().await {
            let _ = output.send(ev).await;
        }

        let summary = match run_handle.await {
            Ok(Ok(s)) => Ok(format!(
                "Queue complete: {} completed, {} retried, {} failed, {} recovered.",
                s.completed, s.retried, s.failed, s.recovered_on_startup
            )),
            Ok(Err(err)) => Err(err),
            Err(err) => Err(format!("Transfer worker task failed: {err}")),
        };
        let _ = output.send(TransferStreamEvent::Finished(summary)).await;
    })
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

/// Creates a directory inside a direct OS path or configured provider.
pub(crate) async fn create_virtual_dir(path: String) -> Result<String, String> {
    if crate::local_devices::is_os_path(&path) {
        let p = std::path::PathBuf::from(crate::local_devices::normalize_os_path(&path));
        let parent = p
            .parent()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = p
            .file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default();
        return crate::local_devices::create_os_dir(parent, name)
            .await
            .map(|created| format!("Created folder {created}"));
    }
    let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = load_runtime()?;
    let (provider, rel) = registry.resolve(&vp).map_err(|e| e.to_string())?;
    provider.create_dir(&rel).await.map_err(|e| e.to_string())?;
    Ok(format!("Created folder {vp}"))
}

#[cfg(test)]
fn delete_result(deleted: usize, errors: &[String]) -> Result<String, String> {
    if errors.is_empty() {
        Ok(format!("Deleted {deleted} item(s)."))
    } else {
        Err(format!(
            "Deleted {deleted} item(s), but {} failed: {}",
            errors.len(),
            errors.join("; ")
        ))
    }
}

/// Tests live connection health and quota for a single configured provider.
pub(crate) async fn test_provider_connection(id: String) -> Result<String, String> {
    let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
    let (_cfg, registry, offline) = load_runtime()?;
    if let Some(off) = offline.iter().find(|p| p.id == id) {
        return Err(format!("{} is {}", off.name, off.health));
    }
    let provider = registry.get(&pid).map_err(|e| e.to_string())?;
    let (health_label, is_online, _) = format_health(provider.health().await);
    let quota = provider.quota().await.ok().unwrap_or_default();
    let q_status = format_quota_status(quota.status);
    if is_online {
        Ok(format!("{pid}: {health_label} ({q_status})"))
    } else {
        Err(format!("{pid}: {health_label}"))
    }
}

/// Opens a native OS folder picker dialog via `rfd`.
pub(crate) async fn pick_local_folder() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Select Local Storage Folder for DriveQuilt")
        .pick_folder()
        .await
        .map(|h| h.path().to_path_buf())
}

/// Opens a native OS file picker dialog for uploading to a provider.
pub(crate) async fn pick_upload_file() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Select File to Upload via DriveQuilt")
        .pick_file()
        .await
        .map(|h| h.path().to_path_buf())
}

/// Opens a native OS save dialog for downloading a file from a provider.
pub(crate) async fn pick_download_target(suggested_name: String) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Save Downloaded File")
        .set_file_name(&suggested_name)
        .save_file()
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
        Ok(format!("Connected local storage '{pid}'."))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Saves BYO Google Desktop OAuth client credentials securely in the OS keyring.
pub(crate) async fn save_google_oauth_client(
    client_id: String,
    client_secret: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let cid = client_id.trim().to_owned();
        if cid.is_empty() {
            return Err("Google OAuth Client ID is required.".to_owned());
        }
        let secret = if client_secret.trim().is_empty() {
            None
        } else {
            Some(secrecy::SecretString::from(client_secret.trim().to_owned()))
        };
        let cfg = OAuthClientConfig::google_desktop(cid, secret);
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store.is_available().map_err(|e| e.to_string())?;
        let cred_id = CredentialId::for_oauth_client(DEFAULT_GOOGLE_CLIENT_NAME);
        let tokens = TokenManager::new(store, reqwest::Client::new());
        tokens
            .save_client_config(&cred_id, &cfg)
            .map_err(|e| e.to_string())?;
        Ok("Saved Google OAuth client securely in OS keyring.".to_owned())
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
        let oauth_client_ref = CredentialId::for_oauth_client(DEFAULT_GOOGLE_CLIENT_NAME);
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
            "Added Google Drive '{pid}' ({}). Click Sign In to authorize via browser.",
            scope.summary()
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs interactive `OAuth2` PKCE loopback sign-in for a configured Google Drive account.
pub(crate) async fn login_google_drive(id: String) -> Result<String, String> {
    let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let gd = cfg
        .find_gdrive(&pid)
        .cloned()
        .ok_or_else(|| format!("Google Drive provider '{pid}' not found."))?;

    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default()
        .build_http_client()
        .map_err(|e| e.to_string())?;
    let tokens = TokenManager::new(Arc::clone(&store), http.clone());
    let oauth_client = tokens
        .load_client_config(&gd.oauth_client_ref)
        .map_err(|_| {
            "Configure your Google Desktop OAuth Client ID first in Connected Storage.".to_owned()
        })?;

    let listener = LoopbackListener::bind().await.map_err(|e| e.to_string())?;
    let redirect_uri = listener.redirect_uri().to_owned();
    let pkce = PkceSession::generate();
    let auth_url =
        build_authorization_url(&oauth_client, &redirect_uri, &[gd.scope.as_uri()], &pkce)
            .map_err(|e| e.to_string())?;
    open_system_browser(&auth_url).map_err(|e| e.to_string())?;

    let cancel = CancellationToken::new();
    let code = listener
        .wait_for_code(&pkce, DEFAULT_CALLBACK_TIMEOUT, &cancel)
        .await
        .map_err(|e| e.to_string())?;
    let token_set =
        exchange_authorization_code(&http, &oauth_client, &code, &redirect_uri, &pkce.verifier)
            .await
            .map_err(|e| e.to_string())?;
    tokens
        .save_tokens(&gd.credential_ref, &token_set)
        .map_err(|e| e.to_string())?;

    // Cache remote identity (non-secret email / permission id for quota dedup).
    let gcfg = GoogleDriveConfig::production(
        gd.id.clone(),
        gd.name.clone(),
        gd.credential_ref.clone(),
        oauth_client,
        gd.scope,
    );
    let provider = GoogleDriveProvider::new(gcfg, http, tokens);
    if let Ok((identity, _quota)) = provider.fetch_about().await
        && let Some(entry) = cfg.find_gdrive_mut(&pid)
    {
        entry.remote_email = identity.email;
        entry.remote_permission_id = identity.permission_id;
        cfg.save_to(&cfg_path).map_err(|e| {
            format!("Google Drive sign-in succeeded, but account identity could not be saved: {e}")
        })?;
    }

    Ok(format!("Signed in to Google Drive '{pid}' securely."))
}

/// Registers a new `WebDAV` or Alpha Cloud provider storing credentials strictly in OS keyring.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn add_webdav_provider(
    id: String,
    name: String,
    endpoint: String,
    root: String,
    username: String,
    password: String,
    allow_insecure_http: bool,
    is_alpha_cloud: bool,
    test_before_save: bool,
) -> Result<String, String> {
    let pid = ProviderId::new(&id).map_err(|e| e.to_string())?;
    let label = if name.trim().is_empty() {
        pid.to_string()
    } else {
        name.trim().to_owned()
    };
    let ep = endpoint.trim().to_owned();
    let user = username.trim().to_owned();
    let root_norm = if root.trim().is_empty() {
        "/".to_owned()
    } else {
        root.trim().to_owned()
    };
    if ep.is_empty() || user.is_empty() || password.is_empty() {
        return Err("Endpoint URL, username, and password are required.".to_owned());
    }
    let secret = secrecy::SecretString::from(password);

    if test_before_save {
        let test_cfg = WebDavConfig {
            id: pid.clone(),
            display_name: label.clone(),
            endpoint: ep.clone(),
            root: root_norm.clone(),
            username: user.clone(),
            password: secret.clone(),
            allow_insecure_http,
            disable_depth_infinity: true,
            is_alpha_cloud,
            network: NetworkPolicy::default(),
        };
        let probe = WebDavProvider::new(test_cfg).map_err(|e| e.to_string())?;
        let (health_label, is_online, _) = format_health(probe.health().await);
        if !is_online {
            return Err(format!("Connection test failed: {health_label}"));
        }
    }

    tokio::task::spawn_blocking(move || {
        let account_id = AccountId::new();
        let credential_ref =
            CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store.is_available().map_err(|e| e.to_string())?;
        store
            .save(&credential_ref, &secret)
            .map_err(|e| e.to_string())?;

        let cfg_path = default_config_path().map_err(|e| e.to_string())?;
        let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
        cfg.add_webdav(WebdavAccountConfig {
            id: pid.clone(),
            name: label,
            account_id,
            endpoint: ep,
            root: root_norm,
            username: user,
            credential_ref,
            allow_insecure_http,
            disable_depth_infinity: true,
            is_alpha_cloud,
        })
        .map_err(|e| e.to_string())?;
        cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
        Ok(format!(
            "Connected {} '{pid}' securely.",
            if is_alpha_cloud {
                "Alpha Cloud"
            } else {
                "WebDAV"
            }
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
            store.delete(&cred_id).map_err(|e| {
                format!("Provider '{pid}' was disconnected, but credential cleanup failed: {e}")
            })?;
        }
        Ok(format!(
            "Removed provider '{pid}' (files on disk and cloud are untouched)."
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs `PRAGMA wal_checkpoint(TRUNCATE)` on the metadata database.
pub(crate) async fn checkpoint_metadata_db() -> Result<String, String> {
    let db = open_metadata_db(false)?;
    db.checkpoint_truncate().await.map_err(|e| e.to_string())?;
    let usage = db.disk_usage();
    let _ = db.close().await;
    Ok(format!(
        "Metadata DB checkpointed (size now {}).",
        crate::format::format_bytes(usage.total_bytes())
    ))
}

/// Active loopback-only media streaming handle held in memory for clean cancellation.
#[derive(Debug, Clone)]
pub(crate) struct ActiveStream {
    /// Virtual path currently being streamed.
    pub(crate) virtual_path: String,
    /// Bound loopback socket address.
    pub(crate) bind_addr: String,
    /// Shared handle dropped/shutdown on stop.
    pub(crate) handle: Arc<tokio::sync::Mutex<Option<drivequilt_stream::StreamServerHandle>>>,
}

/// Returns `true` when `name` has a common audio, video, or image extension suitable for streaming.
#[must_use]
pub(crate) fn is_streamable_media(name: &str) -> bool {
    let ext = name
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "mp3"
            | "wav"
            | "flac"
            | "m4a"
            | "ogg"
            | "opus"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "pdf"
    )
}

/// Starts a loopback-only, token-authenticated streaming server and launches the OS player.
pub(crate) async fn start_media_stream(virtual_path: String) -> Result<ActiveStream, String> {
    let vp = VirtualPath::parse(&virtual_path).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = load_runtime()?;
    let (provider, rel) = registry.resolve(&vp).map_err(|e| e.to_string())?;
    let _meta = provider.stat(&rel).await.map_err(|e| e.to_string())?;
    let handle = drivequilt_stream::StreamServer::start_loopback(Arc::new(registry))
        .await
        .map_err(|e| e.to_string())?;
    let bind_addr = handle.addr().to_string();
    let url_tok = handle.stream_url_with_token(&vp);
    if let Err(err) = open::that_detached(url_tok.as_str()) {
        let _ = handle.shutdown().await;
        return Err(format!("Could not launch system media player: {err}"));
    }
    Ok(ActiveStream {
        virtual_path,
        bind_addr,
        handle: Arc::new(tokio::sync::Mutex::new(Some(handle))),
    })
}

/// Cleanly stops an active loopback media streaming session.
pub(crate) async fn stop_media_stream(stream: ActiveStream) -> Result<String, String> {
    let maybe_handle = stream.handle.lock().await.take();
    if let Some(handle) = maybe_handle {
        handle.shutdown().await.map_err(|e| e.to_string())?;
    }
    Ok(format!("Stopped streaming '{}'.", stream.virtual_path))
}

/// Renames a file or directory within the same OS folder or provider without overwriting existing targets.
pub(crate) async fn rename_virtual_entry(
    src_virtual_path: String,
    new_name: String,
) -> Result<String, String> {
    let trimmed = new_name.trim().to_owned();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
        return Err("Enter a valid filename without path separators.".to_owned());
    }
    if crate::local_devices::is_os_path(&src_virtual_path) {
        let src_path =
            std::path::PathBuf::from(crate::local_devices::normalize_os_path(&src_virtual_path));
        let Some(parent) = src_path.parent() else {
            return Err("Cannot rename a drive root.".to_owned());
        };
        let dst_path = parent.join(&trimmed);
        return tokio::task::spawn_blocking(move || {
            if dst_path.exists() {
                return Err(format!("'{}' already exists.", dst_path.display()));
            }
            std::fs::rename(&src_path, &dst_path).map_err(|e| e.to_string())?;
            Ok(format!("Renamed to '{trimmed}'."))
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let src_vp = VirtualPath::parse(&src_virtual_path).map_err(|e| e.to_string())?;
    let (pid, src_rel) = src_vp
        .resolve()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Cannot rename namespace root.".to_owned())?;
    let dst_rel = match src_rel.parent() {
        Some(parent) if !parent.as_str().is_empty() => {
            parent.join(trimmed).map_err(|e| e.to_string())?
        }
        _ => ProviderPath::parse(trimmed).map_err(|e| e.to_string())?,
    };
    let (_cfg, registry, _) = load_runtime()?;
    let provider = registry.get(&pid).map_err(|e| e.to_string())?;
    provider
        .rename(&src_rel, &dst_rel, OverwritePolicy::Fail)
        .await
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Renamed '{src_virtual_path}' → '/{pid}/{}'.",
        dst_rel.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::{delete_result, read_local_preview};
    use drivequilt_core::{ProviderId, ProviderPath};
    use drivequilt_storage::LocalFsProvider;
    use tempfile::TempDir;

    #[tokio::test]
    async fn preview_uses_local_provider_path_guard() {
        let root = TempDir::new().expect("root fixture");
        let provider = LocalFsProvider::new(
            ProviderId::new("preview-test").expect("provider id"),
            "Preview test",
            root.path(),
        )
        .expect("local provider");
        let staged = ProviderPath::parse(".drivequilt-stage/private.txt").expect("stage path");
        assert!(read_local_preview(&provider, &staged).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn preview_rejects_symlink_outside_root() {
        let root = TempDir::new().expect("root fixture");
        let outside = TempDir::new().expect("outside fixture");
        std::fs::write(outside.path().join("secret.txt"), b"outside").expect("outside file");
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape"))
            .expect("symlink fixture");
        let provider = LocalFsProvider::new(
            ProviderId::new("preview-test").expect("provider id"),
            "Preview test",
            root.path(),
        )
        .expect("local provider");
        let path = ProviderPath::parse("escape/secret.txt").expect("symlink path");
        assert!(read_local_preview(&provider, &path).await.is_err());
    }

    #[test]
    fn partial_delete_is_reported_as_failure() {
        let result = delete_result(1, &["/docs/protected.txt: permission denied".to_owned()]);
        let err = result.expect_err("partial deletion must not report success");
        assert!(err.contains("Deleted 1 item(s), but 1 failed"));
        assert!(err.contains("/docs/protected.txt"));
    }

    #[test]
    fn complete_delete_reports_success() {
        assert_eq!(
            delete_result(2, &[]).expect("complete deletion"),
            "Deleted 2 item(s)."
        );
    }
}
