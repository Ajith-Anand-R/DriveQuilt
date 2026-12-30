//! Storage pooling CLI handlers backed by `drivequilt_pool`, `StorageRegistry`,
//! `SQLite` metadata (`pools`, `pool_members`, `replica_health`), and `config.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, EntryKind, FailureDomain, OverwritePolicy, PoolMode,
    ProviderHealth, ProviderId, ProviderPath, QuotaInfo, QuotaStatus, TransferOptions, VirtualPath,
};
use drivequilt_metadata::{AccountRecord, EntryRecord, MetadataDb};
use drivequilt_pool::{
    AccountSnapshot, FilePlacementRequest, PlacementPolicy, PoolCapacitySummary, PoolMemberRecord,
    PoolRecord, PoolSpec, StorageRouter, delete_pool, list_replica_health_for_path,
    remove_pool_member, upsert_pool, upsert_pool_member,
};
use drivequilt_storage::{
    DriveQuiltConfig, PoolConfig, PoolMemberConfig, StorageRegistry, TransferEndpoint,
    download_to_local_file, upload_local_file,
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;
use crate::metadata_cmds::open_db;

/// Parameters for creating a new storage pool.
pub(crate) struct PoolCreateParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) id: &'a str,
    pub(crate) name: Option<&'a str>,
    pub(crate) mode: PoolMode,
    pub(crate) policy: &'a str,
    pub(crate) min_replicas: u32,
    pub(crate) distinct_failure_domains: bool,
    pub(crate) members: &'a [String],
    pub(crate) reserve_bytes: u64,
    pub(crate) json: bool,
}

/// Parameters for adding/updating a pool member.
pub(crate) struct PoolAddMemberParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) pool_id: &'a str,
    pub(crate) account_id: &'a str,
    pub(crate) priority: i32,
    pub(crate) reserve_bytes: u64,
    pub(crate) failure_domain: Option<&'a str>,
    pub(crate) tags: &'a [String],
    pub(crate) max_file_size_bytes: Option<u64>,
    pub(crate) json: bool,
}

/// Parameters for uploading a local file directly into a pool.
pub(crate) struct PoolPutParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) db_override: Option<&'a Path>,
    pub(crate) pool_id: &'a str,
    pub(crate) local_src: &'a Path,
    pub(crate) pool_path: &'a str,
    pub(crate) required_tags: &'a [String],
    pub(crate) overwrite: OverwritePolicy,
    pub(crate) buffer_size: usize,
    pub(crate) verify_blake3: bool,
    pub(crate) json: bool,
}

#[derive(Serialize)]
struct PoolSummaryItem {
    id: String,
    name: String,
    mode: String,
    policy: String,
    min_replicas: u32,
    member_count: usize,
    capacity: PoolCapacitySummary,
}

#[derive(Serialize)]
struct PoolMemberHealthItem {
    account: String,
    priority: i32,
    safety_reserve_bytes: u64,
    failure_domain: Option<String>,
    residency_tags: Vec<String>,
    enabled: bool,
    health: String,
    is_online: bool,
    quota_status: String,
    total_bytes: Option<u64>,
    available_bytes: Option<u64>,
    effective_free_bytes: Option<u64>,
    shared_quota_group: Option<String>,
}

#[derive(Serialize)]
struct PoolHealthReport {
    id: String,
    name: String,
    mode: String,
    policy: String,
    online_members: usize,
    total_members: usize,
    capacity: PoolCapacitySummary,
    members: Vec<PoolMemberHealthItem>,
}

#[derive(Serialize)]
struct PooledEntryItem {
    name: String,
    pool_path: String,
    kind: String,
    size_bytes: Option<u64>,
    providers: Vec<String>,
    from_offline_cache: bool,
}

#[derive(Serialize)]
struct PoolLocateReport {
    pool_id: String,
    pool_path: String,
    live_locations: Vec<String>,
    offline_cached_locations: Vec<String>,
    replica_records: Vec<String>,
}

#[derive(Serialize)]
struct PoolPutReport {
    pool_id: String,
    pool_path: String,
    chosen_account: String,
    virtual_path: String,
    reason: String,
    bytes_transferred: u64,
    checksum_blake3: Option<String>,
    rejected_candidates: Vec<drivequilt_core::RoutingRejection>,
}

fn now_epoch_ms() -> i64 {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(dur.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn pool_err(err: &drivequilt_pool::PoolError) -> DriveQuiltError {
    DriveQuiltError::Internal(err.to_string())
}

fn normalize_pool_path(raw: &str) -> DriveQuiltResult<ProviderPath> {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(ProviderPath::root());
    }
    ProviderPath::parse(trimmed)
}

fn shared_quota_group_for(cfg: &DriveQuiltConfig, pid: &ProviderId) -> Option<String> {
    cfg.gdrive_providers
        .iter()
        .find(|g| &g.id == pid)
        .and_then(|g| g.remote_permission_id.clone())
        .filter(|s| !s.trim().is_empty())
}

async fn ensure_account_row(
    db: &MetadataDb,
    registry: &StorageRegistry,
    pid: &ProviderId,
    snap: Option<&AccountSnapshot>,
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
            drivequilt_core::ProviderCapabilities::default(),
        )
    };
    let (health_state, quota_total, quota_used, quota_shared) = if let Some(s) = snap {
        (
            AccountRecord::health_label(&s.health).to_owned(),
            s.quota.total_bytes,
            s.quota.used_bytes,
            s.quota.is_shared,
        )
    } else {
        ("offline".to_owned(), None, None, false)
    };
    db.upsert_account(AccountRecord {
        id: id.clone(),
        provider_kind: kind,
        label: pid.to_string(),
        display_name,
        root_locator: location,
        volume_uuid: None,
        capabilities: caps,
        quota_total,
        quota_used,
        quota_shared,
        health_state,
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: now_epoch_ms(),
    })
    .await
    .map_err(DriveQuiltError::from)?;
    Ok(id)
}

async fn sync_pool_to_db(
    db: &MetadataDb,
    registry: &StorageRegistry,
    pool_cfg: &PoolConfig,
) -> DriveQuiltResult<()> {
    let policy = PlacementPolicy::from_str(&pool_cfg.policy).map_err(|e| pool_err(&e))?;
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
    .map_err(|e| pool_err(&e))?;

    for member in &pool_cfg.members {
        let acct_id = ensure_account_row(db, registry, &member.account, None).await?;
        upsert_pool_member(
            db,
            PoolMemberRecord {
                pool_id: pool_cfg.id.to_string(),
                account_id: acct_id,
                priority: member.priority,
                safety_reserve_bytes: member.safety_reserve_bytes,
                failure_domain: member.failure_domain.clone(),
                residency_tags: member.residency_tags.clone(),
                max_file_size_bytes: member.max_file_size_bytes,
                enabled: member.enabled,
                added_at: now,
            },
        )
        .await
        .map_err(|e| pool_err(&e))?;
    }
    Ok(())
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
                        reason: "provider unavailable or not registered".to_owned(),
                    },
                    writable: false,
                    quota: unknown_quota(),
                    shared_quota_group: shared_quota_group_for(cfg, &m.account),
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
                shared_quota_group: shared_quota_group_for(cfg, &m.account),
                existing_paths: BTreeSet::new(),
                cooldown_until_ms: None,
            },
        );
    }
    out
}

pub(crate) async fn cmd_pool_list(
    config_path: &Path,
    _db_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let (cfg, registry, _unavail) = load_ctx(config_path)?;
    let mut items = Vec::new();
    for p in &cfg.pools {
        let spec = PoolSpec::try_from(p.clone()).map_err(|e| pool_err(&e))?;
        let router = StorageRouter::new(spec);
        let snaps = collect_snapshots(&cfg, &registry, p).await;
        let capacity = router.deduplicated_capacity(&snaps);
        items.push(PoolSummaryItem {
            id: p.id.to_string(),
            name: p.name.clone(),
            mode: format!("{:?}", p.mode).to_lowercase(),
            policy: p.policy.clone(),
            min_replicas: p.min_replicas,
            member_count: p.members.len(),
            capacity,
        });
    }
    if json {
        return write_json(&items);
    }
    if items.is_empty() {
        write_stdout(
            "No storage pools configured. Use `drivequilt pool create <id> --members a,b,c`.",
        );
        return Ok(());
    }
    for item in items {
        write_stdout(&format!(
            "{} ({}) — mode={} policy={} members={} free={} B / total={} B",
            item.id,
            item.name,
            item.mode,
            item.policy,
            item.member_count,
            item.capacity.total_effective_free_bytes,
            item.capacity.total_bytes
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_pool_create(params: &PoolCreateParams<'_>) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(params.id)?;
    let policy = PlacementPolicy::from_str(params.policy).map_err(|e| pool_err(&e))?;
    let mut cfg = DriveQuiltConfig::load_from(params.config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(params.config_path)?;

    let mut members = Vec::new();
    for raw in params.members {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let member_id = ProviderId::new(trimmed)?;
        members.push(PoolMemberConfig {
            account: member_id,
            priority: 0,
            safety_reserve_bytes: params.reserve_bytes,
            failure_domain: None,
            residency_tags: Vec::new(),
            max_file_size_bytes: None,
            enabled: true,
        });
    }

    let pool_cfg = PoolConfig {
        id: pid.clone(),
        name: params.name.unwrap_or(params.id).to_owned(),
        mode: params.mode,
        policy: policy.as_str().to_owned(),
        min_replicas: params.min_replicas.max(1),
        distinct_failure_domains: params.distinct_failure_domains,
        members,
    };
    cfg.add_pool(pool_cfg.clone())?;
    cfg.save_to(params.config_path)?;

    let db = open_db(params.db_override, true)?;
    sync_pool_to_db(&db, &registry, &pool_cfg).await?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if params.json {
        write_json(&pool_cfg)
    } else {
        write_stdout(&format!(
            "Created storage pool '{}' ({}) with policy '{}' and {} member(s).",
            pool_cfg.id,
            pool_cfg.name,
            pool_cfg.policy,
            pool_cfg.members.len()
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_pool_add_member(params: &PoolAddMemberParams<'_>) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(params.pool_id)?;
    let account_id = ProviderId::new(params.account_id)?;
    let fd = params
        .failure_domain
        .filter(|s| !s.trim().is_empty())
        .map(FailureDomain::new)
        .transpose()?;

    let mut cfg = DriveQuiltConfig::load_from(params.config_path)?;
    let (_old_cfg, registry, _unavail) = load_ctx(params.config_path)?;
    let Some(pool) = cfg.pools.iter_mut().find(|p| p.id == pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let member_cfg = PoolMemberConfig {
        account: account_id.clone(),
        priority: params.priority,
        safety_reserve_bytes: params.reserve_bytes,
        failure_domain: fd,
        residency_tags: params.tags.to_vec(),
        max_file_size_bytes: params.max_file_size_bytes,
        enabled: true,
    };
    if let Some(existing) = pool.members.iter_mut().find(|m| m.account == account_id) {
        *existing = member_cfg;
    } else {
        pool.members.push(member_cfg);
    }
    let updated_pool = pool.clone();
    cfg.save_to(params.config_path)?;

    let db = open_db(params.db_override, true)?;
    sync_pool_to_db(&db, &registry, &updated_pool).await?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if params.json {
        write_json(&updated_pool)
    } else {
        write_stdout(&format!(
            "Updated member '{account_id}' in pool '{pool_id}' (priority={}, reserve={} B).",
            params.priority, params.reserve_bytes
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_pool_remove_member(
    config_path: &Path,
    db_override: Option<&Path>,
    pool_id_raw: &str,
    account_id_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let account_id = ProviderId::new(account_id_raw)?;
    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let Some(pool) = cfg.pools.iter_mut().find(|p| p.id == pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let before = pool.members.len();
    pool.members.retain(|m| m.account != account_id);
    if pool.members.len() == before {
        return Err(DriveQuiltError::NotFound {
            path: format!("member '{account_id}' in pool '{pool_id}'"),
        });
    }
    cfg.save_to(config_path)?;

    let db = open_db(db_override, true)?;
    let accounts = db.list_accounts().await.map_err(DriveQuiltError::from)?;
    if let Some(acct) = accounts
        .into_iter()
        .find(|a| a.label == account_id.as_str())
    {
        let _ = remove_pool_member(&db, pool_id.to_string(), acct.id)
            .await
            .map_err(|e| pool_err(&e))?;
    }
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&serde_json::json!({
            "pool_id": pool_id.as_str(),
            "removed_member": account_id.as_str(),
            "files_deleted": false
        }))
    } else {
        write_stdout(&format!(
            "Safely removed '{account_id}' from pool '{pool_id}'. Existing files on '{account_id}' were untouched."
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_pool_delete(
    config_path: &Path,
    db_override: Option<&Path>,
    pool_id_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let before = cfg.pools.len();
    cfg.pools.retain(|p| p.id != pool_id);
    if cfg.pools.len() == before {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    }
    cfg.save_to(config_path)?;

    let db = open_db(db_override, true)?;
    let _ = delete_pool(&db, pool_id.to_string())
        .await
        .map_err(|e| pool_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;

    if json {
        write_json(&serde_json::json!({ "deleted_pool": pool_id.as_str(), "files_deleted": false }))
    } else {
        write_stdout(&format!(
            "Deleted pool definition '{pool_id}'. Files stored across member providers were untouched."
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_pool_health(
    config_path: &Path,
    _db_override: Option<&Path>,
    pool_id_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let (cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let spec = PoolSpec::try_from(pool_cfg.clone()).map_err(|e| pool_err(&e))?;
    let router = StorageRouter::new(spec);
    let snaps = collect_snapshots(&cfg, &registry, pool_cfg).await;
    let capacity = router.deduplicated_capacity(&snaps);

    let mut members = Vec::new();
    let mut online_count = 0usize;
    for m in &pool_cfg.members {
        let snap = snaps.get(&m.account);
        let is_online = snap.is_some_and(|s| matches!(s.health, ProviderHealth::Online));
        if is_online {
            online_count += 1;
        }
        let health_str = snap.map_or_else(|| "offline".to_owned(), |s| format!("{:?}", s.health));
        let quota_status = snap.map_or_else(
            || "unknown".to_owned(),
            |s| match s.quota.status {
                QuotaStatus::Available => "available".to_owned(),
                QuotaStatus::Unlimited => "unlimited".to_owned(),
                QuotaStatus::Unknown => "unknown".to_owned(),
            },
        );
        let avail = snap.and_then(|s| s.quota.available_bytes);
        let eff = avail.map(|a| a.saturating_sub(m.safety_reserve_bytes));
        members.push(PoolMemberHealthItem {
            account: m.account.to_string(),
            priority: m.priority,
            safety_reserve_bytes: m.safety_reserve_bytes,
            failure_domain: m.failure_domain.as_ref().map(ToString::to_string),
            residency_tags: m.residency_tags.clone(),
            enabled: m.enabled,
            health: health_str,
            is_online,
            quota_status,
            total_bytes: snap.and_then(|s| s.quota.total_bytes),
            available_bytes: avail,
            effective_free_bytes: eff,
            shared_quota_group: snap.and_then(|s| s.shared_quota_group.clone()),
        });
    }

    let report = PoolHealthReport {
        id: pool_cfg.id.to_string(),
        name: pool_cfg.name.clone(),
        mode: format!("{:?}", pool_cfg.mode).to_lowercase(),
        policy: pool_cfg.policy.clone(),
        online_members: online_count,
        total_members: pool_cfg.members.len(),
        capacity,
        members,
    };

    if json {
        return write_json(&report);
    }
    write_stdout(&format!(
        "Pool '{}' ({}) — policy={} online={}/{} effective_free={} B total={} B (dedup shared groups: {:?})",
        report.id,
        report.name,
        report.policy,
        report.online_members,
        report.total_members,
        report.capacity.total_effective_free_bytes,
        report.capacity.total_bytes,
        report.capacity.deduplicated_shared_groups
    ));
    for m in &report.members {
        write_stdout(&format!(
            "  - {} [{}] priority={} reserve={} B free={:?} B eff_free={:?} B",
            m.account,
            if m.is_online { "online" } else { "offline" },
            m.priority,
            m.safety_reserve_bytes,
            m.available_bytes,
            m.effective_free_bytes
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_pool_route(
    config_path: &Path,
    pool_id_raw: &str,
    name: &str,
    size_bytes: Option<u64>,
    parent_path: Option<&str>,
    required_tags: &[String],
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let (cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let spec = PoolSpec::try_from(pool_cfg.clone()).map_err(|e| pool_err(&e))?;
    let router = StorageRouter::new(spec);
    let snaps = collect_snapshots(&cfg, &registry, pool_cfg).await;
    let req = FilePlacementRequest {
        name: name.to_owned(),
        parent_path: parent_path.map(str::to_owned),
        size_bytes,
        required_tags: required_tags.to_vec(),
        excluded_accounts: BTreeSet::new(),
        excluded_failure_domains: BTreeSet::new(),
        now_ms: Some(now_epoch_ms()),
    };
    let decision = router.route(&req, &snaps).map_err(|e| pool_err(&e))?;
    if json {
        write_json(&decision)
    } else {
        write_stdout(&format!(
            "Chosen account: {} ({})",
            decision.chosen_account, decision.reason
        ));
        Ok(())
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) async fn cmd_pool_put(params: &PoolPutParams<'_>) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(params.pool_id)?;
    let rel = normalize_pool_path(params.pool_path)?;
    if rel.is_root() {
        return Err(DriveQuiltError::InvalidProviderPath {
            path: params.pool_path.to_owned(),
            reason: "pool destination path must name a file".to_owned(),
        });
    }
    let meta = tokio::fs::metadata(params.local_src)
        .await
        .map_err(|e| DriveQuiltError::io("stat pool upload source", &e))?;
    if meta.is_dir() {
        return Err(DriveQuiltError::IsADirectory {
            path: params.local_src.display().to_string(),
        });
    }

    let (cfg, registry, _unavail) = load_ctx(params.config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let spec = PoolSpec::try_from(pool_cfg.clone()).map_err(|e| pool_err(&e))?;
    let router = StorageRouter::new(spec);
    let mut snaps = collect_snapshots(&cfg, &registry, pool_cfg).await;

    let parent_str = rel.parent().map(|p| {
        let s = p.as_str().trim_matches('/');
        if s.is_empty() {
            "/".to_owned()
        } else {
            format!("/{s}")
        }
    });
    if let Some(parent_key) = parent_str.as_deref()
        && let Ok(db) = open_db(params.db_override, false)
    {
        for (pid, snap) in &mut snaps {
            if let Ok(rows) = db
                .list_children_offline(pid.to_string(), parent_key.to_owned(), false, 1, 0)
                .await
                && !rows.is_empty()
            {
                snap.existing_paths.insert(parent_key.to_owned());
            }
        }
        let _ = db.close().await;
    }

    let req = FilePlacementRequest {
        name: rel.file_name().unwrap_or("file").to_owned(),
        parent_path: parent_str.clone(),
        size_bytes: Some(meta.len()),
        required_tags: params.required_tags.to_vec(),
        excluded_accounts: BTreeSet::new(),
        excluded_failure_domains: BTreeSet::new(),
        now_ms: Some(now_epoch_ms()),
    };
    let decision = router.route(&req, &snaps).map_err(|e| pool_err(&e))?;
    let dst_provider = registry.get(&decision.chosen_account)?;
    let dst_vp = VirtualPath::from_parts(&decision.chosen_account, &rel);
    let opts = TransferOptions {
        buffer_size: params.buffer_size,
        overwrite: params.overwrite,
        verify_blake3: params.verify_blake3,
    };
    let cancel = CancellationToken::new();
    let summary = upload_local_file(
        params.local_src,
        TransferEndpoint {
            provider: dst_provider.as_ref(),
            path: &rel,
            label: &dst_vp,
        },
        &opts,
        &cancel,
        None,
    )
    .await?;

    // Persist entry metadata & pool record in SQLite so offline locate/browse works immediately.
    let db = open_db(params.db_override, true)?;
    sync_pool_to_db(&db, &registry, pool_cfg).await?;
    let snap_for_acct = snaps.get(&decision.chosen_account);
    let acct_id =
        ensure_account_row(&db, &registry, &decision.chosen_account, snap_for_acct).await?;
    let logical_path = format!("/{}", rel.as_str().trim_matches('/'));
    let parent_key = parent_str.unwrap_or_else(|| "/".to_owned());
    let name = rel.file_name().unwrap_or("file").to_owned();
    let now = now_epoch_ms();
    let _ = db
        .upsert_entries_batch(vec![EntryRecord {
            id: 0,
            account_id: acct_id,
            native_id: None,
            parent_key,
            name: name.clone(),
            name_folded: name.to_lowercase(),
            logical_path: logical_path.clone(),
            entry_kind: "file".to_owned(),
            size_bytes: Some(summary.bytes_transferred),
            mime_type: None,
            extension: EntryRecord::extract_extension(&name),
            modified_at: Some(now),
            checksum_kind: summary.checksum.as_ref().map(|_| "blake3".to_owned()),
            checksum_value: summary.checksum.as_ref().map(|c| c.value.clone()),
            is_trashed: false,
            is_shared: false,
            indexed_at: now,
        }])
        .await
        .map_err(DriveQuiltError::from)?;
    db.close().await.map_err(DriveQuiltError::from)?;

    let report = PoolPutReport {
        pool_id: pool_id.to_string(),
        pool_path: logical_path,
        chosen_account: decision.chosen_account.to_string(),
        virtual_path: dst_vp.to_string(),
        reason: decision.reason,
        bytes_transferred: summary.bytes_transferred,
        checksum_blake3: summary.checksum.map(|c| c.value),
        rejected_candidates: decision.rejected_candidates,
    };
    if params.json {
        write_json(&report)
    } else {
        write_stdout(&format!(
            "Uploaded {} bytes to pool '{}' -> {} ({})",
            report.bytes_transferred, report.pool_id, report.virtual_path, report.reason
        ));
        Ok(())
    }
}

pub(crate) async fn cmd_pool_ls(
    config_path: &Path,
    db_override: Option<&Path>,
    pool_id_raw: &str,
    pool_path_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let rel = normalize_pool_path(pool_path_raw)?;
    let parent_key = if rel.is_root() {
        "/".to_owned()
    } else {
        format!("/{}", rel.as_str().trim_matches('/'))
    };
    let (cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };

    let mut merged: BTreeMap<String, PooledEntryItem> = BTreeMap::new();
    let db = open_db(db_override, false).ok();

    for m in &pool_cfg.members {
        let mut live_ok = false;
        if let Ok(provider) = registry.get(&m.account)
            && let Ok(listed) = provider.list(&rel).await
        {
            live_ok = true;
            for entry in listed {
                let p_path = format!("/{}", entry.path.as_str().trim_matches('/'));
                let kind = match entry.kind {
                    EntryKind::Directory => "dir",
                    EntryKind::File => "file",
                    EntryKind::VirtualDocument => "vdoc",
                    EntryKind::Symlink => "link",
                }
                .to_owned();
                merged
                    .entry(p_path.clone())
                    .and_modify(|it| {
                        if !it.providers.iter().any(|p| p == m.account.as_str()) {
                            it.providers.push(m.account.to_string());
                        }
                        it.from_offline_cache = false;
                    })
                    .or_insert_with(|| PooledEntryItem {
                        name: entry.name,
                        pool_path: p_path,
                        kind,
                        size_bytes: entry.size_bytes,
                        providers: vec![m.account.to_string()],
                        from_offline_cache: false,
                    });
            }
        }
        if !live_ok
            && let Some(ref db_ref) = db
            && let Ok(cached) = db_ref
                .list_children_offline(m.account.to_string(), parent_key.clone(), false, 1000, 0)
                .await
        {
            for row in cached {
                merged
                    .entry(row.logical_path.clone())
                    .and_modify(|it| {
                        if !it.providers.iter().any(|p| p == m.account.as_str()) {
                            it.providers.push(m.account.to_string());
                        }
                    })
                    .or_insert_with(|| PooledEntryItem {
                        name: row.name,
                        pool_path: row.logical_path,
                        kind: row.entry_kind,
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

    let items: Vec<PooledEntryItem> = merged.into_values().collect();
    if json {
        return write_json(&items);
    }
    if items.is_empty() {
        write_stdout(&format!("(empty pool directory '{parent_key}')"));
        return Ok(());
    }
    for it in items {
        let suffix = if it.from_offline_cache {
            " [offline-cache]"
        } else {
            ""
        };
        write_stdout(&format!(
            "[{}] {} ({:?} B) on [{}]{suffix}",
            it.kind,
            it.pool_path,
            it.size_bytes,
            it.providers.join(", ")
        ));
    }
    Ok(())
}

pub(crate) async fn cmd_pool_locate(
    config_path: &Path,
    db_override: Option<&Path>,
    pool_id_raw: &str,
    pool_path_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let rel = normalize_pool_path(pool_path_raw)?;
    let logical = format!("/{}", rel.as_str().trim_matches('/'));
    let (cfg, registry, _unavail) = load_ctx(config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };

    let mut live_locations = Vec::new();
    let mut offline_cached = Vec::new();
    let db = open_db(db_override, false).ok();
    let parent_key = rel.parent().map_or_else(
        || "/".to_owned(),
        |p| {
            let s = p.as_str().trim_matches('/');
            if s.is_empty() {
                "/".to_owned()
            } else {
                format!("/{s}")
            }
        },
    );

    for m in &pool_cfg.members {
        if let Ok(provider) = registry.get(&m.account)
            && provider.exists(&rel).await.unwrap_or(false)
        {
            live_locations.push(m.account.to_string());
            continue;
        }
        if let Some(ref db_ref) = db
            && let Ok(rows) = db_ref
                .list_children_offline(m.account.to_string(), parent_key.clone(), false, 1000, 0)
                .await
            && rows.iter().any(|r| r.logical_path == logical)
        {
            offline_cached.push(m.account.to_string());
        }
    }

    let mut replica_records = Vec::new();
    if let Some(db_ref) = db {
        if let Ok(recs) =
            list_replica_health_for_path(&db_ref, pool_id.to_string(), logical.clone()).await
        {
            for r in recs {
                replica_records.push(format!("{} ({})", r.account_id, r.status.as_str()));
            }
        }
        let _ = db_ref.close().await;
    }

    let report = PoolLocateReport {
        pool_id: pool_id.to_string(),
        pool_path: logical,
        live_locations,
        offline_cached_locations: offline_cached,
        replica_records,
    };
    if json {
        write_json(&report)
    } else {
        write_stdout(&format!(
            "{} in pool '{}' — live: [{}], offline-cache: [{}]",
            report.pool_path,
            report.pool_id,
            report.live_locations.join(", "),
            report.offline_cached_locations.join(", ")
        ));
        Ok(())
    }
}

/// Parameters for downloading a file from a storage pool.
pub(crate) struct PoolGetParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) pool_id: &'a str,
    pub(crate) pool_path: &'a str,
    pub(crate) local_dst: &'a Path,
    pub(crate) overwrite: OverwritePolicy,
    pub(crate) buffer_size: usize,
    pub(crate) verify_blake3: bool,
    pub(crate) json: bool,
}

pub(crate) async fn cmd_pool_get(params: &PoolGetParams<'_>) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(params.pool_id)?;
    let rel = normalize_pool_path(params.pool_path)?;
    let (cfg, registry, _unavail) = load_ctx(params.config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };

    let opts = TransferOptions {
        buffer_size: params.buffer_size,
        overwrite: params.overwrite,
        verify_blake3: params.verify_blake3,
    };
    let cancel = CancellationToken::new();
    let mut last_err: Option<String> = None;

    for m in &pool_cfg.members {
        let Ok(provider) = registry.get(&m.account) else {
            continue;
        };
        if !provider.exists(&rel).await.unwrap_or(false) {
            continue;
        }
        let vp = VirtualPath::from_parts(&m.account, &rel);
        match download_to_local_file(
            TransferEndpoint {
                provider: provider.as_ref(),
                path: &rel,
                label: &vp,
            },
            params.local_dst,
            &opts,
            &cancel,
            None,
        )
        .await
        {
            Ok(summary) => {
                if params.json {
                    return write_json(&summary);
                }
                write_stdout(&format!(
                    "Downloaded {} bytes from '{}' ({}) -> {}",
                    summary.bytes_transferred,
                    m.account,
                    vp,
                    params.local_dst.display()
                ));
                return Ok(());
            }
            Err(err) => {
                last_err = Some(format!("{}: {err}", m.account));
            }
        }
    }

    Err(DriveQuiltError::NotFound {
        path: last_err.map_or_else(
            || format!("pool://{pool_id}/{}", rel.as_str()),
            |e| {
                format!(
                    "pool://{pool_id}/{} (all live candidates failed: {e})",
                    rel.as_str()
                )
            },
        ),
    })
}

/// Runs the read-only 3-stage `BLAKE3` duplicate detector across indexed providers.
pub(crate) async fn cmd_pool_duplicates(
    config_path: &Path,
    db_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let (_cfg, registry, _unavail) = load_ctx(config_path)?;
    let db = open_db(db_override, true)?;
    let report = drivequilt_pool::find_duplicates(&db, &registry, &CancellationToken::new())
        .await
        .map_err(|e| pool_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    if json {
        return write_json(&report);
    }
    write_stdout(&format!(
        "Duplicate scan (read-only): {} size group(s), {} confirmed duplicate group(s), {} skipped",
        report.size_candidate_groups,
        report.confirmed_groups.len(),
        report.skipped_entries.len()
    ));
    for g in &report.confirmed_groups {
        write_stdout(&format!(
            "  BLAKE3 {} ({} B × {} copies, {} B reclaimable):",
            &g.blake3_hex[..g.blake3_hex.len().min(16)],
            g.size_bytes,
            g.entries.len(),
            g.reclaimable_bytes
        ));
        for e in &g.entries {
            write_stdout(&format!(
                "    - /{}/{}{}",
                e.account_label, "", e.logical_path
            ));
        }
    }
    Ok(())
}

/// Summarizes replica protection health for a pooled logical path.
pub(crate) async fn cmd_pool_protection(
    config_path: &Path,
    db_override: Option<&Path>,
    pool_id_raw: &str,
    pool_path_raw: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pool_id = ProviderId::new(pool_id_raw)?;
    let rel = normalize_pool_path(pool_path_raw)?;
    let logical = format!("/{}", rel.as_str().trim_matches('/'));
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let Some(pool_cfg) = cfg.find_pool(&pool_id) else {
        return Err(DriveQuiltError::NotFound {
            path: format!("pool '{pool_id}'"),
        });
    };
    let db = open_db(db_override, true)?;
    let records = list_replica_health_for_path(&db, pool_id.to_string(), logical.clone())
        .await
        .map_err(|e| pool_err(&e))?;
    db.close().await.map_err(DriveQuiltError::from)?;
    let summary = drivequilt_pool::summarize_protection_status(
        &records,
        usize::try_from(pool_cfg.min_replicas.max(1)).unwrap_or(1),
        pool_cfg.distinct_failure_domains,
    );
    let out = serde_json::json!({
        "pool_id": pool_id.as_str(),
        "pool_path": logical,
        "min_replicas": pool_cfg.min_replicas,
        "distinct_failure_domains": pool_cfg.distinct_failure_domains,
        "status": format!("{summary:?}").to_lowercase(),
        "replica_count": records.len(),
        "replicas": records,
    });
    if json {
        write_json(&out)
    } else {
        write_stdout(&format!(
            "Protection for {logical} in pool '{pool_id}': {summary:?} ({} replica record(s), target >= {})",
            records.len(),
            pool_cfg.min_replicas
        ));
        Ok(())
    }
}
