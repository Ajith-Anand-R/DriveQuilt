//! Intelligent storage pooling, placement policies, failure-domain replication,
//! and three-stage `BLAKE3` duplicate detection for `DriveQuilt` (Phase 6).
//!
//! Design invariants:
//! - Single files are **never** split across unrelated providers.
//! - Every routing decision explains why the destination was chosen and why
//!   rejected candidates were excluded.
//! - Shared quotas (e.g., Google `remote_permission_id`) are deduplicated so
//!   free space is never double-counted.
//! - Duplicate detection is strictly read-only (`ZERO` auto-delete).

pub mod dedup;
pub mod error;
pub mod policy;
pub mod protection;
pub mod router;
pub mod store;

pub use dedup::{
    DuplicateCandidate, DuplicateGroup, DuplicateReport, FULL_PARTIAL_THRESHOLD_BYTES,
    PARTIAL_WINDOW_BYTES, SizeCandidateGroup, SkippedDuplicateEntry, compute_full_blake3_stream,
    compute_partial_blake3, find_duplicates, find_size_candidates,
};
pub use error::{PoolError, PoolResult};
pub use policy::{PlacementPolicy, PolicyCandidate};
pub use protection::{
    DEFAULT_MIN_REPLICAS, EnqueuedReplication, ProtectionPlanner, ProtectionPolicy,
    ProtectionSummary, ReplicationPlan, summarize_protection_status,
};
pub use router::{
    AccountSnapshot, FilePlacementRequest, PoolCapacitySummary, PoolMemberSpec, PoolSpec,
    StorageRouter, UnknownQuotaHandling,
};
pub use store::{
    PoolMemberRecord, PoolRecord, ReplicaHealthRecord, ReplicaStatus, delete_pool,
    delete_replica_health, get_pool, healthy_failure_domains, list_pool_members, list_pools,
    list_replica_health_by_status, list_replica_health_for_path, load_pool_spec,
    remove_pool_member, upsert_pool, upsert_pool_member, upsert_replica_health,
};
