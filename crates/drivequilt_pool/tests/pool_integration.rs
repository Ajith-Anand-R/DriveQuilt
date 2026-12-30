//! Integration tests for `drivequilt_pool`: placement policies, safety reserves,
//! disk-full fallback, shared-quota deduplication, failure-domain Protection Mode,
//! `SQLite` CRUD + replica health tracking, and 3-stage `BLAKE3` duplicate detection.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use drivequilt_core::{
    FailureDomain, OverwritePolicy, PoolMode, ProviderHealth, ProviderId, ProviderPath, QuotaInfo,
    QuotaStatus, VirtualPath,
};
use drivequilt_metadata::{
    AccountRecord, EntryRecord, IndexMode, IndexOptions, MetadataDb, TransferJobState,
    TransferOpKind, index_provider,
};
use drivequilt_pool::{
    AccountSnapshot, FilePlacementRequest, PlacementPolicy, PolicyCandidate, PoolError,
    PoolMemberRecord, PoolMemberSpec, PoolRecord, PoolSpec, ProtectionPlanner, ProtectionPolicy,
    ProtectionSummary, ReplicaHealthRecord, ReplicaStatus, StorageRouter, UnknownQuotaHandling,
    delete_pool, delete_replica_health, find_duplicates, find_size_candidates, get_pool,
    list_pool_members, list_pools, list_replica_health_by_status, list_replica_health_for_path,
    load_pool_spec, remove_pool_member, summarize_protection_status, upsert_pool,
    upsert_pool_member, upsert_replica_health,
};
use drivequilt_storage::{MemoryProvider, StorageProvider, StorageRegistry};
use drivequilt_testkit::{read_all_bytes, write_bytes};
use drivequilt_transfer::{TransferEngine, TransferEngineConfig};
use rand::SeedableRng;
use rand::rngs::StdRng;
use tokio_util::sync::CancellationToken;

#[allow(clippy::expect_used)]
fn pid(name: &str) -> ProviderId {
    ProviderId::new(name).expect("valid provider id")
}

#[allow(clippy::expect_used)]
fn fd(name: &str) -> FailureDomain {
    FailureDomain::new(name).expect("valid failure domain")
}

fn avail_quota(total: u64, available: u64, is_shared: bool) -> QuotaInfo {
    QuotaInfo {
        total_bytes: Some(total),
        used_bytes: Some(total.saturating_sub(available)),
        available_bytes: Some(available),
        is_shared,
        status: QuotaStatus::Available,
        retrieved_at: None,
    }
}

fn unlimited_quota() -> QuotaInfo {
    QuotaInfo {
        total_bytes: None,
        used_bytes: None,
        available_bytes: None,
        is_shared: false,
        status: QuotaStatus::Unlimited,
        retrieved_at: None,
    }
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

fn member(account: &str, priority: i32, reserve: u64, domain: Option<&str>) -> PoolMemberSpec {
    PoolMemberSpec {
        account: pid(account),
        priority,
        safety_reserve_bytes: reserve,
        failure_domain: domain.map(fd),
        residency_tags: Vec::new(),
        max_file_size_bytes: None,
        enabled: true,
    }
}

fn base_pool(policy: PlacementPolicy, members: Vec<PoolMemberSpec>) -> PoolSpec {
    PoolSpec {
        id: pid("main-pool"),
        name: "Main Pool".to_owned(),
        mode: PoolMode::IntelligentPool,
        policy,
        min_replicas: 1,
        distinct_failure_domains: true,
        members,
        unknown_quota_handling: UnknownQuotaHandling::Allow,
    }
}

fn three_member_snapshots() -> BTreeMap<ProviderId, AccountSnapshot> {
    let mut snaps = BTreeMap::new();
    let mut a = AccountSnapshot::online_writable(avail_quota(1000, 300, false));
    a.existing_paths.insert("/photos/2026".to_owned());
    snaps.insert(pid("acct-a"), a);

    let mut b = AccountSnapshot::online_writable(avail_quota(1000, 800, false));
    b.existing_paths.insert("/docs".to_owned());
    snaps.insert(pid("acct-b"), b);

    let mut c = AccountSnapshot::online_writable(avail_quota(1000, 500, false));
    c.existing_paths.insert("/photos/2026".to_owned());
    snaps.insert(pid("acct-c"), c);
    snaps
}

#[test]
fn default_policy_is_mfs_and_all_policies_select_expected_targets() {
    assert_eq!(PlacementPolicy::default(), PlacementPolicy::Mfs);

    let members = vec![
        member("acct-a", 10, 0, Some("dom-a")),
        member("acct-b", 5, 0, Some("dom-b")),
        member("acct-c", 8, 0, Some("dom-c")),
    ];
    let snaps = three_member_snapshots();
    let mut req = FilePlacementRequest::new("pic.jpg", Some(100));
    req.parent_path = Some("/photos/2026/".to_owned());

    // MFS picks acct-b (800 free).
    let d = StorageRouter::new(base_pool(PlacementPolicy::Mfs, members.clone()))
        .route(&req, &snaps)
        .expect("mfs route");
    assert_eq!(d.chosen_account, pid("acct-b"));
    assert_eq!(d.policy, "mfs");
    assert_eq!(d.rejected_candidates.len(), 2);

    // EPMFS restricts to existing /photos/2026 (acct-a=300, acct-c=500) -> picks acct-c.
    let d = StorageRouter::new(base_pool(PlacementPolicy::Epmfs, members.clone()))
        .route(&req, &snaps)
        .expect("epmfs route");
    assert_eq!(d.chosen_account, pid("acct-c"));
    assert!(d.reason.contains("existing parent path matched"));

    // LFS picks acct-a (300 free, smallest that still fits 100).
    let d = StorageRouter::new(base_pool(PlacementPolicy::Lfs, members.clone()))
        .route(&req, &snaps)
        .expect("lfs route");
    assert_eq!(d.chosen_account, pid("acct-a"));

    // EPLFS restricts to existing /photos/2026 -> picks acct-a (300 < 500).
    let d = StorageRouter::new(base_pool(PlacementPolicy::Eplfs, members.clone()))
        .route(&req, &snaps)
        .expect("eplfs route");
    assert_eq!(d.chosen_account, pid("acct-a"));

    // FF picks highest priority (acct-a priority 10).
    let d = StorageRouter::new(base_pool(PlacementPolicy::Ff, members.clone()))
        .route(&req, &snaps)
        .expect("ff route");
    assert_eq!(d.chosen_account, pid("acct-a"));

    // EPFF picks highest priority among existing /photos/2026 -> acct-a.
    let d = StorageRouter::new(base_pool(PlacementPolicy::Epff, members.clone()))
        .route(&req, &snaps)
        .expect("epff route");
    assert_eq!(d.chosen_account, pid("acct-a"));

    // EPALL multi-target returns both accounts containing /photos/2026 in priority order.
    let mut rng = StdRng::seed_from_u64(42);
    let cands = vec![
        PolicyCandidate {
            effective_free_bytes: Some(300),
            is_unlimited: false,
            priority: 10,
            has_existing_path: true,
            order_index: 0,
        },
        PolicyCandidate {
            effective_free_bytes: Some(800),
            is_unlimited: false,
            priority: 5,
            has_existing_path: false,
            order_index: 1,
        },
        PolicyCandidate {
            effective_free_bytes: Some(500),
            is_unlimited: false,
            priority: 8,
            has_existing_path: true,
            order_index: 2,
        },
    ];
    let epall_idxs = PlacementPolicy::Epall.select_all_indices_with_rng(&cands, &mut rng);
    assert_eq!(epall_idxs, vec![0, 2]);

    // RAND deterministically picks a valid candidate across multiple seeds.
    let mut seen = BTreeSet::new();
    for seed in 0..32u64 {
        let mut r = StdRng::seed_from_u64(seed);
        let d = StorageRouter::new(base_pool(PlacementPolicy::Rand, members.clone()))
            .route_with_rng(&req, &snaps, &mut r)
            .expect("rand route");
        seen.insert(d.chosen_account);
    }
    assert!(seen.len() >= 2, "rand should explore multiple candidates");

    // Existing-path policy falls back cleanly when parent path is absent everywhere.
    let mut missing_parent = FilePlacementRequest::new("new.bin", Some(50));
    missing_parent.parent_path = Some("/brand-new".to_owned());
    let fallback = StorageRouter::new(base_pool(PlacementPolicy::Epmfs, members))
        .route(&missing_parent, &snaps)
        .expect("epmfs fallback");
    assert_eq!(fallback.chosen_account, pid("acct-b"));
    assert!(fallback.reason.contains("fell back"));
}

#[test]
fn safety_reserve_and_disk_full_fallback() {
    let members = vec![
        member("gdrive-a", 10, 500, Some("google")),
        member("b2-backup", 5, 100, Some("b2")),
    ];
    let mut snaps = BTreeMap::new();
    // gdrive-a has 590 free, but 500 reserved -> only 90 effective free!
    snaps.insert(
        pid("gdrive-a"),
        AccountSnapshot::online_writable(avail_quota(1000, 590, true)),
    );
    // b2-backup has 300 free, 100 reserved -> 200 effective free!
    snaps.insert(
        pid("b2-backup"),
        AccountSnapshot::online_writable(avail_quota(1000, 300, false)),
    );

    let router = StorageRouter::new(base_pool(PlacementPolicy::Ff, members));

    // Request 100 bytes: gdrive-a (90 effective free) rejected, falls back to b2-backup.
    let decision = router
        .route(&FilePlacementRequest::new("doc.pdf", Some(100)), &snaps)
        .expect("fallback succeeds");
    assert_eq!(decision.chosen_account, pid("b2-backup"));
    assert_eq!(decision.effective_free_bytes, Some(200));
    assert!(
        decision
            .rejected_candidates
            .iter()
            .any(|r| r.account == pid("gdrive-a") && r.reason.contains("safety reserve"))
    );

    // Request 201 bytes: both fail -> NoEligibleDestination with per-account reasons.
    let err = router
        .route(&FilePlacementRequest::new("big.iso", Some(201)), &snaps)
        .expect_err("must reject when no single destination fits");
    match err {
        PoolError::NoEligibleDestination { rejections, .. } => {
            assert_eq!(rejections.len(), 2);
            assert!(rejections.iter().any(|r| r.account == pid("gdrive-a")));
            assert!(rejections.iter().any(|r| r.account == pid("b2-backup")));
        }
        other => panic!("expected NoEligibleDestination, got {other:?}"),
    }
}

#[test]
fn filters_health_readonly_tags_size_cooldown_and_unknown_quota() {
    let mut local_member = member("local-ro", 10, 0, Some("local"));
    local_member.residency_tags = vec!["local-only".to_owned()];

    let mut tagged_member = member("eu-node", 5, 0, Some("eu"));
    tagged_member.residency_tags = vec!["eu".to_owned()];
    tagged_member.max_file_size_bytes = Some(1_000);

    let members = vec![
        member("offline-a", 10, 0, Some("a")),
        local_member,
        tagged_member,
        member("cooldown-b", 10, 0, Some("b")),
        member("unknown-q", 1, 0, Some("u")),
    ];

    let mut snaps = BTreeMap::new();
    let mut off = AccountSnapshot::online_writable(avail_quota(5000, 5000, false));
    off.health = ProviderHealth::Offline {
        reason: "drive unplugged".to_owned(),
    };
    snaps.insert(pid("offline-a"), off);

    let mut ro = AccountSnapshot::online_writable(avail_quota(5000, 5000, false));
    ro.writable = false;
    snaps.insert(pid("local-ro"), ro);

    snaps.insert(
        pid("eu-node"),
        AccountSnapshot::online_writable(avail_quota(5000, 4000, false)),
    );

    let mut cool = AccountSnapshot::online_writable(avail_quota(5000, 4000, false));
    cool.cooldown_until_ms = Some(10_000);
    snaps.insert(pid("cooldown-b"), cool);

    snaps.insert(
        pid("unknown-q"),
        AccountSnapshot::online_writable(unknown_quota()),
    );

    // Reject mode blocks unknown quota when no tagged/eligible member exists.
    let mut strict_pool = base_pool(PlacementPolicy::Mfs, members.clone());
    strict_pool.unknown_quota_handling = UnknownQuotaHandling::Reject;
    let strict_router = StorageRouter::new(strict_pool);

    let mut req = FilePlacementRequest::new("huge.bin", Some(2_000));
    req.required_tags = vec!["eu".to_owned()];
    req.now_ms = Some(5_000);
    let err = strict_router.route(&req, &snaps).expect_err("must reject");
    match err {
        PoolError::NoEligibleDestination { rejections, .. } => {
            assert!(
                rejections
                    .iter()
                    .any(|r| r.account == pid("offline-a") && r.reason.contains("offline"))
            );
            assert!(
                rejections
                    .iter()
                    .any(|r| r.account == pid("eu-node") && r.reason.contains("max_file_size"))
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Without tag filter, cooldown is active at now=5000 so eu-node wins for size 500.
    let mut ok_req = FilePlacementRequest::new("small.bin", Some(500));
    ok_req.now_ms = Some(5_000);
    let d = strict_router.route(&ok_req, &snaps).expect("eu-node ok");
    assert_eq!(d.chosen_account, pid("eu-node"));

    // Unlimited quota outranks known free space on MFS.
    let mut snaps_u = BTreeMap::new();
    snaps_u.insert(
        pid("eu-node"),
        AccountSnapshot::online_writable(avail_quota(5000, 4000, false)),
    );
    snaps_u.insert(
        pid("unknown-q"),
        AccountSnapshot::online_writable(unlimited_quota()),
    );
    let mfs_u = StorageRouter::new(base_pool(
        PlacementPolicy::Mfs,
        vec![
            member("eu-node", 10, 0, Some("eu")),
            member("unknown-q", 1, 0, Some("u")),
        ],
    ));
    let d = mfs_u
        .route(&FilePlacementRequest::new("movie.mkv", Some(500)), &snaps_u)
        .expect("unlimited ok");
    assert_eq!(d.chosen_account, pid("unknown-q"));
}

#[test]
fn shared_quota_deduplicates_capacity_and_candidates() {
    let members = vec![
        member("gdrive-a", 10, 100, Some("google-a")),
        member("gdrive-b", 5, 100, Some("google-b")),
        member("local-hdd", 1, 0, Some("local")),
    ];
    let mut snaps = BTreeMap::new();
    let mut ga = AccountSnapshot::online_writable(avail_quota(15_000, 10_000, true));
    ga.shared_quota_group = Some("perm-123".to_owned());
    snaps.insert(pid("gdrive-a"), ga);

    let mut gb = AccountSnapshot::online_writable(avail_quota(15_000, 10_000, true));
    gb.shared_quota_group = Some("perm-123".to_owned());
    snaps.insert(pid("gdrive-b"), gb);

    snaps.insert(
        pid("local-hdd"),
        AccountSnapshot::online_writable(avail_quota(5_000, 4_000, false)),
    );

    let router = StorageRouter::new(base_pool(PlacementPolicy::Mfs, members));
    let cap = router.deduplicated_capacity(&snaps);
    // 15_000 (shared ONCE) + 5_000 = 20_000 (NOT 35_000!)
    assert_eq!(cap.total_bytes, 20_000);
    // (10_000 - 100) + 4_000 = 13_900 (NOT 23_800!)
    assert_eq!(cap.total_effective_free_bytes, 13_900);
    assert_eq!(cap.deduplicated_shared_groups, vec!["perm-123".to_owned()]);

    // Single-file routing deduplicates sibling gdrive-b with explicit rejection reason.
    let d = router
        .route(&FilePlacementRequest::new("report.pdf", Some(500)), &snaps)
        .expect("route ok");
    assert_eq!(d.chosen_account, pid("gdrive-a"));
    assert!(
        d.rejected_candidates
            .iter()
            .any(|r| r.account == pid("gdrive-b") && r.reason.contains("perm-123"))
    );

    // Multi-target routing skips gdrive-b after gdrive-a is selected.
    let (targets, warnings) = router
        .route_targets(
            &FilePlacementRequest::new("archive.tar", Some(500)),
            3,
            true,
            &snaps,
        )
        .expect("targets ok");
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].chosen_account, pid("gdrive-a"));
    assert_eq!(targets[1].chosen_account, pid("local-hdd"));
    assert_ne!(warnings, Vec::<String>::new());
}

#[tokio::test]
async fn protection_planner_enforces_domains_enqueues_and_executes_replicate_jobs() {
    assert!(matches!(
        ProtectionPolicy::new(1, true, OverwritePolicy::Fail),
        Err(PoolError::InvalidConfig { .. })
    ));

    let temp = tempfile::tempdir().expect("tempdir");
    let db = MetadataDb::open(temp.path().join("meta.db"), true).expect("open db");

    let primary = Arc::new(MemoryProvider::new(pid("local-main"), "Local Main").expect("mem"));
    let same_disk = Arc::new(MemoryProvider::new(pid("local-part2"), "Local Part 2").expect("mem"));
    let cloud = Arc::new(MemoryProvider::new(pid("b2-offsite"), "B2 Offsite").expect("mem"));

    let src_rel = ProviderPath::parse("important/contract.pdf").expect("path");
    let payload = b"critical signed contract payload 2026".repeat(64);
    write_bytes(primary.as_ref(), &src_rel, &payload, OverwritePolicy::Fail)
        .await
        .expect("write primary");

    let registry = Arc::new(StorageRegistry::new());
    registry.register(primary).expect("reg");
    registry.register(same_disk).expect("reg");
    registry.register(cloud.clone()).expect("reg");

    // Same failure domain ("local_disk") for local-main and local-part2; distinct ("b2") for b2-offsite.
    let pool = PoolSpec {
        id: pid("vault-pool"),
        name: "Vault Pool".to_owned(),
        mode: PoolMode::Protection,
        policy: PlacementPolicy::Mfs,
        min_replicas: 2,
        distinct_failure_domains: true,
        members: vec![
            member("local-main", 10, 0, Some("local_disk")),
            member("local-part2", 9, 0, Some("local_disk")),
            member("b2-offsite", 5, 0, Some("b2")),
        ],
        unknown_quota_handling: UnknownQuotaHandling::Allow,
    };

    let mut snaps = BTreeMap::new();
    snaps.insert(
        pid("local-main"),
        AccountSnapshot::online_writable(avail_quota(100_000, 90_000, false)),
    );
    snaps.insert(
        pid("local-part2"),
        AccountSnapshot::online_writable(avail_quota(100_000, 99_000, false)),
    );
    snaps.insert(
        pid("b2-offsite"),
        AccountSnapshot::online_writable(avail_quota(100_000, 50_000, false)),
    );

    let planner = ProtectionPlanner::new(
        StorageRouter::new(pool.clone()),
        ProtectionPolicy::new(2, true, OverwritePolicy::Fail).expect("valid policy"),
    );

    let src_vp = VirtualPath::from_parts(&pid("local-main"), &src_rel);
    let enqueued = planner
        .enqueue_replication(
            &db,
            "/important/contract.pdf",
            &src_vp,
            &src_rel,
            Some(payload.len() as u64),
            &snaps,
        )
        .await
        .expect("enqueue ok");

    // Must skip local-part2 (same failure domain) and pick b2-offsite.
    assert!(enqueued.plan.is_fully_protected());
    assert_eq!(enqueued.plan.targets.len(), 1);
    assert_eq!(enqueued.plan.targets[0].chosen_account, pid("b2-offsite"));
    assert_eq!(enqueued.jobs.len(), 1);
    assert_eq!(enqueued.jobs[0].op_kind, TransferOpKind::Replicate);

    // Execute the queued Replicate job via TransferEngine and verify byte-exact copy.
    let engine = TransferEngine::new(db.clone(), registry, TransferEngineConfig::default());
    let cancel = CancellationToken::new();
    let summary = engine
        .run_until_idle(&cancel, None)
        .await
        .expect("transfer run ok");
    assert_eq!(summary.completed, 1);
    let job_after = db
        .get_transfer_job(enqueued.jobs[0].id.clone())
        .await
        .expect("get job")
        .expect("job exists");
    assert_eq!(job_after.state, TransferJobState::Completed);
    assert_eq!(
        read_all_bytes(cloud.as_ref(), &src_rel)
            .await
            .expect("read replica"),
        payload
    );

    // Requesting 3 distinct failure domains when only 2 exist warns explicitly & fails strict plan.
    let planner3 = ProtectionPlanner::new(
        StorageRouter::new(pool),
        ProtectionPolicy::new(3, true, OverwritePolicy::Fail).expect("valid"),
    );
    let plan3 = planner3
        .plan(
            "/important/contract.pdf",
            &src_vp,
            Some(payload.len() as u64),
            &snaps,
        )
        .expect("best-effort plan");
    assert_eq!(plan3.achievable_replicas, 2);
    assert!(!plan3.is_fully_protected());
    assert_ne!(plan3.warnings, Vec::<String>::new());
    assert!(matches!(
        planner3.plan_strict(
            "/important/contract.pdf",
            &src_vp,
            Some(payload.len() as u64),
            &snaps,
        ),
        Err(PoolError::InsufficientFailureDomains {
            required: 3,
            available: 2,
            ..
        })
    ));

    db.close().await.expect("close db");
}

#[allow(clippy::expect_used)]
async fn seed_indexed_pair(db: &MetadataDb) -> (String, String, i64, i64) {
    let p1 = MemoryProvider::new(pid("alpha"), "Alpha").expect("mem");
    let p2 = MemoryProvider::new(pid("beta"), "Beta").expect("mem");
    let rel = ProviderPath::parse("file.txt").expect("path");
    write_bytes(&p1, &rel, b"hello", OverwritePolicy::Fail)
        .await
        .expect("w1");
    write_bytes(&p2, &rel, b"hello", OverwritePolicy::Fail)
        .await
        .expect("w2");
    let cancel = CancellationToken::new();
    index_provider(
        db,
        &p1,
        &ProviderPath::root(),
        &IndexOptions::default(),
        &cancel,
    )
    .await
    .expect("idx1");
    index_provider(
        db,
        &p2,
        &ProviderPath::root(),
        &IndexOptions::default(),
        &cancel,
    )
    .await
    .expect("idx2");

    let accounts = db.list_accounts().await.expect("accounts");
    let a1 = accounts
        .iter()
        .find(|a| a.label == "alpha")
        .expect("a1")
        .id
        .clone();
    let a2 = accounts
        .iter()
        .find(|a| a.label == "beta")
        .expect("a2")
        .id
        .clone();
    let e1 = db
        .list_children_offline("alpha".to_owned(), "/".to_owned(), false, 10, 0)
        .await
        .expect("e1")[0]
        .id;
    let e2 = db
        .list_children_offline("beta".to_owned(), "/".to_owned(), false, 10, 0)
        .await
        .expect("e2")[0]
        .id;
    (a1, a2, e1, e2)
}

#[allow(clippy::expect_used)]
async fn verify_replica_health_roundtrip(
    db: &MetadataDb,
    a1_id: &str,
    a2_id: &str,
    e1: i64,
    e2: i64,
) {
    let r1 = ReplicaHealthRecord {
        pool_id: "family-pool".to_owned(),
        pool_path: "/file.txt".to_owned(),
        entry_id: e1,
        account_id: a1_id.to_owned(),
        failure_domain: Some(fd("local_disk")),
        status: ReplicaStatus::Healthy,
        last_verified_blake3: Some(blake3::hash(b"hello").to_hex().to_string()),
        last_verified_at: Some(2_000),
        error_message: None,
    };
    let mut r2 = ReplicaHealthRecord {
        pool_id: "family-pool".to_owned(),
        pool_path: "/file.txt".to_owned(),
        entry_id: e2,
        account_id: a2_id.to_owned(),
        failure_domain: Some(fd("cloud_b2")),
        status: ReplicaStatus::Pending,
        last_verified_blake3: None,
        last_verified_at: None,
        error_message: None,
    };
    upsert_replica_health(db, r1).await.expect("r1");
    upsert_replica_health(db, r2.clone()).await.expect("r2");

    let rows = list_replica_health_for_path(db, "family-pool".to_owned(), "/file.txt".to_owned())
        .await
        .expect("list rows");
    assert_eq!(
        summarize_protection_status(&rows, 2, true),
        ProtectionSummary::Syncing
    );
    assert_eq!(
        list_replica_health_by_status(db, ReplicaStatus::Pending)
            .await
            .expect("pending")
            .len(),
        1
    );

    r2.status = ReplicaStatus::Healthy;
    upsert_replica_health(db, r2).await.expect("r2 healthy");
    let rows = list_replica_health_for_path(db, "family-pool".to_owned(), "/file.txt".to_owned())
        .await
        .expect("list rows 2");
    assert_eq!(
        summarize_protection_status(&rows, 2, true),
        ProtectionSummary::Healthy
    );

    let mut degraded = rows.clone();
    degraded[1].failure_domain = Some(fd("local_disk"));
    assert_eq!(
        summarize_protection_status(&degraded, 2, true),
        ProtectionSummary::Degraded
    );
}

#[tokio::test]
async fn sqlite_store_crud_and_replica_health_tracking() {
    let temp = tempfile::tempdir().expect("tempdir");
    let db = MetadataDb::open(temp.path().join("store.db"), true).expect("open db");
    let (a1_id, a2_id, e1, e2) = seed_indexed_pair(&db).await;

    let pool = PoolRecord {
        id: "family-pool".to_owned(),
        name: "Family Pool".to_owned(),
        mode: PoolMode::Protection,
        policy: PlacementPolicy::Epmfs,
        min_replicas: 2,
        distinct_failure_domains: true,
        created_at: 1_000,
        updated_at: 1_000,
    };
    upsert_pool(&db, pool.clone()).await.expect("upsert pool");
    assert_eq!(
        get_pool(&db, "family-pool".to_owned())
            .await
            .expect("get")
            .expect("present"),
        pool
    );
    assert_eq!(list_pools(&db).await.expect("list").len(), 1);

    upsert_pool_member(
        &db,
        PoolMemberRecord {
            pool_id: "family-pool".to_owned(),
            account_id: a1_id.clone(),
            priority: 10,
            safety_reserve_bytes: 1_024,
            failure_domain: Some(fd("local_disk")),
            residency_tags: vec!["fast".to_owned()],
            max_file_size_bytes: None,
            enabled: true,
            added_at: 1_001,
        },
    )
    .await
    .expect("m1");
    upsert_pool_member(
        &db,
        PoolMemberRecord {
            pool_id: "family-pool".to_owned(),
            account_id: a2_id.clone(),
            priority: 5,
            safety_reserve_bytes: 2_048,
            failure_domain: Some(fd("cloud_b2")),
            residency_tags: vec!["offsite".to_owned()],
            max_file_size_bytes: Some(10_000),
            enabled: true,
            added_at: 1_002,
        },
    )
    .await
    .expect("m2");
    assert_eq!(
        list_pool_members(&db, "family-pool".to_owned())
            .await
            .expect("members")
            .len(),
        2
    );

    let spec = load_pool_spec(&db, "family-pool".to_owned())
        .await
        .expect("load spec");
    assert_eq!(spec.policy, PlacementPolicy::Epmfs);
    assert_eq!(spec.members.len(), 2);
    assert_eq!(spec.members[0].account, pid("alpha"));

    verify_replica_health_roundtrip(&db, &a1_id, &a2_id, e1, e2).await;

    assert!(
        delete_replica_health(&db, "family-pool".to_owned(), "/file.txt".to_owned(), e2)
            .await
            .expect("del replica")
    );
    assert!(
        remove_pool_member(&db, "family-pool".to_owned(), a2_id)
            .await
            .expect("rm member")
    );
    assert!(
        delete_pool(&db, "family-pool".to_owned())
            .await
            .expect("del pool")
    );
    assert!(
        get_pool(&db, "family-pool".to_owned())
            .await
            .expect("get")
            .is_none()
    );

    db.close().await.expect("close db");
}

#[allow(clippy::expect_used)]
async fn seed_dedup_fixtures(
    db: &MetadataDb,
    p_a: &Arc<MemoryProvider>,
    p_b: &Arc<MemoryProvider>,
    small_dup: &[u8],
    large_base: &[u8],
    cancel: &CancellationToken,
) {
    let mut small_diff = small_dup.to_vec();
    small_diff[10] ^= 0xFF;
    let mut sneaky_diff = large_base.to_vec();
    sneaky_diff[70_000] ^= 0x01;
    let mut head_diff = large_base.to_vec();
    head_diff[0] ^= 0x01;

    let files_a: [(&str, &[u8]); 4] = [
        ("small_a.bin", small_dup),
        ("large_orig.dat", large_base),
        ("large_head_diff.dat", &head_diff),
        ("empty1.txt", b""),
    ];
    let files_b: [(&str, &[u8]); 5] = [
        ("small_b.bin", small_dup),
        ("small_diff.bin", &small_diff),
        ("large_copy.dat", large_base),
        ("large_sneaky_diff.dat", &sneaky_diff),
        ("empty2.txt", b""),
    ];
    for (name, data) in files_a {
        write_bytes(
            p_a.as_ref(),
            &ProviderPath::parse(name).expect("p"),
            data,
            OverwritePolicy::Fail,
        )
        .await
        .expect("wa");
    }
    for (name, data) in files_b {
        write_bytes(
            p_b.as_ref(),
            &ProviderPath::parse(name).expect("p"),
            data,
            OverwritePolicy::Fail,
        )
        .await
        .expect("wb");
    }

    let opts = IndexOptions {
        mode: IndexMode::Shallow,
        ..IndexOptions::default()
    };
    index_provider(db, p_a.as_ref(), &ProviderPath::root(), &opts, cancel)
        .await
        .expect("idx a");
    index_provider(db, p_b.as_ref(), &ProviderPath::root(), &opts, cancel)
        .await
        .expect("idx b");

    let now_ms = 1_700_000_000_000i64;
    db.upsert_account(AccountRecord {
        id: "offline-acct-id".to_owned(),
        provider_kind: "memory".to_owned(),
        label: "offline-ghost".to_owned(),
        display_name: "Offline Ghost".to_owned(),
        root_locator: "mem://ghost".to_owned(),
        volume_uuid: None,
        capabilities: p_a.capabilities(),
        quota_total: None,
        quota_used: None,
        quota_shared: false,
        health_state: "offline".to_owned(),
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: now_ms,
    })
    .await
    .expect("ghost acct");
    db.upsert_entries_batch(vec![EntryRecord {
        id: 0,
        account_id: "offline-acct-id".to_owned(),
        native_id: None,
        parent_key: "/".to_owned(),
        name: "ghost_small.bin".to_owned(),
        name_folded: "ghost_small.bin".to_owned(),
        logical_path: "/ghost_small.bin".to_owned(),
        entry_kind: "file".to_owned(),
        size_bytes: Some(small_dup.len() as u64),
        mime_type: None,
        extension: Some("bin".to_owned()),
        modified_at: Some(now_ms),
        checksum_kind: None,
        checksum_value: None,
        is_trashed: false,
        is_shared: false,
        indexed_at: now_ms,
    }])
    .await
    .expect("ghost entry");
}

#[tokio::test]
async fn dedup_three_stage_distinguishes_true_duplicates_from_false_positives() {
    let temp = tempfile::tempdir().expect("tempdir");
    let db = MetadataDb::open(temp.path().join("dedup.db"), true).expect("open db");

    let p_a = Arc::new(MemoryProvider::new(pid("src-a"), "Src A").expect("mem"));
    let p_b = Arc::new(MemoryProvider::new(pid("src-b"), "Src B").expect("mem"));
    let small_dup = b"identical small payload!".repeat(20);
    let large_size = 300 * 1024usize;
    let large_base: Vec<u8> = (0..large_size)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    let cancel = CancellationToken::new();
    seed_dedup_fixtures(&db, &p_a, &p_b, &small_dup, &large_base, &cancel).await;

    let stage1 = find_size_candidates(&db).await.expect("stage1");
    assert_eq!(stage1.len(), 2);

    let registry = StorageRegistry::new();
    registry.register(p_a.clone()).expect("reg a");
    registry.register(p_b.clone()).expect("reg b");

    let report = find_duplicates(&db, &registry, &cancel)
        .await
        .expect("find duplicates");

    assert_eq!(report.size_candidate_groups, 2);
    assert_eq!(report.partial_candidate_groups, 2);
    assert_eq!(report.confirmed_groups.len(), 2);
    assert_eq!(report.skipped_entries.len(), 1);
    assert_eq!(
        report.skipped_entries[0].entry.account_label,
        "offline-ghost"
    );

    let expected_confirmed = (small_dup.len() as u64) + (large_size as u64);
    let expected_upper = (3 * small_dup.len() as u64) + (3 * large_size as u64);
    assert_eq!(report.confirmed_reclaimable_bytes, expected_confirmed);
    assert_eq!(report.upper_bound_reclaimable_bytes, expected_upper);
    assert!(report.upper_bound_reclaimable_bytes > report.confirmed_reclaimable_bytes);
    assert!(report.safety_note.contains("never deletes"));

    // Verify ZERO files were auto-deleted.
    for (prov, name) in [
        (&p_a, "small_a.bin"),
        (&p_b, "small_b.bin"),
        (&p_a, "large_orig.dat"),
        (&p_b, "large_copy.dat"),
        (&p_b, "large_sneaky_diff.dat"),
    ] {
        assert!(
            prov.exists(&ProviderPath::parse(name).expect("p"))
                .await
                .expect("ex")
        );
    }

    db.close().await.expect("close db");
}
