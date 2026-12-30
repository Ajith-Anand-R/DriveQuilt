//! Synchronization and backup CLI handlers backed by `drivequilt_sync`,
//! `StorageRegistry`, `SQLite` (`sync_pairs`, `sync_baselines`, `sync_runs`, `sync_conflicts`),
//! and secret-free `config.toml`.

use std::path::Path;

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, ProviderCapabilities, ProviderId};
use drivequilt_metadata::{AccountRecord, MetadataDb};
use drivequilt_storage::{
    DriveQuiltConfig, LocalFsProvider, StorageRegistry, SyncPairConfig as TomlSyncPairConfig,
    SyncPairMode,
};
use drivequilt_sync::{
    ConflictResolution, DeletePolicy, SyncEngine, SyncExecuteOptions, SyncMode, SyncPairConfig,
    SyncStore,
};
use tokio_util::sync::CancellationToken;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;
use crate::metadata_cmds::open_db;

/// Parameters for creating a new sync/backup pair.
pub(crate) struct SyncCreateParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) id: &'a str,
    pub(crate) name: Option<&'a str>,
    pub(crate) local_root: &'a Path,
    pub(crate) remote_account: &'a str,
    pub(crate) remote_root: &'a str,
    pub(crate) mode: SyncMode,
    pub(crate) delete_policy: DeletePolicy,
    pub(crate) ignore_patterns: &'a [String],
    pub(crate) delete_guard_pct: u8,
    pub(crate) json: bool,
}

fn sync_err(err: &drivequilt_sync::SyncError) -> DriveQuiltError {
    DriveQuiltError::Internal(err.to_string())
}

fn now_epoch_ms() -> i64 {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(dur.as_millis()).unwrap_or(i64::MAX)
}

async fn ensure_account_row(
    db: &MetadataDb,
    registry: &StorageRegistry,
    pid: &ProviderId,
) -> DriveQuiltResult<String> {
    let existing = db.list_accounts().await.map_err(DriveQuiltError::from)?;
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
    .map_err(DriveQuiltError::from)?;
    Ok(id)
}

pub(crate) async fn cmd_sync_create(params: &SyncCreateParams<'_>) -> DriveQuiltResult<()> {
    let pair_id = ProviderId::new(params.id)?;
    let remote_pid = ProviderId::new(params.remote_account)?;
    let canonical_local = std::fs::canonicalize(params.local_root)
        .map_err(|e| DriveQuiltError::io("sync local root", &e))?;
    if !canonical_local.is_dir() {
        return Err(DriveQuiltError::NotADirectory {
            path: canonical_local.display().to_string(),
        });
    }

    let mut cfg = DriveQuiltConfig::load_from(params.config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(params.config_path)?;
    let _ = registry.get(&remote_pid)?;

    if cfg.sync_pairs.iter().any(|p| p.id == pair_id) {
        return Err(DriveQuiltError::InvalidConfig {
            reason: format!("sync pair '{pair_id}' already exists"),
        });
    }

    let display_name = params.name.unwrap_or(params.id).to_owned();
    let toml_mode = match params.mode {
        SyncMode::OneWayBackup => SyncPairMode::OneWayBackup,
        SyncMode::Bidirectional => SyncPairMode::Bidirectional,
    };
    cfg.sync_pairs.push(TomlSyncPairConfig {
        id: pair_id.clone(),
        name: display_name.clone(),
        mode: toml_mode,
        local_root: canonical_local.clone(),
        remote_account: remote_pid.clone(),
        remote_root: params.remote_root.to_owned(),
        ignore_patterns: params.ignore_patterns.to_vec(),
        delete_guard_pct: params.delete_guard_pct,
        soft_delete: params.delete_policy != DeletePolicy::Mirror,
        enabled: true,
    });
    cfg.save_to(params.config_path)?;

    let db = open_db(params.db_override, true)?;
    let acct_id = ensure_account_row(&db, &registry, &remote_pid).await?;
    let store = SyncStore::from_metadata_db(&db);
    let mut pair = SyncPairConfig::new(
        pair_id.to_string(),
        display_name,
        params.mode,
        "",
        acct_id,
        params.remote_root.trim().trim_matches('/'),
    );
    pair.ignore_patterns = params.ignore_patterns.to_vec();
    pair.delete_policy = params.delete_policy;
    pair.delete_guard_pct = params.delete_guard_pct;
    store.upsert_pair(&pair).await.map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if params.json {
        write_json(&pair)
    } else {
        write_stdout(&format!(
            "Created sync pair '{}' ({}) -> {}:/{} (delete_policy={})",
            pair.id,
            pair.mode,
            remote_pid,
            pair.remote_root,
            pair.delete_policy.as_str()
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_list(
    config_path: &Path,
    db_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pairs = store.list_pairs().await.map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    let cfg = DriveQuiltConfig::load_from(config_path)?;
    if json {
        return write_json(&pairs);
    }
    if pairs.is_empty() {
        write_stdout(
            "No sync pairs configured. Use `drivequilt sync create <id> <local_dir> <remote_provider>`.",
        );
        return Ok(());
    }
    for p in pairs {
        let local_desc = cfg
            .sync_pairs
            .iter()
            .find(|c| c.id.as_str() == p.id)
            .map_or_else(|| "?".to_owned(), |c| c.local_root.display().to_string());
        write_stdout(&format!(
            "{} ({}) — mode={} enabled={} delete={} local={} remote=/{}",
            p.id,
            p.name,
            p.mode,
            p.enabled,
            p.delete_policy.as_str(),
            local_desc,
            p.remote_root
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_sync_run(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    dry_run: bool,
    allow_large_delete: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(toml_pair) = cfg.sync_pairs.iter().find(|p| p.id.as_str() == pair_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        });
    };

    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pair = store
        .get_pair(pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}' in metadata DB"),
        })?;
    if !dry_run && !pair.enabled {
        let _ = db.close().await;
        return Err(DriveQuiltError::InvalidConfig {
            reason: format!("sync pair '{pair_id}' is paused; resume it before running"),
        });
    }

    let local = LocalFsProvider::new(
        ProviderId::new("sync-local")?,
        "Sync Local",
        &toml_pair.local_root,
    )?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let engine = SyncEngine::new(store);
    let opts = SyncExecuteOptions {
        dry_run,
        allow_large_delete,
        ..SyncExecuteOptions::default()
    };
    let report = engine
        .execute(
            &pair,
            &local,
            remote.as_ref(),
            &opts,
            &CancellationToken::new(),
        )
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&report)
    } else {
        let label = if dry_run { "Preview" } else { "Sync" };
        write_stdout(&format!(
            "{label} '{}' finished: state={:?} actions={} pushed={} pulled={} conflicts={} errors={}",
            pair_id,
            report.state,
            report.plan.actions.len(),
            report.summary.pushed,
            report.summary.pulled,
            report.conflicts_created.len(),
            report.errors.len()
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_set_enabled(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    enabled: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    if let Some(tp) = cfg.sync_pairs.iter_mut().find(|p| p.id.as_str() == pair_id) {
        tp.enabled = enabled;
        cfg.save_to(config_path)?;
    }

    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let mut pair = store
        .get_pair(pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        })?;
    pair.enabled = enabled;
    pair.updated_at = now_epoch_ms();
    store.upsert_pair(&pair).await.map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&serde_json::json!({ "pair_id": pair_id, "enabled": enabled }))
    } else {
        write_stdout(&format!(
            "Sync pair '{pair_id}' is now {}.",
            if enabled { "enabled" } else { "paused" }
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_history(
    db_override: Option<&Path>,
    pair_id: &str,
    limit: usize,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let runs = store
        .list_runs(pair_id, limit)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&runs);
    }
    if runs.is_empty() {
        write_stdout(&format!("No sync runs recorded yet for '{pair_id}'."));
        return Ok(());
    }
    for r in runs {
        write_stdout(&format!(
            "{} state={:?} pushed={} pulled={} conflicts={} guard={}",
            r.id, r.state, r.pushed_count, r.pulled_count, r.conflict_count, r.guard_triggered
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_sync_conflicts(
    db_override: Option<&Path>,
    pair_id: &str,
    all: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let conflicts = store
        .list_conflicts(pair_id, !all)
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&conflicts);
    }
    if conflicts.is_empty() {
        write_stdout(&format!("No conflicts found for '{pair_id}'."));
        return Ok(());
    }
    for c in conflicts {
        write_stdout(&format!(
            "{} path={} kind={:?} resolved={}",
            c.id,
            c.rel_path,
            c.conflict_kind,
            c.resolution.is_some()
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_sync_resolve(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    conflict_id: &str,
    resolution: ConflictResolution,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(toml_pair) = cfg.sync_pairs.iter().find(|p| p.id.as_str() == pair_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        });
    };
    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let pair = store
        .get_pair(pair_id)
        .await
        .map_err(|e| sync_err(&e))?
        .ok_or_else(|| DriveQuiltError::NotFound {
            path: format!("sync pair '{pair_id}'"),
        })?;
    let local = LocalFsProvider::new(
        ProviderId::new("sync-local")?,
        "Sync Local",
        &toml_pair.local_root,
    )?;
    let remote = registry.get(&toml_pair.remote_account)?;
    let engine = SyncEngine::new(store);
    let resolved = engine
        .resolve_conflict(
            &pair,
            &local,
            remote.as_ref(),
            conflict_id,
            resolution,
            &SyncExecuteOptions::default(),
            &CancellationToken::new(),
        )
        .await
        .map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        write_json(&resolved)
    } else {
        write_stdout(&format!(
            "Resolved conflict '{}' for '{}' using {:?}.",
            conflict_id, resolved.rel_path, resolution
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_sync_delete(
    config_path: &Path,
    db_override: Option<&Path>,
    pair_id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    cfg.sync_pairs.retain(|p| p.id.as_str() != pair_id);
    cfg.save_to(config_path)?;
    let db = open_db(db_override, true)?;
    let store = SyncStore::from_metadata_db(&db);
    let _ = store.delete_pair(pair_id).await.map_err(|e| sync_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        write_json(&serde_json::json!({ "deleted_pair": pair_id, "files_deleted": false }))
    } else {
        write_stdout(&format!(
            "Deleted sync pair '{pair_id}'. Files on both local and remote storage were untouched."
        ));
        Ok(())
    }
}
