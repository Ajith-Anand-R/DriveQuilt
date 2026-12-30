//! Async backend bridge for Synchronization and Backup (`drivequilt_sync`).

use std::path::PathBuf;

use drivequilt_core::{ProviderCapabilities, ProviderId};
use drivequilt_metadata::{AccountRecord, MetadataDb};
use drivequilt_storage::{
    DriveQuiltConfig, LocalFsProvider, StorageRegistry, SyncPairConfig as TomlSyncPairConfig,
    SyncPairMode, default_config_path,
};
use drivequilt_sync::{
    ConflictResolution, DeletePolicy, SyncConflictRecord, SyncEngine, SyncExecuteOptions, SyncMode,
    SyncPairConfig, SyncRunRecord, SyncStore,
};
use tokio_util::sync::CancellationToken;

use crate::backend::{load_runtime, open_metadata_db};
use crate::format::now_epoch_ms;

/// View model summarizing one configured sync pair plus its local path and recent history.
#[derive(Debug, Clone)]
pub(crate) struct SyncPairView {
    /// Pair slug ID.
    pub(crate) id: String,
    /// Display name.
    pub(crate) name: String,
    /// Mode label (`one_way_backup` / `bidirectional`).
    pub(crate) mode: String,
    /// Delete policy label (`preserve` default).
    pub(crate) delete_policy: String,
    /// Local filesystem root path.
    pub(crate) local_root: String,
    /// Remote provider slug.
    pub(crate) remote_account: String,
    /// Remote root prefix.
    pub(crate) remote_root: String,
    /// Enabled flag (`false` = paused).
    pub(crate) enabled: bool,
    /// Recent runs (newest first).
    pub(crate) runs: Vec<SyncRunRecord>,
    /// Unresolved conflicts.
    pub(crate) conflicts: Vec<SyncConflictRecord>,
}

async fn ensure_account_row(
    db: &MetadataDb,
    registry: &StorageRegistry,
    pid: &ProviderId,
) -> Result<String, String> {
    let existing = db.list_accounts().await.map_err(|e| e.to_string())?;
    if let Some(found) = existing.into_iter().find(|a| a.label == pid.as_str()) {
        return Ok(found.id);
    }
    let id = drivequilt_core::AccountId::new().to_string();
    let (kind, display_name, location, caps) = if let Ok(p) = registry.get(pid) {
        let d = p.descriptor();
        (
            d.kind.to_string(),
            d.display_name,
            d.location,
            d.capabilities,
        )
    } else {
        (
            "unknown".to_owned(),
            pid.to_string(),
            format!("unavailable://{pid}"),
            ProviderCapabilities::default(),
        )
    };
    db.upsert_account(AccountRecord {
        id: id.clone(),
        provider_kind: kind,
        label: pid.to_string(),
        display_name,
        root_locator: location,
        volume_uuid: None,
        capabilities: caps,
        quota_total: None,
        quota_used: None,
        quota_shared: false,
        health_state: "online".to_owned(),
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: now_epoch_ms(),
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(id)
}

/// Loads all configured sync pairs with run history and unresolved conflicts.
pub(crate) async fn load_sync_pairs() -> Result<Vec<SyncPairView>, String> {
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let db = open_metadata_db(true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pairs = store.list_pairs().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for p in pairs {
        let toml_pair = cfg.sync_pairs.iter().find(|c| c.id.as_str() == p.id);
        let local_root = toml_pair.map_or_else(
            || p.local_root.clone(),
            |c| c.local_root.display().to_string(),
        );
        let remote_account = toml_pair.map_or_else(
            || p.remote_account_id.clone(),
            |c| c.remote_account.to_string(),
        );
        let runs = store.list_runs(&p.id, 5).await.map_err(|e| e.to_string())?;
        let conflicts = store
            .list_conflicts(&p.id, true)
            .await
            .map_err(|e| e.to_string())?;
        out.push(SyncPairView {
            id: p.id,
            name: p.name,
            mode: p.mode.as_str().to_owned(),
            delete_policy: p.delete_policy.as_str().to_owned(),
            local_root,
            remote_account,
            remote_root: p.remote_root,
            enabled: p.enabled,
            runs,
            conflicts,
        });
    }
    let _ = db.close().await;
    Ok(out)
}

/// Detailed preview or execution result returned by `run_sync_pair`.
#[derive(Debug, Clone)]
pub(crate) struct SyncRunOutcome {
    /// Pair slug ID.
    pub(crate) pair_id: String,
    /// Human-readable status summary.
    pub(crate) message: String,
    /// Planned actions when running a preview (`dry_run = true`).
    pub(crate) preview_actions: Vec<String>,
}

/// Creates a new sync pair (never propagates deletions by default).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn create_sync_pair(
    id: String,
    name: String,
    local_root: PathBuf,
    remote_account: String,
    remote_root: String,
    bidirectional: bool,
    ignore_csv: String,
    delete_policy_str: String,
    delete_guard_pct: u8,
) -> Result<String, String> {
    let pair_id = ProviderId::new(id.trim()).map_err(|e| e.to_string())?;
    let remote_pid = ProviderId::new(remote_account.trim()).map_err(|e| e.to_string())?;
    let canonical_local =
        std::fs::canonicalize(&local_root).map_err(|e| format!("Invalid local folder: {e}"))?;
    let ignore_patterns: Vec<String> = ignore_csv
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let mode = if bidirectional {
        SyncMode::Bidirectional
    } else {
        SyncMode::OneWayBackup
    };
    let delete_policy = match delete_policy_str.trim() {
        "trash_or_archive" => DeletePolicy::TrashOrArchive,
        "mirror" => DeletePolicy::Mirror,
        _ => DeletePolicy::Preserve,
    };
    let guard_pct = delete_guard_pct.min(100);
    let display_name = if name.trim().is_empty() {
        pair_id.to_string()
    } else {
        name.trim().to_owned()
    };

    let (mut cfg, registry, _) = load_runtime()?;
    let _ = registry.get(&remote_pid).map_err(|e| e.to_string())?;
    if cfg.sync_pairs.iter().any(|p| p.id == pair_id) {
        return Err(format!("Sync pair '{pair_id}' already exists."));
    }
    cfg.sync_pairs.push(TomlSyncPairConfig {
        id: pair_id.clone(),
        name: display_name.clone(),
        mode: if bidirectional {
            SyncPairMode::Bidirectional
        } else {
            SyncPairMode::OneWayBackup
        },
        local_root: canonical_local,
        remote_account: remote_pid.clone(),
        remote_root: remote_root.trim().to_owned(),
        ignore_patterns: ignore_patterns.clone(),
        delete_guard_pct: guard_pct,
        soft_delete: delete_policy != DeletePolicy::Mirror,
        enabled: true,
    });
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    let db = open_metadata_db(true)?;
    let acct_id = ensure_account_row(&db, &registry, &remote_pid).await?;
    let store = SyncStore::from_metadata_db(&db);
    let mut pair = SyncPairConfig::new(
        pair_id.to_string(),
        display_name,
        mode,
        "",
        acct_id,
        remote_root.trim().trim_matches('/'),
    );
    pair.ignore_patterns = ignore_patterns;
    pair.delete_policy = delete_policy;
    pair.delete_guard_pct = guard_pct;
    store.upsert_pair(&pair).await.map_err(|e| e.to_string())?;
    db.close().await.map_err(|e| e.to_string())?;
    Ok(format!(
        "Created sync pair '{pair_id}' (delete policy: {}, guard: {guard_pct}%).",
        delete_policy.as_str()
    ))
}

/// Previews or executes a sync pair run with real cancellation support.
pub(crate) async fn run_sync_pair(
    pair_id: String,
    dry_run: bool,
    cancel: CancellationToken,
) -> Result<SyncRunOutcome, String> {
    let (cfg, registry, _) = load_runtime()?;
    let Some(toml_pair) = cfg.sync_pairs.iter().find(|p| p.id.as_str() == pair_id) else {
        return Err(format!("Sync pair '{pair_id}' not found."));
    };
    let db = open_metadata_db(true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pair = store
        .get_pair(&pair_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Sync pair '{pair_id}' missing from metadata DB."))?;
    if !dry_run && !pair.enabled {
        db.close().await.map_err(|e| e.to_string())?;
        return Err(format!("Sync pair '{pair_id}' is paused."));
    }
    let local = LocalFsProvider::new(
        ProviderId::new("sync-local").map_err(|e| e.to_string())?,
        "Sync Local",
        &toml_pair.local_root,
    )
    .map_err(|e| e.to_string())?;
    let remote = registry
        .get(&toml_pair.remote_account)
        .map_err(|e| e.to_string())?;
    let engine = SyncEngine::new(store);
    let report = engine
        .execute(
            &pair,
            &local,
            remote.as_ref(),
            &SyncExecuteOptions {
                dry_run,
                ..SyncExecuteOptions::default()
            },
            &cancel,
        )
        .await
        .map_err(|e| e.to_string())?;
    db.close().await.map_err(|e| e.to_string())?;
    let preview_actions: Vec<String> = if dry_run {
        report
            .plan
            .actions
            .iter()
            .take(40)
            .map(|a| format!("{a:?}"))
            .collect()
    } else {
        Vec::new()
    };
    let label = if dry_run { "Preview" } else { "Sync" };
    Ok(SyncRunOutcome {
        pair_id: pair_id.clone(),
        message: format!(
            "{label} '{pair_id}': {:?} — {} action(s), {} pushed, {} pulled, {} conflict(s), {} error(s).",
            report.state,
            report.plan.actions.len(),
            report.summary.pushed,
            report.summary.pulled,
            report.conflicts_created.len(),
            report.errors.len()
        ),
        preview_actions,
    })
}

/// Pauses or resumes a sync pair.
pub(crate) async fn set_sync_pair_enabled(
    pair_id: String,
    enabled: bool,
) -> Result<String, String> {
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    if let Some(tp) = cfg.sync_pairs.iter_mut().find(|p| p.id.as_str() == pair_id) {
        tp.enabled = enabled;
        cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
    }
    let db = open_metadata_db(true)?;
    let store = SyncStore::from_metadata_db(&db);
    let mut pair = store
        .get_pair(&pair_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Sync pair '{pair_id}' not found."))?;
    pair.enabled = enabled;
    pair.updated_at = now_epoch_ms();
    store.upsert_pair(&pair).await.map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!(
        "Sync pair '{pair_id}' is now {}.",
        if enabled { "active" } else { "paused" }
    ))
}

/// Resolves a sync conflict safely (`"keep_local"`, `"keep_remote"`, or `"keep_both"`).
pub(crate) async fn resolve_sync_conflict(
    pair_id: String,
    conflict_id: String,
    mode: String,
) -> Result<String, String> {
    let (cfg, registry, _) = load_runtime()?;
    let Some(toml_pair) = cfg.sync_pairs.iter().find(|p| p.id.as_str() == pair_id) else {
        return Err(format!("Sync pair '{pair_id}' not found."));
    };
    let db = open_metadata_db(true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pair = store
        .get_pair(&pair_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Sync pair '{pair_id}' not found."))?;
    let local = LocalFsProvider::new(
        ProviderId::new("sync-local").map_err(|e| e.to_string())?,
        "Sync Local",
        &toml_pair.local_root,
    )
    .map_err(|e| e.to_string())?;
    let remote = registry
        .get(&toml_pair.remote_account)
        .map_err(|e| e.to_string())?;
    let resolution = match mode.as_str() {
        "keep_local" => ConflictResolution::KeepLocal,
        "keep_remote" => ConflictResolution::KeepRemote,
        _ => ConflictResolution::KeepBoth,
    };
    SyncEngine::new(store)
        .resolve_conflict(
            &pair,
            &local,
            remote.as_ref(),
            &conflict_id,
            resolution,
            &SyncExecuteOptions::default(),
            &CancellationToken::new(),
        )
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!(
        "Resolved conflict '{conflict_id}' ({resolution:?})."
    ))
}

/// Deletes a sync pair definition (never deletes user files).
pub(crate) async fn delete_sync_pair(pair_id: String) -> Result<String, String> {
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    cfg.sync_pairs.retain(|p| p.id.as_str() != pair_id);
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;
    let db = open_metadata_db(true)?;
    let _ = SyncStore::from_metadata_db(&db)
        .delete_pair(&pair_id)
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!(
        "Deleted sync pair '{pair_id}'. Files were untouched."
    ))
}
