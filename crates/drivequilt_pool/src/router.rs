//! Explainable storage router implementing Intelligent Pool placement,
//! safety reserves, residency tag filtering, shared-quota deduplication,
//! and failure-domain selection.
//!
//! Single files are **never** split across providers; every routing decision
//! selects an intact destination account or returns [`PoolError::NoEligibleDestination`]
//! with per-account rejection reasons.

use std::collections::{BTreeMap, BTreeSet};

use drivequilt_core::{
    FailureDomain, PoolMode, ProviderHealth, ProviderId, QuotaInfo, QuotaStatus, RoutingDecision,
    RoutingRejection,
};
use drivequilt_storage::{PoolConfig, PoolMemberConfig};
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::error::{PoolError, PoolResult};
use crate::policy::{PlacementPolicy, PolicyCandidate};

/// Controls how the router treats accounts reporting [`QuotaStatus::Unknown`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownQuotaHandling {
    /// Allow routing to online/writable accounts whose quota is honestly unknown.
    #[default]
    Allow,
    /// Reject accounts whose free space cannot be verified against safety reserves.
    Reject,
}

/// Configuration for a single member account participating in a storage pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolMemberSpec {
    /// Stable provider/account slug.
    pub account: ProviderId,
    /// Routing priority weight (higher is preferred on ties).
    pub priority: i32,
    /// Minimum bytes kept free before routing new files here.
    pub safety_reserve_bytes: u64,
    /// Optional independent failure-domain label for Protection Mode placement.
    pub failure_domain: Option<FailureDomain>,
    /// Non-secret residency tags assigned to this account (e.g., `local-only`, `eu`).
    pub residency_tags: Vec<String>,
    /// Optional maximum single-file size permitted on this account.
    pub max_file_size_bytes: Option<u64>,
    /// Whether this member participates in routing.
    pub enabled: bool,
}

impl From<PoolMemberConfig> for PoolMemberSpec {
    fn from(cfg: PoolMemberConfig) -> Self {
        Self {
            account: cfg.account,
            priority: cfg.priority,
            safety_reserve_bytes: cfg.safety_reserve_bytes,
            failure_domain: cfg.failure_domain,
            residency_tags: cfg.residency_tags,
            max_file_size_bytes: cfg.max_file_size_bytes,
            enabled: cfg.enabled,
        }
    }
}

/// Pool configuration accepted by [`StorageRouter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolSpec {
    /// Stable pool identifier slug.
    pub id: ProviderId,
    /// Human-readable pool name.
    pub name: String,
    /// Operating mode (`Namespace`, `IntelligentPool`, or `Protection`).
    pub mode: PoolMode,
    /// Placement policy.
    pub policy: PlacementPolicy,
    /// Minimum intact replicas required in Protection Mode.
    pub min_replicas: u32,
    /// Whether Protection Mode replicas must span distinct failure domains.
    pub distinct_failure_domains: bool,
    /// Member accounts participating in this pool.
    pub members: Vec<PoolMemberSpec>,
    /// Policy for accounts reporting [`QuotaStatus::Unknown`].
    #[serde(default)]
    pub unknown_quota_handling: UnknownQuotaHandling,
}

impl TryFrom<PoolConfig> for PoolSpec {
    type Error = PoolError;

    fn try_from(cfg: PoolConfig) -> PoolResult<Self> {
        let policy: PlacementPolicy = cfg.policy.parse()?;
        if cfg.min_replicas == 0 {
            return Err(PoolError::InvalidConfig {
                reason: format!("pool '{}' min_replicas must be >= 1", cfg.id),
            });
        }
        Ok(Self {
            id: cfg.id,
            name: cfg.name,
            mode: cfg.mode,
            policy,
            min_replicas: cfg.min_replicas,
            distinct_failure_domains: cfg.distinct_failure_domains,
            members: cfg.members.into_iter().map(PoolMemberSpec::from).collect(),
            unknown_quota_handling: UnknownQuotaHandling::Allow,
        })
    }
}

/// Live health, capability, quota, and path-locality snapshot for one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSnapshot {
    /// Live health status of the account.
    pub health: ProviderHealth,
    /// Whether the provider supports write operations (`ProviderCapabilities::write`).
    pub writable: bool,
    /// Latest quota snapshot reported by the provider.
    pub quota: QuotaInfo,
    /// Optional shared-quota identifier (e.g., Google `remote_permission_id`).
    ///
    /// Multiple accounts reporting the same non-empty group share one underlying
    /// storage quota pool and must not be double-counted.
    pub shared_quota_group: Option<String>,
    /// Normalized parent paths already present on this account (for `ep*` policies).
    pub existing_paths: BTreeSet<String>,
    /// Optional Unix epoch ms until which this account is in rate-limit/cooldown backoff.
    pub cooldown_until_ms: Option<i64>,
}

impl AccountSnapshot {
    /// Constructs a healthy, writable snapshot with the given quota and default empty hints.
    #[must_use]
    pub fn online_writable(quota: QuotaInfo) -> Self {
        Self {
            health: ProviderHealth::Online,
            writable: true,
            quota,
            shared_quota_group: None,
            existing_paths: BTreeSet::new(),
            cooldown_until_ms: None,
        }
    }
}

/// Incoming file placement request evaluated by [`StorageRouter`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilePlacementRequest {
    /// Target filename (used for diagnostics and auditability).
    pub name: String,
    /// Optional logical parent directory path (used by `ep*` existing-path policies).
    pub parent_path: Option<String>,
    /// Exact file size in bytes, when known.
    pub size_bytes: Option<u64>,
    /// Residency tags that the chosen account must ALL possess.
    pub required_tags: Vec<String>,
    /// Accounts explicitly excluded from placement (e.g., source account during replication).
    pub excluded_accounts: BTreeSet<ProviderId>,
    /// Failure domains explicitly excluded (e.g., already holding another replica).
    pub excluded_failure_domains: BTreeSet<FailureDomain>,
    /// Optional current Unix epoch ms for cooldown evaluation.
    pub now_ms: Option<i64>,
}

impl FilePlacementRequest {
    /// Convenience constructor for a named file of known byte size.
    #[must_use]
    pub fn new(name: impl Into<String>, size_bytes: Option<u64>) -> Self {
        Self {
            name: name.into(),
            size_bytes,
            ..Self::default()
        }
    }
}

/// Aggregated pool capacity after deduplicating shared-quota accounts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolCapacitySummary {
    /// Sum of total bytes across distinct known-quota pools.
    pub total_bytes: u64,
    /// Sum of used bytes across distinct known-quota pools.
    pub used_bytes: u64,
    /// Sum of available bytes (minus safety reserve) across distinct known-quota pools.
    pub total_effective_free_bytes: u64,
    /// `true` if at least one enabled member reports [`QuotaStatus::Unlimited`].
    pub has_unlimited_member: bool,
    /// `true` if at least one enabled member reports [`QuotaStatus::Unknown`].
    pub has_unknown_member: bool,
    /// Shared-quota group identifiers that were deduplicated during aggregation.
    pub deduplicated_shared_groups: Vec<String>,
}

/// Explainable placement router for a configured storage pool.
#[derive(Debug, Clone)]
pub struct StorageRouter {
    pool: PoolSpec,
}

#[derive(Debug, Clone)]
struct EligibleCandidate {
    member_index: usize,
    account: ProviderId,
    policy_metrics: PolicyCandidate,
    failure_domain: Option<FailureDomain>,
    shared_quota_group: Option<String>,
    quota_status: QuotaStatus,
    quota_note: String,
}

impl StorageRouter {
    /// Creates a new router for `pool`.
    #[must_use]
    pub fn new(pool: PoolSpec) -> Self {
        Self { pool }
    }

    /// Returns the pool specification used by this router.
    #[must_use]
    pub const fn pool(&self) -> &PoolSpec {
        &self.pool
    }

    /// Computes deduplicated aggregate capacity across enabled pool members.
    ///
    /// Accounts sharing the same non-empty `shared_quota_group` (e.g., Google
    /// `remote_permission_id`) are counted only once.
    #[must_use]
    pub fn deduplicated_capacity(
        &self,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolCapacitySummary {
        let mut summary = PoolCapacitySummary::default();
        let mut seen_groups: BTreeSet<String> = BTreeSet::new();
        let mut duplicate_groups: BTreeSet<String> = BTreeSet::new();

        for member in &self.pool.members {
            if !member.enabled {
                continue;
            }
            let Some(snap) = snapshots.get(&member.account) else {
                summary.has_unknown_member = true;
                continue;
            };
            if let Some(group) = normalize_quota_group(snap.shared_quota_group.as_deref())
                && !seen_groups.insert(group.to_owned())
            {
                duplicate_groups.insert(group.to_owned());
                continue;
            }
            match snap.quota.status {
                QuotaStatus::Unlimited => summary.has_unlimited_member = true,
                QuotaStatus::Unknown => summary.has_unknown_member = true,
                QuotaStatus::Available => {
                    if let Some(total) = snap.quota.total_bytes {
                        summary.total_bytes = summary.total_bytes.saturating_add(total);
                    }
                    if let Some(used) = snap.quota.used_bytes {
                        summary.used_bytes = summary.used_bytes.saturating_add(used);
                    }
                    if let Some(avail) = snap.quota.available_bytes {
                        let eff = avail.saturating_sub(member.safety_reserve_bytes);
                        summary.total_effective_free_bytes =
                            summary.total_effective_free_bytes.saturating_add(eff);
                    } else {
                        summary.has_unknown_member = true;
                    }
                }
            }
        }
        summary.deduplicated_shared_groups = duplicate_groups.into_iter().collect();
        summary
    }

    /// Selects a single intact-file destination account using the pool's configured policy.
    pub fn route(
        &self,
        request: &FilePlacementRequest,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolResult<RoutingDecision> {
        let mut rng = rand::rng();
        self.route_with_rng(request, snapshots, &mut rng)
    }

    /// Selects a single intact-file destination account using the caller-provided RNG
    /// (for deterministic testing of [`PlacementPolicy::Rand`]).
    pub fn route_with_rng<R: Rng + ?Sized>(
        &self,
        request: &FilePlacementRequest,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
        rng: &mut R,
    ) -> PoolResult<RoutingDecision> {
        let (candidates, mut rejections) = self.evaluate_candidates(request, snapshots);
        if candidates.is_empty() {
            return Err(PoolError::NoEligibleDestination {
                pool_id: self.pool.id.to_string(),
                rejections,
            });
        }

        let metrics: Vec<PolicyCandidate> = candidates.iter().map(|c| c.policy_metrics).collect();
        let Some(chosen_idx) = self.pool.policy.select_index_with_rng(&metrics, rng) else {
            return Err(PoolError::NoEligibleDestination {
                pool_id: self.pool.id.to_string(),
                rejections,
            });
        };

        let chosen = &candidates[chosen_idx];
        for (idx, other) in candidates.iter().enumerate() {
            if idx != chosen_idx {
                rejections.push(RoutingRejection {
                    account: other.account.clone(),
                    reason: format!(
                        "eligible, but policy '{}' selected '{}' ({})",
                        self.pool.policy.as_str(),
                        chosen.account,
                        chosen.quota_note
                    ),
                });
            }
        }

        let reason = format_decision_reason(self.pool.policy, chosen);
        Ok(RoutingDecision {
            chosen_account: chosen.account.clone(),
            policy: self.pool.policy.as_str().to_owned(),
            reason,
            effective_free_bytes: chosen.policy_metrics.effective_free_bytes,
            failure_domain: chosen.failure_domain.clone(),
            rejected_candidates: rejections,
        })
    }

    /// Evaluates eligible accounts for [`PlacementPolicy::Epall`] or multi-replica planning.
    ///
    /// Returns `(decisions, warnings)`. When `distinct_domains` is `true`, each chosen
    /// target must occupy a different [`FailureDomain`] (and ideally a different shared-quota
    /// group). If fewer than `desired_count` distinct domains are available, returns the
    /// achievable targets along with an explicit warning message rather than silently
    /// placing two replicas on the same failure domain.
    pub fn route_targets(
        &self,
        request: &FilePlacementRequest,
        desired_count: usize,
        distinct_domains: bool,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> PoolResult<(Vec<RoutingDecision>, Vec<String>)> {
        let mut rng = rand::rng();
        self.route_targets_with_rng(
            request,
            desired_count,
            distinct_domains,
            snapshots,
            &mut rng,
        )
    }

    /// Variant of [`Self::route_targets`] accepting a deterministic RNG.
    pub fn route_targets_with_rng<R: Rng + ?Sized>(
        &self,
        request: &FilePlacementRequest,
        desired_count: usize,
        distinct_domains: bool,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
        rng: &mut R,
    ) -> PoolResult<(Vec<RoutingDecision>, Vec<String>)> {
        if desired_count == 0 {
            return Ok((Vec::new(), Vec::new()));
        }

        let mut remaining_req = request.clone();
        let mut chosen: Vec<RoutingDecision> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut used_quota_groups: BTreeSet<String> = BTreeSet::new();

        for slot in 0..desired_count {
            let (mut candidates, mut rejections) =
                self.evaluate_candidates(&remaining_req, snapshots);

            // Prevent placing multiple replicas inside the same shared-quota group when possible.
            if !used_quota_groups.is_empty() {
                let mut distinct_quota = Vec::new();
                for c in candidates {
                    if let Some(ref grp) = c.shared_quota_group
                        && used_quota_groups.contains(grp)
                    {
                        rejections.push(RoutingRejection {
                            account: c.account,
                            reason: format!(
                                "shares quota group '{grp}' with an already-selected replica"
                            ),
                        });
                    } else {
                        distinct_quota.push(c);
                    }
                }
                candidates = distinct_quota;
            }

            if candidates.is_empty() {
                if chosen.is_empty() {
                    return Err(PoolError::NoEligibleDestination {
                        pool_id: self.pool.id.to_string(),
                        rejections,
                    });
                }
                let qualifier = if distinct_domains {
                    "distinct failure domains"
                } else {
                    "eligible accounts"
                };
                warnings.push(format!(
                    "requested {desired_count} replicas on pool '{}', but only {} {qualifier} were eligible (stopped before replica {})",
                    self.pool.id,
                    chosen.len(),
                    slot + 1
                ));
                break;
            }

            let metrics: Vec<PolicyCandidate> =
                candidates.iter().map(|c| c.policy_metrics).collect();
            let Some(chosen_idx) = self.pool.policy.select_index_with_rng(&metrics, rng) else {
                break;
            };
            let picked = candidates[chosen_idx].clone();
            if distinct_domains && picked.failure_domain.is_none() {
                warnings.push(format!(
                    "account '{}' has no configured failure_domain; cannot guarantee physical independence",
                    picked.account
                ));
            }
            if let Some(ref grp) = picked.shared_quota_group {
                used_quota_groups.insert(grp.clone());
            }
            remaining_req
                .excluded_accounts
                .insert(picked.account.clone());
            if distinct_domains && let Some(ref fd) = picked.failure_domain {
                remaining_req.excluded_failure_domains.insert(fd.clone());
            }
            let reason = format_decision_reason(self.pool.policy, &picked);
            chosen.push(RoutingDecision {
                chosen_account: picked.account,
                policy: self.pool.policy.as_str().to_owned(),
                reason,
                effective_free_bytes: picked.policy_metrics.effective_free_bytes,
                failure_domain: picked.failure_domain,
                rejected_candidates: rejections,
            });
        }

        Ok((chosen, warnings))
    }

    fn evaluate_candidates(
        &self,
        request: &FilePlacementRequest,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> (Vec<EligibleCandidate>, Vec<RoutingRejection>) {
        let mut eligible: Vec<EligibleCandidate> = Vec::new();
        let mut rejections: Vec<RoutingRejection> = Vec::new();
        let normalized_parent = request.parent_path.as_deref().map(normalize_parent_path);

        for (member_index, member) in self.pool.members.iter().enumerate() {
            if let Some(reason) = self.check_member_rejection(member, request, snapshots) {
                rejections.push(RoutingRejection {
                    account: member.account.clone(),
                    reason,
                });
                continue;
            }

            let Some(snap) = snapshots.get(&member.account) else {
                continue;
            };

            let (effective_free, is_unlimited, quota_note) = match snap.quota.status {
                QuotaStatus::Unlimited => (None, true, "unlimited quota reported".to_owned()),
                QuotaStatus::Unknown => (
                    None,
                    false,
                    "quota unknown (permitted by policy)".to_owned(),
                ),
                QuotaStatus::Available => {
                    let avail = snap.quota.available_bytes.unwrap_or(0);
                    let eff = avail.saturating_sub(member.safety_reserve_bytes);
                    (
                        Some(eff),
                        false,
                        format!(
                            "{eff} bytes free after {} byte safety reserve",
                            member.safety_reserve_bytes
                        ),
                    )
                }
            };

            let has_existing_path = normalized_parent.as_deref().is_some_and(|parent| {
                snap.existing_paths
                    .iter()
                    .any(|p| normalize_parent_path(p) == parent)
            });

            eligible.push(EligibleCandidate {
                member_index,
                account: member.account.clone(),
                policy_metrics: PolicyCandidate {
                    effective_free_bytes: effective_free,
                    is_unlimited,
                    priority: member.priority,
                    has_existing_path,
                    order_index: member_index,
                },
                failure_domain: member.failure_domain.clone(),
                shared_quota_group: normalize_quota_group(snap.shared_quota_group.as_deref())
                    .map(str::to_owned),
                quota_status: snap.quota.status,
                quota_note,
            });
        }

        // Deduplicate candidates sharing the same underlying quota group (keep best candidate).
        let (deduped, mut quota_rejections) = deduplicate_shared_quota_candidates(eligible);
        rejections.append(&mut quota_rejections);

        // Preserve stable member ordering for `ff` / `epff`.
        let mut ordered = deduped;
        ordered.sort_by_key(|c| c.member_index);
        (ordered, rejections)
    }

    fn check_member_rejection(
        &self,
        member: &PoolMemberSpec,
        request: &FilePlacementRequest,
        snapshots: &BTreeMap<ProviderId, AccountSnapshot>,
    ) -> Option<String> {
        if !member.enabled {
            return Some("member is disabled in pool configuration".to_owned());
        }
        if request.excluded_accounts.contains(&member.account) {
            return Some("excluded by caller".to_owned());
        }
        if let Some(ref fd) = member.failure_domain
            && request.excluded_failure_domains.contains(fd)
        {
            return Some(format!(
                "failure domain '{}' already used by another replica",
                fd.as_str()
            ));
        }

        for req_tag in &request.required_tags {
            if !member.residency_tags.iter().any(|t| t == req_tag) {
                return Some(format!("missing required residency tag '{req_tag}'"));
            }
        }

        if let (Some(max_size), Some(file_size)) = (member.max_file_size_bytes, request.size_bytes)
            && file_size > max_size
        {
            return Some(format!(
                "file size {file_size} bytes exceeds account max_file_size {max_size} bytes"
            ));
        }

        let Some(snap) = snapshots.get(&member.account) else {
            return Some("no live health/quota snapshot available".to_owned());
        };

        if let Some(reason) = check_health(&snap.health) {
            return Some(reason);
        }
        if !snap.writable {
            return Some("account is read-only".to_owned());
        }
        if let (Some(until_ms), Some(now_ms)) = (snap.cooldown_until_ms, request.now_ms)
            && now_ms < until_ms
        {
            return Some(format!("in cooldown/rate-limit backoff until {until_ms}"));
        }

        check_quota(
            snap.quota,
            member.safety_reserve_bytes,
            request.size_bytes,
            self.pool.unknown_quota_handling,
        )
    }
}

fn check_health(health: &ProviderHealth) -> Option<String> {
    match health {
        ProviderHealth::Online => None,
        ProviderHealth::Degraded { reason } => Some(format!("account degraded: {reason}")),
        ProviderHealth::Offline { reason } => Some(format!("account offline: {reason}")),
        ProviderHealth::NeedsReauth => Some("account needs re-authentication".to_owned()),
        ProviderHealth::Unavailable { reason } => Some(format!("account unavailable: {reason}")),
    }
}

fn check_quota(
    quota: QuotaInfo,
    safety_reserve: u64,
    file_size: Option<u64>,
    unknown_handling: UnknownQuotaHandling,
) -> Option<String> {
    match quota.status {
        QuotaStatus::Unlimited => None,
        QuotaStatus::Unknown => match unknown_handling {
            UnknownQuotaHandling::Allow => None,
            UnknownQuotaHandling::Reject => {
                Some("quota unknown and pool rejects unverified free space".to_owned())
            }
        },
        QuotaStatus::Available => {
            let Some(avail) = quota.available_bytes else {
                return match unknown_handling {
                    UnknownQuotaHandling::Allow => None,
                    UnknownQuotaHandling::Reject => {
                        Some("available_bytes missing in quota snapshot".to_owned())
                    }
                };
            };
            if avail < safety_reserve {
                return Some(format!(
                    "below safety reserve ({avail} bytes available, {safety_reserve} bytes reserved)"
                ));
            }
            let effective_free = avail - safety_reserve;
            if let Some(size) = file_size
                && effective_free < size
            {
                return Some(format!(
                    "insufficient space after safety reserve (need {size} bytes, {effective_free} bytes effective free)"
                ));
            }
            None
        }
    }
}

fn deduplicate_shared_quota_candidates(
    candidates: Vec<EligibleCandidate>,
) -> (Vec<EligibleCandidate>, Vec<RoutingRejection>) {
    let mut kept: Vec<EligibleCandidate> = Vec::new();
    let mut rejections: Vec<RoutingRejection> = Vec::new();
    let mut group_winner: BTreeMap<String, usize> = BTreeMap::new();

    for candidate in candidates {
        let Some(ref grp) = candidate.shared_quota_group else {
            kept.push(candidate);
            continue;
        };
        if let Some(&existing_pos) = group_winner.get(grp) {
            let existing = &kept[existing_pos];
            // Keep higher priority; on tie, prefer existing path or lower member index.
            let candidate_wins = (
                candidate.policy_metrics.priority,
                candidate.policy_metrics.has_existing_path,
                std::cmp::Reverse(candidate.member_index),
            ) > (
                existing.policy_metrics.priority,
                existing.policy_metrics.has_existing_path,
                std::cmp::Reverse(existing.member_index),
            );

            if candidate_wins {
                let loser = existing.account.clone();
                let winner = candidate.account.clone();
                rejections.push(RoutingRejection {
                    account: loser,
                    reason: format!(
                        "shares quota group '{grp}' with higher-priority candidate '{winner}'"
                    ),
                });
                kept[existing_pos] = candidate;
            } else {
                rejections.push(RoutingRejection {
                    account: candidate.account,
                    reason: format!(
                        "shares quota group '{grp}' with higher-priority candidate '{}'",
                        existing.account
                    ),
                });
            }
        } else {
            let pos = kept.len();
            group_winner.insert(grp.clone(), pos);
            kept.push(candidate);
        }
    }

    (kept, rejections)
}

fn format_decision_reason(policy: PlacementPolicy, chosen: &EligibleCandidate) -> String {
    let domain_part = chosen
        .failure_domain
        .as_ref()
        .map_or_else(String::new, |fd| format!(", failure_domain={fd}"));
    let path_part = if policy.is_existing_path() {
        if chosen.policy_metrics.has_existing_path {
            ", existing parent path matched"
        } else {
            ", no existing parent path match (fell back to all eligible)"
        }
    } else {
        ""
    };
    let shared_part = chosen
        .shared_quota_group
        .as_ref()
        .map_or_else(String::new, |g| format!(", quota_group={g}"));
    let status_part = match chosen.quota_status {
        QuotaStatus::Unlimited => "unlimited",
        QuotaStatus::Unknown => "unknown",
        QuotaStatus::Available => "available",
    };
    format!(
        "policy '{}': {} ({}; quota={status_part}{domain_part}{shared_part}{path_part})",
        policy.as_str(),
        policy.description(),
        chosen.quota_note
    )
}

fn normalize_quota_group(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

pub(crate) fn normalize_parent_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        format!("/{trimmed}")
    }
}
