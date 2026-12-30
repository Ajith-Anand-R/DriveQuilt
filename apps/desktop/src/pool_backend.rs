//! Async backend bridge for Intelligent Storage Pooling (`drivequilt_pool`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::str::FromStr;

use drivequilt_core::{
    EntryKind, OverwritePolicy, PoolMode, ProviderHealth, ProviderId, ProviderPath, QuotaInfo,
    QuotaStatus, TransferOptions, VirtualPath,
};
use drivequilt_metadata::{AccountRecord, EntryRecord, MetadataDb};
use drivequilt_pool::{
    AccountSnapshot, FilePlacementRequest, PlacementPolicy, PoolCapacitySummary, PoolMemberRecord,
    PoolRecord, PoolSpec, StorageRouter, delete_pool, list_replica_health_for_path,
    remove_pool_member, upsert_pool, upsert_pool_member,
};
use drivequilt_storage::{
    DriveQuiltConfig, PoolConfig, PoolMemberConfig, StorageRegistry, TransferEndpoint,
    default_config_path, download_to_local_file, upload_local_file,
};
use tokio_util::sync::CancellationToken;

use crate::backend::{load_runtime, open_metadata_db};
use crate::format::now_epoch_ms;

/// View model for a single pool member account.
#[derive(Debug, Clone)]
pub(crate) struct PoolMemberView {
    /// Provider slug.
    pub(crate) account: String,
    /// Priority weight (higher wins ties).
    pub(crate) priority: i32,
    /// Safety reserve in bytes.
    pub(crate) safety_reserve_bytes: u64,
    /// Whether the provider is currently online.
    pub(crate) is_online: bool,
    /// Human-readable health string.
    pub(crate) health: String,
    /// Effective free bytes after safety reserve.
    pub(crate) effective_free_bytes: Option<u64>,
    /// Reported total bytes.
    pub(crate) total_bytes: Option<u64>,
    /// Shared quota group ID if deduplicated.
    pub(crate) shared_quota_group: Option<String>,
}

/// View model for a configured storage pool.
#[derive(Debug, Clone)]
pub(crate) struct PoolView {
    /// Pool slug ID.
    pub(crate) id: String,
    /// Human-readable pool name.
    pub(crate) name: String,
    /// Operating mode label.
    pub(crate) mode: String,
    /// Placement policy string (`mfs`, `epmfs`, `lfs`, `ff`, etc.).
    pub(crate) policy: String,
    /// Deduplicated capacity across members.
    pub(crate) capacity: PoolCapacitySummary,
    /// Count of online members.
    pub(crate) online_members: usize,
    /// Detailed member rows.
    pub(crate) members: Vec<PoolMemberView>,
}

/// View model for a file or directory inside a merged pool namespace.
#[derive(Debug, Clone)]
pub(crate) struct PooledFileView {
    /// Pool-relative logical path starting with `/`.
    pub(crate) pool_path: String,
    /// True if directory.
    pub(crate) is_dir: bool,
    /// File size in bytes when known.
    pub(crate) size_bytes: Option<u64>,
    /// Provider slug(s) holding this entry.
    pub(crate) providers: Vec<String>,
    /// True if discovered via offline SQLite cache.
    pub(crate) from_offline_cache: bool,
}

fn shared_group(cfg: &DriveQuiltConfig, pid: &ProviderId) -> Option<String> {
    cfg.gdrive_providers
        .iter()
        .find(|g| &g.id == pid)
        .and_then(|g| g.remote_permission_id.clone())
        .filter(|s| !s.trim().is_empty())
}

fn unknown_quota() -> QuotaInfo {
    QuotaInfo {
        total_bytes: None,
        used_bytes: None,
        available_bytes: None,
        is_shared: false,
        status: QuotaStatus::Unknown,
        retrieved_at: None,
    }
}

async fn collect_snapshots(
    cfg: &DriveQuiltConfig,
    registry: &StorageRegistry,
    pool_cfg: &PoolConfig,
) -> BTreeMap<ProviderId, AccountSnapshot> {
    let mut out = BTreeMap::new();
    for m in &pool_cfg.members {
        let Ok(provider) = registry.get(&m.account) else {
            out.insert(
                m.account.clone(),
                AccountSnapshot {
                    health: ProviderHealth::Offline {
                        reason: "provider unavailable".to_owned(),
                    },
                    writable: false,
                    quota: unknown_quota(),
                    shared_quota_group: shared_group(cfg, &m.account),
                    existing_paths: BTreeSet::new(),
                    cooldown_until_ms: None,
                },
            );
            continue;
        };
        let health = provider.health().await;
        let quota = provider.quota().await.unwrap_or_else(|_| unknown_quota());
        let writable = provider.capabilities().write;
        out.insert(
            m.account.clone(),
            AccountSnapshot {
                health,
                writable,
                quota,
                shared_quota_group: shared_group(cfg, &m.account),
                existing_paths: BTreeSet::new(),
                cooldown_until_ms: None,
            },
        );
    }
    out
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
            drivequilt_core::ProviderCapabilities::default(),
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

async fn sync_pool_to_db(
    db: &MetadataDb,
    registry: &StorageRegistry,
    pool_cfg: &PoolConfig,
) -> Result<(), String> {
    let policy = PlacementPolicy::from_str(&pool_cfg.policy).map_err(|e| e.to_string())?;
    let now = now_epoch_ms();
    upsert_pool(
        db,
        PoolRecord {
            id: pool_cfg.id.to_string(),
            name: pool_cfg.name.clone(),
            mode: pool_cfg.mode,
            policy,
            min_replicas: pool_cfg.min_replicas.max(1),
            distinct_failure_domains: pool_cfg.distinct_failure_domains,
            created_at: now,
            updated_at: now,
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    for m in &pool_cfg.members {
        let acct_id = ensure_account_row(db, registry, &m.account).await?;
        upsert_pool_member(
            db,
            PoolMemberRecord {
                pool_id: pool_cfg.id.to_string(),
                account_id: acct_id,
                priority: m.priority,
                safety_reserve_bytes: m.safety_reserve_bytes,
                failure_domain: m.failure_domain.clone(),
                residency_tags: m.residency_tags.clone(),
                max_file_size_bytes: m.max_file_size_bytes,
                enabled: m.enabled,
                added_at: now,
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Loads all configured storage pools with live member health and deduplicated capacity.
pub(crate) async fn load_pools() -> Result<Vec<PoolView>, String> {
    let (cfg, registry, _) = load_runtime()?;
    let mut views = Vec::new();
    for p in &cfg.pools {
        let spec = PoolSpec::try_from(p.clone()).map_err(|e| e.to_string())?;
        let router = StorageRouter::new(spec);
        let snaps = collect_snapshots(&cfg, &registry, p).await;
        let capacity = router.deduplicated_capacity(&snaps);
        let mut online_members = 0usize;
        let mut members = Vec::new();
        for m in &p.members {
            let snap = snaps.get(&m.account);
            let is_online = snap.is_some_and(|s| matches!(s.health, ProviderHealth::Online));
            if is_online {
                online_members += 1;
            }
            let eff = snap.and_then(|s| match s.quota.status {
                QuotaStatus::Available => s
                    .quota
                    .available_bytes
                    .map(|a| a.saturating_sub(m.safety_reserve_bytes)),
                QuotaStatus::Unlimited | QuotaStatus::Unknown => None,
            });
            members.push(PoolMemberView {
                account: m.account.to_string(),
                priority: m.priority,
                safety_reserve_bytes: m.safety_reserve_bytes,
                is_online,
                health: snap.map_or_else(
                    || "Offline".to_owned(),
                    |s| match &s.health {
                        ProviderHealth::Online => "Online".to_owned(),
                        ProviderHealth::NeedsReauth => "Needs Sign In".to_owned(),
                        ProviderHealth::Degraded { .. } => "Degraded".to_owned(),
                        ProviderHealth::Offline { .. } | ProviderHealth::Unavailable { .. } => {
                            "Offline".to_owned()
                        }
                    },
                ),
                effective_free_bytes: eff,
                total_bytes: snap.and_then(|s| s.quota.total_bytes),
                shared_quota_group: snap.and_then(|s| s.shared_quota_group.clone()),
            });
        }
        views.push(PoolView {
            id: p.id.to_string(),
            name: p.name.clone(),
            mode: match p.mode {
                PoolMode::Namespace => "namespace",
                PoolMode::IntelligentPool => "intelligent_pool",
                PoolMode::Protection => "protection",
            }
            .to_owned(),
            policy: p.policy.clone(),
            capacity,
            online_members,
            members,
        });
    }
    Ok(views)
}

/// Creates a new storage pool and persists it to both `config.toml` and `SQLite`.
pub(crate) async fn create_pool(
    id: String,
    name: String,
    policy: String,
    member_ids: Vec<String>,
    reserve_mib: u64,
    priority: i32,
) -> Result<String, String> {
    let pid = ProviderId::new(id.trim()).map_err(|e| e.to_string())?;
    let parsed_policy = PlacementPolicy::from_str(policy.trim()).map_err(|e| e.to_string())?;
    if member_ids.is_empty() {
        return Err("Select at least one connected storage account for the pool.".to_owned());
    }
    let reserve_bytes = reserve_mib.saturating_mul(1024 * 1024);
    let mut members = Vec::new();
    for raw in member_ids {
        let mid = ProviderId::new(raw.trim()).map_err(|e| e.to_string())?;
        members.push(PoolMemberConfig {
            account: mid,
            priority,
            safety_reserve_bytes: reserve_bytes,
            failure_domain: None,
            residency_tags: Vec::new(),
            max_file_size_bytes: None,
            enabled: true,
        });
    }
    let pool_cfg = PoolConfig {
        id: pid.clone(),
        name: if name.trim().is_empty() {
            pid.to_string()
        } else {
            name.trim().to_owned()
        },
        mode: PoolMode::IntelligentPool,
        policy: parsed_policy.as_str().to_owned(),
        min_replicas: 1,
        distinct_failure_domains: true,
        members,
    };

    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    cfg.add_pool(pool_cfg.clone()).map_err(|e| e.to_string())?;
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    let (_, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    sync_pool_to_db(&db, &registry, &pool_cfg).await?;
    let _ = db.close().await;
    Ok(format!(
        "Created pool '{}' with {} member(s) and policy '{}'.",
        pool_cfg.name,
        pool_cfg.members.len(),
        pool_cfg.policy
    ))
}

/// Safely removes a member provider from a pool without deleting any files.
pub(crate) async fn remove_member_safe(
    pool_id: String,
    account_id: String,
) -> Result<String, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let aid = ProviderId::new(&account_id).map_err(|e| e.to_string())?;
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let Some(pool) = cfg.pools.iter_mut().find(|p| p.id == pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    pool.members.retain(|m| m.account != aid);
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    let db = open_metadata_db(true)?;
    let accounts = db.list_accounts().await.map_err(|e| e.to_string())?;
    if let Some(acct) = accounts.into_iter().find(|a| a.label == aid.as_str()) {
        let _ = remove_pool_member(&db, pool_id.clone(), acct.id)
            .await
            .map_err(|e| e.to_string())?;
    }
    let _ = db.close().await;
    Ok(format!(
        "Removed '{account_id}' from pool '{pool_id}'. Existing files were untouched."
    ))
}

/// Deletes a pool definition without deleting any user files.
pub(crate) async fn delete_pool_safe(pool_id: String) -> Result<String, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    cfg.pools.retain(|p| p.id != pid);
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    let db = open_metadata_db(true)?;
    let _ = delete_pool(&db, pool_id.clone())
        .await
        .map_err(|e| e.to_string())?;
    let _ = db.close().await;
    Ok(format!(
        "Deleted pool '{pool_id}'. Member files were untouched."
    ))
}

/// Lists merged contents inside a storage pool, falling back to offline SQLite cache.
pub(crate) async fn list_pooled_files(
    pool_id: String,
    pool_path: String,
) -> Result<Vec<PooledFileView>, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let trimmed = pool_path.trim().trim_matches('/');
    let rel = if trimmed.is_empty() {
        ProviderPath::root()
    } else {
        ProviderPath::parse(trimmed).map_err(|e| e.to_string())?
    };
    let parent_key = if rel.is_root() {
        "/".to_owned()
    } else {
        format!("/{}", rel.as_str().trim_matches('/'))
    };

    let (cfg, registry, _) = load_runtime()?;
    let Some(pool_cfg) = cfg.find_pool(&pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    let db = open_metadata_db(false).ok();
    let mut merged: BTreeMap<String, PooledFileView> = BTreeMap::new();

    for m in &pool_cfg.members {
        let mut live_ok = false;
        if let Ok(provider) = registry.get(&m.account)
            && let Ok(listed) = provider.list(&rel).await
        {
            live_ok = true;
            for entry in listed {
                let p_path = format!("/{}", entry.path.as_str().trim_matches('/'));
                merged
                    .entry(p_path.clone())
                    .and_modify(|it| {
                        if !it.providers.iter().any(|x| x == m.account.as_str()) {
                            it.providers.push(m.account.to_string());
                        }
                        it.from_offline_cache = false;
                    })
                    .or_insert_with(|| PooledFileView {
                        pool_path: p_path,
                        is_dir: entry.kind == EntryKind::Directory,
                        size_bytes: entry.size_bytes,
                        providers: vec![m.account.to_string()],
                        from_offline_cache: false,
                    });
            }
        }
        if !live_ok
            && let Some(ref db_ref) = db
            && let Ok(cached) = db_ref
                .list_children_offline(m.account.to_string(), parent_key.clone(), false, 500, 0)
                .await
        {
            for row in cached {
                merged
                    .entry(row.logical_path.clone())
                    .and_modify(|it| {
                        if !it.providers.iter().any(|x| x == m.account.as_str()) {
                            it.providers.push(m.account.to_string());
                        }
                    })
                    .or_insert_with(|| PooledFileView {
                        pool_path: row.logical_path,
                        is_dir: row.entry_kind == "dir",
                        size_bytes: row.size_bytes,
                        providers: vec![m.account.to_string()],
                        from_offline_cache: true,
                    });
            }
        }
    }
    if let Some(db_ref) = db {
        let _ = db_ref.close().await;
    }
    Ok(merged.into_values().collect())
}

/// Downloads a pooled file from the first online provider holding it.
pub(crate) async fn download_from_pool(
    pool_id: String,
    pool_path: String,
    local_dst: PathBuf,
) -> Result<String, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let rel = ProviderPath::parse(pool_path.trim().trim_matches('/')).map_err(|e| e.to_string())?;
    let (cfg, registry, _) = load_runtime()?;
    let Some(pool_cfg) = cfg.find_pool(&pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    for m in &pool_cfg.members {
        let Ok(provider) = registry.get(&m.account) else {
            continue;
        };
        if !provider.exists(&rel).await.unwrap_or(false) {
            continue;
        }
        let vp = VirtualPath::from_parts(&m.account, &rel);
        let summary = download_to_local_file(
            TransferEndpoint {
                provider: provider.as_ref(),
                path: &rel,
                label: &vp,
            },
            &local_dst,
            &TransferOptions::default(),
            &CancellationToken::new(),
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
        return Ok(format!(
            "Downloaded {} bytes from '{}' → {}",
            summary.bytes_transferred,
            m.account,
            local_dst.display()
        ));
    }
    Err(format!(
        "No online member in pool '{pool_id}' currently has '{pool_path}'."
    ))
}

/// Locates which provider(s) hold a pooled file (live + offline SQLite cache).
pub(crate) async fn locate_in_pool(pool_id: String, pool_path: String) -> Result<String, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let rel = ProviderPath::parse(pool_path.trim().trim_matches('/')).map_err(|e| e.to_string())?;
    let logical = format!("/{}", rel.as_str().trim_matches('/'));
    let (cfg, registry, _) = load_runtime()?;
    let Some(pool_cfg) = cfg.find_pool(&pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    let mut live = Vec::new();
    for m in &pool_cfg.members {
        if let Ok(provider) = registry.get(&m.account)
            && provider.exists(&rel).await.unwrap_or(false)
        {
            live.push(m.account.to_string());
        }
    }
    let mut cached = Vec::new();
    if let Ok(db) = open_metadata_db(false) {
        if let Ok(recs) = list_replica_health_for_path(&db, pool_id.clone(), logical.clone()).await
        {
            for r in recs {
                cached.push(format!("{}({})", r.account_id, r.status.as_str()));
            }
        }
        let _ = db.close().await;
    }
    Ok(format!(
        "'{logical}' in pool '{pool_id}' — live: [{}]{}",
        if live.is_empty() {
            "none".to_owned()
        } else {
            live.join(", ")
        },
        if cached.is_empty() {
            String::new()
        } else {
            format!(" · replicas: [{}]", cached.join(", "))
        }
    ))
}

/// Runs the read-only 3-stage `BLAKE3` duplicate scan across all indexed providers.
pub(crate) async fn scan_duplicates() -> Result<drivequilt_pool::DuplicateReport, String> {
    let (_cfg, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    let report = drivequilt_pool::find_duplicates(&db, &registry, &CancellationToken::new())
        .await
        .map_err(|e| e.to_string())?;
    db.close().await.map_err(|e| e.to_string())?;
    Ok(report)
}

/// Adds or updates a member account inside an existing pool without touching files.
/// Adds or updates a member account inside an existing pool without touching files.
pub(crate) async fn add_or_update_member(
    pool_id: String,
    account_id: String,
    priority: i32,
    reserve_mib: u64,
) -> Result<String, String> {
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let aid = ProviderId::new(&account_id).map_err(|e| e.to_string())?;
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let Some(pool) = cfg.pools.iter_mut().find(|p| p.id == pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    let member_cfg = PoolMemberConfig {
        account: aid.clone(),
        priority,
        safety_reserve_bytes: reserve_mib.saturating_mul(1024 * 1024),
        failure_domain: None,
        residency_tags: Vec::new(),
        max_file_size_bytes: None,
        enabled: true,
    };
    if let Some(existing) = pool.members.iter_mut().find(|m| m.account == aid) {
        *existing = member_cfg;
    } else {
        pool.members.push(member_cfg);
    }
    let updated = pool.clone();
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    let (_, registry, _) = load_runtime()?;
    let db = open_metadata_db(true)?;
    sync_pool_to_db(&db, &registry, &updated).await?;
    db.close().await.map_err(|e| e.to_string())?;
    Ok(format!(
        "Updated '{account_id}' in pool '{pool_id}' (priority={priority}, reserve={reserve_mib} MiB)."
    ))
}

/// Uploads a local file into a specific subdirectory path inside a pool.
pub(crate) async fn upload_to_pool_dir(
    pool_id: String,
    pool_dir: String,
    local_src: PathBuf,
) -> Result<String, String> {
    let file_name = local_src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Selected file has an invalid filename.".to_owned())?
        .to_owned();
    let trimmed_dir = pool_dir.trim().trim_matches('/');
    let rel_str = if trimmed_dir.is_empty() {
        file_name.clone()
    } else {
        format!("{trimmed_dir}/{file_name}")
    };
    let meta = tokio::fs::metadata(&local_src)
        .await
        .map_err(|e| format!("Failed to read source file: {e}"))?;
    let pid = ProviderId::new(&pool_id).map_err(|e| e.to_string())?;
    let rel = ProviderPath::parse(&rel_str).map_err(|e| e.to_string())?;

    let (cfg, registry, _) = load_runtime()?;
    let Some(pool_cfg) = cfg.find_pool(&pid) else {
        return Err(format!("Pool '{pool_id}' not found."));
    };
    let spec = PoolSpec::try_from(pool_cfg.clone()).map_err(|e| e.to_string())?;
    let router = StorageRouter::new(spec);
    let snaps = collect_snapshots(&cfg, &registry, pool_cfg).await;
    let parent_key = if trimmed_dir.is_empty() {
        "/".to_owned()
    } else {
        format!("/{trimmed_dir}")
    };
    let req = FilePlacementRequest {
        name: file_name.clone(),
        parent_path: Some(parent_key.clone()),
        size_bytes: Some(meta.len()),
        ..FilePlacementRequest::default()
    };
    let decision = router.route(&req, &snaps).map_err(|e| e.to_string())?;
    let dst = registry
        .get(&decision.chosen_account)
        .map_err(|e| e.to_string())?;
    let dst_vp = VirtualPath::from_parts(&decision.chosen_account, &rel);
    let summary = upload_local_file(
        &local_src,
        TransferEndpoint {
            provider: dst.as_ref(),
            path: &rel,
            label: &dst_vp,
        },
        &TransferOptions {
            overwrite: OverwritePolicy::Fail,
            ..TransferOptions::default()
        },
        &CancellationToken::new(),
        None,
    )
    .await
    .map_err(|e| e.to_string())?;

    let db = open_metadata_db(true)?;
    sync_pool_to_db(&db, &registry, pool_cfg).await?;
    let acct_id = ensure_account_row(&db, &registry, &decision.chosen_account).await?;
    let now = now_epoch_ms();
    db.upsert_entries_batch(vec![EntryRecord {
        id: 0,
        account_id: acct_id,
        native_id: None,
        parent_key,
        name: file_name.clone(),
        name_folded: file_name.to_lowercase(),
        logical_path: format!("/{rel_str}"),
        entry_kind: "file".to_owned(),
        size_bytes: Some(summary.bytes_transferred),
        mime_type: None,
        extension: EntryRecord::extract_extension(&file_name),
        modified_at: Some(now),
        checksum_kind: summary.checksum.as_ref().map(|_| "blake3".to_owned()),
        checksum_value: summary.checksum.as_ref().map(|c| c.value.clone()),
        is_trashed: false,
        is_shared: false,
        indexed_at: now,
    }])
    .await
    .map_err(|e| e.to_string())?;
    db.close().await.map_err(|e| e.to_string())?;

    Ok(format!(
        "Uploaded '/{rel_str}' into pool '{pool_id}' → {} ({})",
        decision.chosen_account, decision.reason
    ))
}
