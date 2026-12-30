//! `SQLite` persistence helpers for `pools`, `pool_members`, and `replica_health`.
//!
//! Uses [`MetadataDb::open_reader`] for concurrent WAL reads and opens a dedicated
//! `rusqlite` writer connection inside `tokio::task::spawn_blocking` against
//! [`MetadataDb::path`] so `drivequilt_metadata` remains unmodified.

use std::collections::BTreeSet;
use std::path::Path;
use std::str::FromStr;

use drivequilt_core::{FailureDomain, PoolMode, ProviderId};
use drivequilt_metadata::MetadataDb;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{PoolError, PoolResult};
use crate::policy::PlacementPolicy;
use crate::router::{PoolMemberSpec, PoolSpec, UnknownQuotaHandling};

/// Persisted row from the `pools` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolRecord {
    /// Stable slug identifier (primary key).
    pub id: String,
    /// Human-readable pool name.
    pub name: String,
    /// Operating mode (`namespace`, `intelligent_pool`, `protection`).
    pub mode: PoolMode,
    /// Placement policy.
    pub policy: PlacementPolicy,
    /// Minimum intact replicas required in Protection Mode.
    pub min_replicas: u32,
    /// Whether Protection Mode requires distinct failure domains.
    pub distinct_failure_domains: bool,
    /// Unix epoch ms when created.
    pub created_at: i64,
    /// Unix epoch ms when last updated.
    pub updated_at: i64,
}

/// Persisted row from the `pool_members` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolMemberRecord {
    /// Owning pool ID (`pools.id`).
    pub pool_id: String,
    /// Member account ID (`accounts.id`).
    pub account_id: String,
    /// Routing priority weight (higher wins ties).
    pub priority: i32,
    /// Minimum free bytes reserved before placing new files here.
    pub safety_reserve_bytes: u64,
    /// Optional independent failure-domain label.
    pub failure_domain: Option<FailureDomain>,
    /// Non-secret residency tags.
    pub residency_tags: Vec<String>,
    /// Optional maximum single-file size permitted on this member.
    pub max_file_size_bytes: Option<u64>,
    /// Whether this member participates in routing.
    pub enabled: bool,
    /// Unix epoch ms when added to the pool.
    pub added_at: i64,
}

/// Verification health status stored in `replica_health.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplicaStatus {
    /// Replica exists and matches expected checksum/metadata.
    Healthy,
    /// Replication job is queued or currently syncing.
    Pending,
    /// Replica is reachable with warnings or unverified metadata.
    Degraded,
    /// Replica file is missing from the expected destination.
    Missing,
    /// Replica exists but its computed `BLAKE3` digest did not match.
    ChecksumMismatch,
    /// Hosting account is currently offline or unreachable.
    Offline,
}

impl ReplicaStatus {
    /// Canonical lowercase `SQLite` status value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Pending => "pending",
            Self::Degraded => "degraded",
            Self::Missing => "missing",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::Offline => "offline",
        }
    }
}

impl FromStr for ReplicaStatus {
    type Err = PoolError;

    fn from_str(s: &str) -> PoolResult<Self> {
        match s {
            "healthy" => Ok(Self::Healthy),
            "pending" => Ok(Self::Pending),
            "degraded" => Ok(Self::Degraded),
            "missing" => Ok(Self::Missing),
            "checksum_mismatch" => Ok(Self::ChecksumMismatch),
            "offline" => Ok(Self::Offline),
            other => Err(PoolError::Database {
                message: format!("unknown replica_health status '{other}'"),
            }),
        }
    }
}

/// Persisted row from the `replica_health` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaHealthRecord {
    /// Owning pool ID (`pools.id`).
    pub pool_id: String,
    /// Logical path inside the pool.
    pub pool_path: String,
    /// Indexed entry ID (`entries.id`).
    pub entry_id: i64,
    /// Account ID hosting this replica (`accounts.id`).
    pub account_id: String,
    /// Failure-domain label recorded for this replica.
    pub failure_domain: Option<FailureDomain>,
    /// Verification status.
    pub status: ReplicaStatus,
    /// Last verified lowercase hex `BLAKE3` digest, if known.
    pub last_verified_blake3: Option<String>,
    /// Unix epoch ms when last verified.
    pub last_verified_at: Option<i64>,
    /// Optional sanitized diagnostic message.
    pub error_message: Option<String>,
}

/// Inserts or updates a pool definition in `pools`.
pub async fn upsert_pool(db: &MetadataDb, pool: PoolRecord) -> PoolResult<()> {
    let path = db.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        conn.execute(
            "INSERT INTO pools (
                id, name, mode, policy, min_replicas, distinct_failure_domains, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                mode = excluded.mode,
                policy = excluded.policy,
                min_replicas = excluded.min_replicas,
                distinct_failure_domains = excluded.distinct_failure_domains,
                updated_at = excluded.updated_at",
            params![
                pool.id,
                pool.name,
                encode_pool_mode(pool.mode),
                pool.policy.as_str(),
                i64::from(pool.min_replicas),
                i64::from(pool.distinct_failure_domains),
                pool.created_at,
                pool.updated_at,
            ],
        )
        .map_err(|e| db_err(&e))?;
        Ok(())
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Reads a single pool definition by ID.
pub async fn get_pool(db: &MetadataDb, pool_id: String) -> PoolResult<Option<PoolRecord>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let row = conn
            .query_row(
                "SELECT id, name, mode, policy, min_replicas, distinct_failure_domains, created_at, updated_at
                 FROM pools WHERE id = ?1",
                params![pool_id],
                map_pool_row,
            )
            .optional()
            .map_err(|e| db_err(&e))?;
        Ok(row)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Lists all persisted pool definitions ordered by name.
pub async fn list_pools(db: &MetadataDb) -> PoolResult<Vec<PoolRecord>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, mode, policy, min_replicas, distinct_failure_domains, created_at, updated_at
                 FROM pools ORDER BY name ASC, id ASC",
            )
            .map_err(|e| db_err(&e))?;
        let rows = stmt.query_map([], map_pool_row).map_err(|e| db_err(&e))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| db_err(&e))?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Deletes a pool definition (cascading to `pool_members` and `replica_health`).
pub async fn delete_pool(db: &MetadataDb, pool_id: String) -> PoolResult<bool> {
    let path = db.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        let changed = conn
            .execute("DELETE FROM pools WHERE id = ?1", params![pool_id])
            .map_err(|e| db_err(&e))?;
        Ok(changed > 0)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Inserts or updates a member account inside `pool_members`.
pub async fn upsert_pool_member(db: &MetadataDb, member: PoolMemberRecord) -> PoolResult<()> {
    let path = db.path().to_path_buf();
    let tags_json = serde_json::to_string(&member.residency_tags)?;
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        let reserve_i64 =
            i64::try_from(member.safety_reserve_bytes).map_err(|_| PoolError::InvalidConfig {
                reason: "safety_reserve_bytes exceeds SQLite signed integer range".to_owned(),
            })?;
        let max_file_i64 = member
            .max_file_size_bytes
            .map(|v| {
                i64::try_from(v).map_err(|_| PoolError::InvalidConfig {
                    reason: "max_file_size_bytes exceeds SQLite signed integer range".to_owned(),
                })
            })
            .transpose()?;

        conn.execute(
            "INSERT INTO pool_members (
                pool_id, account_id, priority, safety_reserve_bytes, failure_domain,
                residency_tags_json, max_file_size_bytes, enabled, added_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(pool_id, account_id) DO UPDATE SET
                priority = excluded.priority,
                safety_reserve_bytes = excluded.safety_reserve_bytes,
                failure_domain = excluded.failure_domain,
                residency_tags_json = excluded.residency_tags_json,
                max_file_size_bytes = excluded.max_file_size_bytes,
                enabled = excluded.enabled",
            params![
                member.pool_id,
                member.account_id,
                i64::from(member.priority),
                reserve_i64,
                member.failure_domain.as_ref().map(FailureDomain::as_str),
                tags_json,
                max_file_i64,
                i64::from(member.enabled),
                member.added_at,
            ],
        )
        .map_err(|e| db_err(&e))?;
        Ok(())
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Lists all members of a given pool ordered by priority descending then account ID.
pub async fn list_pool_members(
    db: &MetadataDb,
    pool_id: String,
) -> PoolResult<Vec<PoolMemberRecord>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let mut stmt = conn
            .prepare(
                "SELECT pool_id, account_id, priority, safety_reserve_bytes, failure_domain,
                        residency_tags_json, max_file_size_bytes, enabled, added_at
                 FROM pool_members
                 WHERE pool_id = ?1
                 ORDER BY priority DESC, account_id ASC",
            )
            .map_err(|e| db_err(&e))?;
        let rows = stmt
            .query_map(params![pool_id], map_pool_member_row)
            .map_err(|e| db_err(&e))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| db_err(&e))?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Removes a member account from a pool.
pub async fn remove_pool_member(
    db: &MetadataDb,
    pool_id: String,
    account_id: String,
) -> PoolResult<bool> {
    let path = db.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        let changed = conn
            .execute(
                "DELETE FROM pool_members WHERE pool_id = ?1 AND account_id = ?2",
                params![pool_id, account_id],
            )
            .map_err(|e| db_err(&e))?;
        Ok(changed > 0)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Loads a [`PoolSpec`] ready for [`crate::StorageRouter`] by joining `pools`,
/// `pool_members`, and `accounts` (to resolve each member's `ProviderId` slug label).
pub async fn load_pool_spec(db: &MetadataDb, pool_id: String) -> PoolResult<PoolSpec> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let pool = conn
            .query_row(
                "SELECT id, name, mode, policy, min_replicas, distinct_failure_domains, created_at, updated_at
                 FROM pools WHERE id = ?1",
                params![pool_id],
                map_pool_row,
            )
            .optional()
            .map_err(|e| db_err(&e))?
            .ok_or_else(|| PoolError::PoolNotFound {
                pool_id: pool_id.clone(),
            })?;
        let id = ProviderId::new(&pool.id)?;

        let mut stmt = conn
            .prepare(
                "SELECT a.label, pm.priority, pm.safety_reserve_bytes, pm.failure_domain,
                        pm.residency_tags_json, pm.max_file_size_bytes, pm.enabled
                 FROM pool_members pm
                 JOIN accounts a ON a.id = pm.account_id
                 WHERE pm.pool_id = ?1
                 ORDER BY pm.priority DESC, a.label ASC",
            )
            .map_err(|e| db_err(&e))?;

        let mut members = Vec::new();
        let rows = stmt
            .query_map(params![pool_id], |row| {
                let label: String = row.get(0)?;
                let priority: i64 = row.get(1)?;
                let reserve: i64 = row.get(2)?;
                let domain_raw: Option<String> = row.get(3)?;
                let tags_json: String = row.get(4)?;
                let max_file: Option<i64> = row.get(5)?;
                let enabled: i64 = row.get(6)?;
                Ok((
                    label,
                    priority,
                    reserve,
                    domain_raw,
                    tags_json,
                    max_file,
                    enabled != 0,
                ))
            })
            .map_err(|e| db_err(&e))?;

        for row in rows {
            let (label, priority, reserve, domain_raw, tags_json, max_file, enabled) =
                row.map_err(|e| db_err(&e))?;
            let failure_domain = domain_raw
                .filter(|s| !s.trim().is_empty())
                .map(FailureDomain::new)
                .transpose()?;
            let residency_tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            members.push(PoolMemberSpec {
                account: ProviderId::new(&label)?,
                priority: i32::try_from(priority).unwrap_or(0),
                safety_reserve_bytes: u64::try_from(reserve.max(0)).unwrap_or(0),
                failure_domain,
                residency_tags,
                max_file_size_bytes: max_file.and_then(|v| u64::try_from(v).ok()),
                enabled,
            });
        }

        Ok(PoolSpec {
            id,
            name: pool.name,
            mode: pool.mode,
            policy: pool.policy,
            min_replicas: pool.min_replicas,
            distinct_failure_domains: pool.distinct_failure_domains,
            members,
            unknown_quota_handling: UnknownQuotaHandling::Allow,
        })
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Inserts or updates a replica verification row inside `replica_health`.
pub async fn upsert_replica_health(db: &MetadataDb, record: ReplicaHealthRecord) -> PoolResult<()> {
    let path = db.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        conn.execute(
            "INSERT INTO replica_health (
                pool_id, pool_path, entry_id, account_id, failure_domain,
                status, last_verified_blake3, last_verified_at, error_message
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(pool_id, pool_path, entry_id) DO UPDATE SET
                account_id = excluded.account_id,
                failure_domain = excluded.failure_domain,
                status = excluded.status,
                last_verified_blake3 = excluded.last_verified_blake3,
                last_verified_at = excluded.last_verified_at,
                error_message = excluded.error_message",
            params![
                record.pool_id,
                record.pool_path,
                record.entry_id,
                record.account_id,
                record.failure_domain.as_ref().map(FailureDomain::as_str),
                record.status.as_str(),
                record.last_verified_blake3,
                record.last_verified_at,
                record.error_message,
            ],
        )
        .map_err(|e| db_err(&e))?;
        Ok(())
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Reads all `replica_health` rows tracking a specific logical `pool_path`.
pub async fn list_replica_health_for_path(
    db: &MetadataDb,
    pool_id: String,
    pool_path: String,
) -> PoolResult<Vec<ReplicaHealthRecord>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let mut stmt = conn
            .prepare(
                "SELECT pool_id, pool_path, entry_id, account_id, failure_domain,
                        status, last_verified_blake3, last_verified_at, error_message
                 FROM replica_health
                 WHERE pool_id = ?1 AND pool_path = ?2
                 ORDER BY account_id ASC, entry_id ASC",
            )
            .map_err(|e| db_err(&e))?;
        let rows = stmt
            .query_map(params![pool_id, pool_path], map_replica_health_row)
            .map_err(|e| db_err(&e))?;
        collect_replica_rows(rows)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Reads all `replica_health` rows matching a specific [`ReplicaStatus`].
pub async fn list_replica_health_by_status(
    db: &MetadataDb,
    status: ReplicaStatus,
) -> PoolResult<Vec<ReplicaHealthRecord>> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.open_reader()?;
        let mut stmt = conn
            .prepare(
                "SELECT pool_id, pool_path, entry_id, account_id, failure_domain,
                        status, last_verified_blake3, last_verified_at, error_message
                 FROM replica_health
                 WHERE status = ?1
                 ORDER BY pool_id ASC, pool_path ASC, entry_id ASC",
            )
            .map_err(|e| db_err(&e))?;
        let rows = stmt
            .query_map(params![status.as_str()], map_replica_health_row)
            .map_err(|e| db_err(&e))?;
        collect_replica_rows(rows)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Deletes a specific `replica_health` row.
pub async fn delete_replica_health(
    db: &MetadataDb,
    pool_id: String,
    pool_path: String,
    entry_id: i64,
) -> PoolResult<bool> {
    let path = db.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let conn = open_writer(&path)?;
        let changed = conn
            .execute(
                "DELETE FROM replica_health WHERE pool_id = ?1 AND pool_path = ?2 AND entry_id = ?3",
                params![pool_id, pool_path, entry_id],
            )
            .map_err(|e| db_err(&e))?;
        Ok(changed > 0)
    })
    .await
    .map_err(|e| PoolError::TaskJoin(e.to_string()))?
}

/// Returns the set of distinct non-empty failure domains among healthy replicas.
#[must_use]
pub fn healthy_failure_domains(records: &[ReplicaHealthRecord]) -> BTreeSet<FailureDomain> {
    records
        .iter()
        .filter(|r| r.status == ReplicaStatus::Healthy)
        .filter_map(|r| r.failure_domain.clone())
        .collect()
}

fn open_writer(path: &Path) -> PoolResult<Connection> {
    let conn = Connection::open(path).map_err(|e| db_err(&e))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|e| db_err(&e))?;
    Ok(conn)
}

fn map_pool_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PoolRecord> {
    let mode_raw: String = row.get(2)?;
    let policy_raw: String = row.get(3)?;
    let min_replicas: i64 = row.get(4)?;
    let distinct_fd: i64 = row.get(5)?;
    let policy = policy_raw.parse::<PlacementPolicy>().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(PoolRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        mode: decode_pool_mode(&mode_raw),
        policy,
        min_replicas: u32::try_from(min_replicas.max(1)).unwrap_or(1),
        distinct_failure_domains: distinct_fd != 0,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn map_pool_member_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PoolMemberRecord> {
    let priority: i64 = row.get(2)?;
    let reserve: i64 = row.get(3)?;
    let domain_raw: Option<String> = row.get(4)?;
    let tags_json: String = row.get(5)?;
    let max_file: Option<i64> = row.get(6)?;
    let enabled: i64 = row.get(7)?;
    let failure_domain = domain_raw
        .filter(|s| !s.trim().is_empty())
        .map(FailureDomain::new)
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let residency_tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();

    Ok(PoolMemberRecord {
        pool_id: row.get(0)?,
        account_id: row.get(1)?,
        priority: i32::try_from(priority).unwrap_or(0),
        safety_reserve_bytes: u64::try_from(reserve.max(0)).unwrap_or(0),
        failure_domain,
        residency_tags,
        max_file_size_bytes: max_file.and_then(|v| u64::try_from(v).ok()),
        enabled: enabled != 0,
        added_at: row.get(8)?,
    })
}

fn map_replica_health_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReplicaHealthRecord> {
    let domain_raw: Option<String> = row.get(4)?;
    let status_raw: String = row.get(5)?;
    let failure_domain = domain_raw
        .filter(|s| !s.trim().is_empty())
        .map(FailureDomain::new)
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let status = status_raw.parse::<ReplicaStatus>().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(ReplicaHealthRecord {
        pool_id: row.get(0)?,
        pool_path: row.get(1)?,
        entry_id: row.get(2)?,
        account_id: row.get(3)?,
        failure_domain,
        status,
        last_verified_blake3: row.get(6)?,
        last_verified_at: row.get(7)?,
        error_message: row.get(8)?,
    })
}

fn collect_replica_rows<I>(rows: I) -> PoolResult<Vec<ReplicaHealthRecord>>
where
    I: Iterator<Item = rusqlite::Result<ReplicaHealthRecord>>,
{
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| db_err(&e))?);
    }
    Ok(out)
}

const fn encode_pool_mode(mode: PoolMode) -> &'static str {
    match mode {
        PoolMode::Namespace => "namespace",
        PoolMode::IntelligentPool => "intelligent_pool",
        PoolMode::Protection => "protection",
    }
}

fn decode_pool_mode(raw: &str) -> PoolMode {
    match raw {
        "namespace" => PoolMode::Namespace,
        "protection" => PoolMode::Protection,
        _ => PoolMode::IntelligentPool,
    }
}

pub(crate) fn db_err(err: &rusqlite::Error) -> PoolError {
    PoolError::Database {
        message: err.to_string(),
    }
}
