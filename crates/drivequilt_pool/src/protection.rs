//! Protection Mode replication planner ensuring intact-file replicas land on
//! distinct [`FailureDomain`]s and enqueueing durable [`TransferOpKind::Replicate`]
//! jobs into `transfer_jobs`.

use std::collections::BTreeMap;

use drivequilt_core::{
    FailureDomain, OverwritePolicy, ProviderId, ProviderPath, RoutingDecision, VirtualPath,
};
use drivequilt_metadata::{MetadataDb, TransferJobRecord, TransferJobState, TransferOpKind};
use drivequilt_transfer::encode_overwrite_policy;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{PoolError, PoolResult};
use crate::router::{AccountSnapshot, FilePlacementRequest, StorageRouter};
use crate::store::{
    ReplicaHealthRecord, ReplicaStatus, healthy_failure_domains, list_replica_health_for_path,
    upsert_replica_health,
};

/// Minimum number of replicas recommended for Protection Mode.
pub const DEFAULT_MIN_REPLICAS: u32 = 2;

/// Redundancy policy applied in Protection Mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectionPolicy {
    /// Minimum total intact copies (source + replicas). Must be `>= 2`.
    pub min_replicas: u32,
    /// When `true`, every replica must reside in a distinct [`FailureDomain`].
    pub distinct_failure_domains: bool,
    /// Conflict handling policy for destination replica paths.
    pub overwrite: OverwritePolicy,
}

impl Default for ProtectionPolicy {
    fn default() -> Self {
        Self {
            min_replicas: DEFAULT_MIN_REPLICAS,
            distinct_failure_domains: true,
            overwrite: OverwritePolicy::Fail,
        }
    }
}

impl ProtectionPolicy {
    /// Creates and validates a protection policy requiring `min_replicas >= 2`.
    pub fn new(
        min_replicas: u32,
        distinct_failure_domains: bool,
        overwrite: OverwritePolicy,
    ) -> PoolResult<Self> {
        if min_replicas < 2 {
            return Err(PoolError::InvalidConfig {
                reason: format!("Protection Mode requires min_replicas >= 2, got {min_replicas}"),
            });
        }
        Ok(Self {
            min_replicas,
            distinct_failure_domains,
            overwrite,
        })
    }
}

/// Overall protection health rollup matching the documented UI status states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectionSummary {
    /// Required replicas exist, are verified healthy, and span required failure domains.
    Healthy,
    /// At least one replica is still pending/syncing while no corruption is detected.
    Syncing,
    /// Insufficient healthy replicas or failure domains, or a replica is degraded/mismatched/offline.
    Degraded,
    /// Zero replicas are recorded.
    Missing,
}

/// Explainable replication plan returned by [`ProtectionPlanner::plan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicationPlan {
    /// Pool identifier.
    pub pool_id: ProviderId,
    /// Logical path inside the pool.
    pub pool_path: String,
    /// Source virtual path of the primary intact copy.
    pub source: VirtualPath,
    /// Account holding the primary copy.
    pub source_account: ProviderId,
    /// Failure domain assigned to the primary copy, if any.
    pub source_failure_domain: Option<FailureDomain>,
    /// Total replicas requested (including primary copy).
    pub required_replicas: usize,
    /// Total intact replicas achievable (`1 + targets.len()`).
    pub achievable_replicas: usize,
    /// Selected replica destination decisions (each intact, never split).
    pub targets: Vec<RoutingDecision>,
    /// Explicit warnings (e.g., insufficient distinct failure domains).
    pub warnings: Vec<String>,
}

impl ReplicationPlan {
    /// Returns `true` if `achievable_replicas >= required_replicas` with zero domain warnings.
    #[must_use]
    pub fn is_fully_protected(&self) -> bool {
        self.achievable_replicas >= self.required_replicas && self.warnings.is_empty()
    }
}

/// Result of enqueueing replication jobs into `MetadataDb`.
#[derive(Debug, Clone)]
pub struct EnqueuedReplication {
    /// Original placement plan including any failure-domain warnings.
    pub plan: ReplicationPlan,
    /// Durable `TransferOpKind::Replicate` jobs persisted into `transfer_jobs`.
    pub jobs: Vec<TransferJobRecord>,
}

/// Plans failure-domain-aware intact-file replication and records replica health.
#[derive(Debug, Clone)]
pub struct ProtectionPlanner {
    router: StorageRouter,
    policy: ProtectionPolicy,
}

impl ProtectionPlanner {
    /// Creates a planner from a [`StorageRouter`] and validated [`ProtectionPolicy`].
    #[must_use]
    pub fn new(router: StorageRouter, policy: ProtectionPolicy) -> Self {
        Self { router, policy }
    }

    /// Returns the active [`ProtectionPolicy`].
    #[must_use]
    pub const fn policy(&self) -> &ProtectionPolicy {
        &self.policy
    }

    /// Computes a replication plan for `source` without mutating any provider or database.
    ///
    /// Emits explicit warnings in [`ReplicationPlan::warnings`] whenever:
    /// - `distinct_failure_domains` is `true` and the source member lacks a `failure_domain`,
    /// - fewer than `min_replicas` distinct failure domains or eligible accounts exist, or
    /// - a chosen target lacks a configured `failure_domain`.
    pub fn plan(
        &self,
        pool_path: impl Into<String>,
        source: &VirtualPath,
        file_size: Option<u64>,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolResult<ReplicationPlan> {
        let pool_path = pool_path.into();
        let (source_account, _rel) = source.resolve()?.ok_or_else(|| PoolError::InvalidConfig {
            reason: "cannot replicate namespace root '/'".to_owned(),
        })?;
        let source_member = self
            .router
            .pool()
            .members
            .iter()
            .find(|m| m.account == source_account);
        let source_failure_domain = source_member.and_then(|m| m.failure_domain.clone());

        let mut warnings = Vec::new();
        let mut req = FilePlacementRequest::new(source.file_name().unwrap_or("replica"), file_size);
        req.excluded_accounts.insert(source_account.clone());

        if self.policy.distinct_failure_domains {
            if let Some(ref fd) = source_failure_domain {
                req.excluded_failure_domains.insert(fd.clone());
            } else {
                warnings.push(format!(
                    "source account '{source_account}' has no configured failure_domain; cannot guarantee distinct domain separation from primary copy"
                ));
            }
        }

        let required = self.policy.min_replicas as usize;
        let additional_needed = required.saturating_sub(1);

        let (targets, mut route_warnings) = match self.router.route_targets(
            &req,
            additional_needed,
            self.policy.distinct_failure_domains,
            snapshots,
        ) {
            Ok(pair) => pair,
            Err(PoolError::NoEligibleDestination { rejections, .. }) => {
                let detail: Vec<String> = rejections
                    .iter()
                    .map(|r| format!("{}: {}", r.account, r.reason))
                    .collect();
                warnings.push(format!(
                    "insufficient eligible replica targets for pool '{}': need {additional_needed} additional replicas on distinct failure domains, found 0 ({})",
                    self.router.pool().id,
                    detail.join("; ")
                ));
                (Vec::new(), Vec::new())
            }
            Err(other) => return Err(other),
        };
        warnings.append(&mut route_warnings);

        let achievable = 1 + targets.len();
        if achievable < required
            && !warnings
                .iter()
                .any(|w| w.contains("insufficient") || w.contains("requested"))
        {
            warnings.push(format!(
                "policy requires {required} replicas, but only {achievable} are achievable"
            ));
        }

        Ok(ReplicationPlan {
            pool_id: self.router.pool().id.clone(),
            pool_path,
            source: source.clone(),
            source_account,
            source_failure_domain,
            required_replicas: required,
            achievable_replicas: achievable,
            targets,
            warnings,
        })
    }

    /// Strict variant of [`Self::plan`] that returns [`PoolError::InsufficientFailureDomains`]
    /// if fewer than `min_replicas` distinct copies can be placed.
    pub fn plan_strict(
        &self,
        pool_path: impl Into<String>,
        source: &VirtualPath,
        file_size: Option<u64>,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolResult<ReplicationPlan> {
        let plan = self.plan(pool_path, source, file_size, snapshots)?;
        if plan.achievable_replicas < plan.required_replicas {
            return Err(PoolError::InsufficientFailureDomains {
                pool_id: plan.pool_id.to_string(),
                required: plan.required_replicas,
                available: plan.achievable_replicas,
            });
        }
        Ok(plan)
    }

    /// Plans and durably enqueues intact-file [`TransferOpKind::Replicate`] jobs into
    /// `db`'s `transfer_jobs` table (executable directly by
    /// `drivequilt_transfer::TransferEngine::run_until_idle`).
    pub async fn enqueue_replication(
        &self,
        db: &MetadataDb,
        pool_path: impl Into<String>,
        source: &VirtualPath,
        dst_relative_path: &ProviderPath,
        file_size: Option<u64>,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolResult<EnqueuedReplication> {
        let plan = self.plan(pool_path, source, file_size, snapshots)?;
        let now = now_epoch_ms();
        let overwrite_tag = encode_overwrite_policy(self.policy.overwrite);
        let mut jobs = Vec::with_capacity(plan.targets.len());

        for target in &plan.targets {
            let dst_vp = VirtualPath::from_parts(&target.chosen_account, dst_relative_path);
            let job = TransferJobRecord {
                id: Uuid::now_v7().to_string(),
                op_kind: TransferOpKind::Replicate,
                state: TransferJobState::Queued,
                src_account_id: Some(plan.source_account.to_string()),
                src_locator: plan.source.to_string(),
                dst_account_id: Some(target.chosen_account.to_string()),
                dst_locator: dst_vp.to_string(),
                total_bytes: file_size,
                transferred_bytes: 0,
                resume_token: None,
                expected_hash: None,
                error_message: None,
                retry_count: 0,
                next_retry_at: None,
                routing_reason: Some(format!(
                    "{overwrite_tag};pool={};{}",
                    plan.pool_id, target.reason
                )),
                created_at: now,
                updated_at: now,
            };
            db.enqueue_transfer_job(job.clone()).await?;
            jobs.push(job);
        }

        if !plan.warnings.is_empty() {
            for warning in &plan.warnings {
                tracing::warn!(
                    pool_id = %plan.pool_id,
                    pool_path = %plan.pool_path,
                    "{warning}"
                );
            }
        }

        Ok(EnqueuedReplication { plan, jobs })
    }

    /// Persists or updates a replica health verification record.
    pub async fn record_replica_health(
        &self,
        db: &MetadataDb,
        record: ReplicaHealthRecord,
    ) -> PoolResult<()> {
        upsert_replica_health(db, record).await
    }

    /// Reads all replica health verification records for a logical `pool_path`.
    pub async fn replica_health_for_path(
        &self,
        db: &MetadataDb,
        pool_path: impl Into<String>,
    ) -> PoolResult<Vec<ReplicaHealthRecord>> {
        list_replica_health_for_path(db, self.router.pool().id.to_string(), pool_path.into()).await
    }
}

/// Computes an explainable protection status rollup for a set of replica health rows.
#[must_use]
pub fn summarize_protection_status(
    records: &[ReplicaHealthRecord],
    min_replicas: usize,
    distinct_domains: bool,
) -> ProtectionSummary {
    if records.is_empty() {
        return ProtectionSummary::Missing;
    }

    let healthy_count = records
        .iter()
        .filter(|r| r.status == ReplicaStatus::Healthy)
        .count();
    let has_pending = records.iter().any(|r| r.status == ReplicaStatus::Pending);
    let has_bad = records.iter().any(|r| {
        matches!(
            r.status,
            ReplicaStatus::Missing | ReplicaStatus::ChecksumMismatch | ReplicaStatus::Degraded
        )
    });

    if has_bad {
        return ProtectionSummary::Degraded;
    }

    let domains_ok = if distinct_domains {
        healthy_failure_domains(records).len() >= min_replicas
    } else {
        true
    };

    if healthy_count >= min_replicas && domains_ok {
        ProtectionSummary::Healthy
    } else if has_pending {
        ProtectionSummary::Syncing
    } else {
        ProtectionSummary::Degraded
    }
}

fn now_epoch_ms() -> i64 {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}
