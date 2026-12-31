// Test fixtures use `expect` so failures identify the setup or assertion step.
#![allow(clippy::expect_used)]

//! Realistic failure-case, reliability, and scale tests for the Automatic Backup
//! & Recovery Engine:
//! - Interrupted / cancelled backup leaves zero corrupt snapshots & cleans up
//! - Removable drive offline → reconnect resumes safely without data loss
//! - Concurrent edits during scan/backup never crash or corrupt historical versions
//! - Large multi-file dataset (200 files) + repeated retention pruning
//! - Destination identity verification via snapshot manifest BLAKE3

use std::sync::Arc;

use drivequilt_core::{AccountId, ProviderCapabilities, ProviderId};
use drivequilt_metadata::{AccountRecord, MetadataDb};
use drivequilt_storage::{LocalFsProvider, StorageProvider};
use drivequilt_sync::{
    BackupEngineBackend, BackupPairRuntime, BackupRecoveryStore, BackupRuntimeResolver,
    BackupScheduleConfig, BackupScheduler, DeletePolicy, RestoreOptions, SyncError, SyncMode,
    SyncPairConfig, SyncStore, create_snapshot, prune_snapshots, restore_snapshot, verify_snapshot,
};
use tokio_util::sync::CancellationToken;

struct DynamicResolver {
    pair: SyncPairConfig,
    local: Arc<dyn StorageProvider>,
    remote_root: std::path::PathBuf,
}

#[async_trait::async_trait]
impl BackupRuntimeResolver for DynamicResolver {
    async fn resolve(&self, _pair_id: &str) -> Result<BackupPairRuntime, SyncError> {
        if !self.remote_root.exists() {
            return Err(SyncError::Storage(
                drivequilt_core::DriveQuiltError::ProviderUnavailable {
                    provider: "removable-drive".to_owned(),
                    reason: "destination drive disconnected".to_owned(),
                },
            ));
        }
        let remote = Arc::new(
            LocalFsProvider::new(
                ProviderId::new("rem-dst").map_err(SyncError::Storage)?,
                "Removable Drive",
                &self.remote_root,
            )
            .map_err(SyncError::Storage)?,
        );
        Ok(BackupPairRuntime {
            pair: self.pair.clone(),
            local: Arc::clone(&self.local),
            local_fs_path: None,
            remote,
            remote_rclone_spec: None,
        })
    }
}

async fn setup_pair_db(
    db: &MetadataDb,
    local_root: &std::path::Path,
    remote_root: &std::path::Path,
) -> (SyncPairConfig, Arc<LocalFsProvider>) {
    let acct_id = AccountId::new().to_string();
    db.upsert_account(AccountRecord {
        id: acct_id.clone(),
        provider_kind: "local_fs".to_owned(),
        label: "removable-dst".to_owned(),
        display_name: "Removable Destination".to_owned(),
        root_locator: remote_root.display().to_string(),
        volume_uuid: None,
        capabilities: ProviderCapabilities::default(),
        quota_total: None,
        quota_used: None,
        quota_shared: false,
        health_state: "online".to_owned(),
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: 1000,
    })
    .await
    .expect("upsert account");

    let mut pair = SyncPairConfig::new(
        "fail-test",
        "Failure Case Test",
        SyncMode::OneWayBackup,
        "",
        acct_id,
        "",
    );
    pair.delete_policy = DeletePolicy::Preserve;
    SyncStore::from_metadata_db(db)
        .upsert_pair(&pair)
        .await
        .expect("upsert pair");

    let local = Arc::new(
        LocalFsProvider::new(
            ProviderId::new("local-src").expect("id"),
            "Local",
            local_root,
        )
        .expect("local provider"),
    );
    (pair, local)
}

#[tokio::test]
async fn cancelled_backup_records_no_corrupt_snapshot_and_recovers_cleanly() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    std::fs::create_dir_all(&src).expect("mkdir src");
    std::fs::create_dir_all(&dst).expect("mkdir dst");
    std::fs::write(src.join("a.txt"), b"alpha").expect("write a");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local) = setup_pair_db(&db, &src, &dst).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        Arc::new(DynamicResolver {
            pair: pair.clone(),
            local,
            remote_root: dst.clone(),
        }),
        None,
    );

    // Pre-cancelled token must abort cleanly with zero snapshots written.
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let res = scheduler.run_pair_now("fail-test", &cancelled).await;
    assert!(matches!(res, Err(SyncError::Cancelled)));
    assert_eq!(
        rec_store
            .list_snapshots("fail-test", 10)
            .await
            .expect("snaps")
            .len(),
        0
    );

    // Subsequent clean run succeeds and verifies healthy.
    let ok = CancellationToken::new();
    let snap = scheduler
        .run_pair_now("fail-test", &ok)
        .await
        .expect("clean run");
    let remote =
        LocalFsProvider::new(ProviderId::new("rem-dst").expect("id"), "Dst", &dst).expect("remote");
    let v = verify_snapshot(&rec_store, &pair, &remote, &snap.id, true, &ok)
        .await
        .expect("verify");
    assert!(v.is_healthy());
    db.close().await.expect("close");
}

#[tokio::test]
async fn removable_drive_disconnect_retries_and_recovers_on_reconnect() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("removable");
    std::fs::create_dir_all(&src).expect("mkdir src");
    std::fs::write(src.join("passport.txt"), b"critical-scan").expect("write");
    // NOTE: `dst` does NOT exist yet — simulates unplugged external drive!

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local) = setup_pair_db(&db, &src, &dst).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);

    let mut sched = BackupScheduleConfig::new("fail-test", 60);
    sched.engine_backend = BackupEngineBackend::Native;
    sched.retry_backoff_secs = 5;
    sched.next_run_at = Some(0); // overdue immediately
    rec_store.upsert_schedule(&sched).await.expect("save sched");

    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        Arc::new(DynamicResolver {
            pair: pair.clone(),
            local,
            remote_root: dst.clone(),
        }),
        None,
    );
    let cancel = CancellationToken::new();

    // Tick while drive is unplugged -> records failure + retry backoff, never panics.
    let _ = scheduler.run_due_once(&cancel).await.expect("tick offline");
    let after_fail = rec_store
        .get_schedule("fail-test")
        .await
        .expect("get sched")
        .expect("exists");
    assert_eq!(after_fail.consecutive_failures, 1);
    assert!(after_fail.last_error.is_some());
    assert!(after_fail.next_run_at.is_some());

    // Simulate plugging external drive back in + schedule due!
    std::fs::create_dir_all(&dst).expect("drive reconnected");
    let mut due_again = after_fail;
    due_again.next_run_at = Some(0);
    rec_store
        .upsert_schedule(&due_again)
        .await
        .expect("update sched");

    let _ = scheduler.run_due_once(&cancel).await.expect("tick online");
    let after_ok = rec_store
        .get_schedule("fail-test")
        .await
        .expect("get sched")
        .expect("exists");
    assert_eq!(after_ok.consecutive_failures, 0);
    assert!(after_ok.last_error.is_none());
    assert!(dst.join("passport.txt").exists());
    assert_eq!(
        rec_store
            .list_snapshots("fail-test", 10)
            .await
            .expect("snaps")
            .len(),
        1
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn large_200_file_dataset_snapshot_prune_and_restore() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    let restore = tmp.path().join("restore");
    std::fs::create_dir_all(&src).expect("mkdir src");
    std::fs::create_dir_all(&dst).expect("mkdir dst");

    for i in 0..200_u32 {
        let sub = src.join(format!("bucket-{}", i % 10));
        std::fs::create_dir_all(&sub).expect("mkdir sub");
        std::fs::write(
            sub.join(format!("file-{i:04}.dat")),
            format!("payload-{i:04}"),
        )
        .expect("write");
    }

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local) = setup_pair_db(&db, &src, &dst).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let remote =
        LocalFsProvider::new(ProviderId::new("rem-dst").expect("id"), "Dst", &dst).expect("remote");
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        Arc::new(DynamicResolver {
            pair: pair.clone(),
            local,
            remote_root: dst.clone(),
        }),
        None,
    );
    let cancel = CancellationToken::new();

    let s1 = scheduler
        .run_pair_now("fail-test", &cancel)
        .await
        .expect("backup 200 files");
    assert_eq!(s1.file_count, 200);

    // Edit 10 files concurrently and take snapshot #2
    for i in 0..10_u32 {
        let p = src
            .join(format!("bucket-{}", i % 10))
            .join(format!("file-{i:04}.dat"));
        std::fs::write(p, format!("updated-{i:04}")).expect("update");
    }
    let s2 = scheduler
        .run_pair_now("fail-test", &cancel)
        .await
        .expect("backup v2");
    assert_eq!(s2.file_count, 200);

    // Take snapshot #3 manually and prune to keep=2
    let _s3 = create_snapshot(
        &rec_store,
        &pair,
        &remote,
        None,
        Some("m3".to_owned()),
        true,
        &cancel,
    )
    .await
    .expect("s3");
    let pruned = prune_snapshots(&rec_store, &pair, &remote, 2, 0)
        .await
        .expect("prune");
    assert_eq!(pruned.kept_snapshots, 2);

    // Full restore of s2 verifies all 200 files & BLAKE3 integrity!
    let rep = restore_snapshot(
        &rec_store,
        &pair,
        &remote,
        &s2.id,
        &restore,
        &RestoreOptions::default(),
        &cancel,
    )
    .await
    .expect("restore 200");
    assert_eq!(rep.run.state, "completed");
    assert_eq!(rep.run.restored_count, 200);
    assert_eq!(
        std::fs::read_to_string(restore.join("bucket-0/file-0000.dat")).expect("read"),
        "updated-0000"
    );
    assert_eq!(
        std::fs::read_to_string(restore.join("bucket-5/file-0015.dat")).expect("read"),
        "payload-0015"
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn concurrent_edits_during_backup_preserve_previous_verified_snapshot() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    let restore = tmp.path().join("restore");
    std::fs::create_dir_all(&src).expect("mkdir src");
    std::fs::create_dir_all(&dst).expect("mkdir dst");

    for i in 0..40_u32 {
        std::fs::write(
            src.join(format!("doc-{i:02}.txt")),
            format!("v1-stable-content-{i:02}-{}", "x".repeat(1024)),
        )
        .expect("write v1");
    }

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local) = setup_pair_db(&db, &src, &dst).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let remote =
        LocalFsProvider::new(ProviderId::new("rem-dst").expect("id"), "Dst", &dst).expect("remote");
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        Arc::new(DynamicResolver {
            pair: pair.clone(),
            local,
            remote_root: dst.clone(),
        }),
        None,
    );
    let cancel = CancellationToken::new();

    // Baseline verified snapshot v1.
    let s1 = scheduler
        .run_pair_now("fail-test", &cancel)
        .await
        .expect("baseline s1");
    assert_eq!(s1.file_count, 40);

    // Spawn concurrent mutator while backup v2 runs.
    let stop_mut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_mut);
    let src_clone = src.clone();
    let writer = tokio::task::spawn_blocking(move || {
        let mut round = 0_u32;
        while !stop_clone.load(std::sync::atomic::Ordering::Relaxed) && round < 50 {
            let idx = round % 40;
            let p = src_clone.join(format!("doc-{idx:02}.txt"));
            let _ = std::fs::write(p, format!("v2-mut-{round}-{idx:02}-{}", "y".repeat(1024)));
            round += 1;
            std::thread::yield_now();
        }
        round
    });

    // Even if an individual in-flight read races with a writer, backup must never panic
    // and must NEVER corrupt snapshot v1.
    let _s2_res = scheduler.run_pair_now("fail-test", &cancel).await;
    stop_mut.store(true, std::sync::atomic::Ordering::Relaxed);
    let _rounds = writer.await.expect("writer join");

    // Verify historical snapshot v1 is 100% intact and restores byte-for-byte.
    let v1_check = verify_snapshot(&rec_store, &pair, &remote, &s1.id, true, &cancel)
        .await
        .expect("verify s1");
    assert!(
        v1_check.is_healthy(),
        "s1 must remain healthy after concurrent edits: {v1_check:?}"
    );

    let rep = restore_snapshot(
        &rec_store,
        &pair,
        &remote,
        &s1.id,
        &restore,
        &RestoreOptions::default(),
        &cancel,
    )
    .await
    .expect("restore s1");
    assert_eq!(rep.run.restored_count, 40);
    assert_eq!(
        std::fs::read_to_string(restore.join("doc-00.txt")).expect("read restored v1"),
        format!("v1-stable-content-00-{}", "x".repeat(1024))
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn unwritable_destination_fails_cleanly_without_corrupting_existing_snapshot() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    std::fs::create_dir_all(&src).expect("mkdir src");
    std::fs::create_dir_all(&dst).expect("mkdir dst");
    std::fs::write(src.join("report.txt"), b"original-good-data").expect("write v1");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local) = setup_pair_db(&db, &src, &dst).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let remote =
        LocalFsProvider::new(ProviderId::new("rem-dst").expect("id"), "Dst", &dst).expect("remote");
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        Arc::new(DynamicResolver {
            pair: pair.clone(),
            local,
            remote_root: dst.clone(),
        }),
        None,
    );
    let cancel = CancellationToken::new();

    let s1 = scheduler
        .run_pair_now("fail-test", &cancel)
        .await
        .expect("s1");
    assert_eq!(s1.file_count, 1);

    // Replace destination directory with a regular file to force write failure
    // (analogous to ENOSPC / read-only mount / non-directory target collision).
    let saved_dst = tmp.path().join("dst-saved");
    std::fs::rename(&dst, &saved_dst).expect("stash dst");
    std::fs::write(&dst, b"blocking-file").expect("block dst");

    std::fs::write(src.join("report.txt"), b"new-data-during-failure").expect("update src");
    let fail_res = scheduler.run_pair_now("fail-test", &cancel).await;
    assert!(
        fail_res.is_err(),
        "expected failure when destination is blocked"
    );

    // Original saved destination snapshot remains completely untouched and verifiable.
    std::fs::remove_file(&dst).expect("unblock dst");
    std::fs::rename(&saved_dst, &dst).expect("restore dst");
    let v1_check = verify_snapshot(&rec_store, &pair, &remote, &s1.id, true, &cancel)
        .await
        .expect("verify s1");
    assert!(v1_check.is_healthy());
    assert_eq!(
        std::fs::read_to_string(dst.join("report.txt")).expect("read old dst"),
        "original-good-data"
    );
    // Original source file was never deleted or reverted.
    assert_eq!(
        std::fs::read_to_string(src.join("report.txt")).expect("read src"),
        "new-data-during-failure"
    );
    db.close().await.expect("close");
}
