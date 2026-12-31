// Test fixtures use `expect` so failures identify the setup or assertion step.
#![allow(clippy::expect_used)]

//! End-to-end integration tests for the Automatic Backup & Recovery Engine:
//! schedules, immutable snapshots, deep BLAKE3 verification, corruption detection,
//! safe retention pruning, full/selective restore, path-traversal defense, and
//! scheduler retry/watch/guard supervision.

use std::sync::Arc;

use drivequilt_core::{AccountId, ProviderCapabilities, ProviderId};
use drivequilt_metadata::{AccountRecord, MetadataDb};
use drivequilt_storage::{LocalFsProvider, StorageProvider};
use drivequilt_sync::{
    BackupEngineBackend, BackupPairRuntime, BackupRecoveryStore, BackupRuntimeResolver,
    BackupScheduleConfig, BackupScheduler, DeletePolicy, RestoreConflictMode, RestoreOptions,
    SyncError, SyncMode, SyncPairConfig, SyncStore, create_snapshot, prune_snapshots,
    restore_snapshot, validate_safe_rel_path, verify_snapshot,
};
use tokio_util::sync::CancellationToken;

struct TestResolver {
    pair: SyncPairConfig,
    local: Arc<dyn StorageProvider>,
    remote: Arc<dyn StorageProvider>,
}

#[async_trait::async_trait]
impl BackupRuntimeResolver for TestResolver {
    async fn resolve(&self, _pair_id: &str) -> Result<BackupPairRuntime, SyncError> {
        Ok(BackupPairRuntime {
            pair: self.pair.clone(),
            local: Arc::clone(&self.local),
            local_fs_path: None,
            remote: Arc::clone(&self.remote),
            remote_rclone_spec: None,
        })
    }
}

async fn setup_pair(
    db: &MetadataDb,
    local_root: &std::path::Path,
    remote_root: &std::path::Path,
) -> (SyncPairConfig, Arc<LocalFsProvider>, Arc<LocalFsProvider>) {
    let acct_id = AccountId::new().to_string();
    db.upsert_account(AccountRecord {
        id: acct_id.clone(),
        provider_kind: "local_fs".to_owned(),
        label: "backup-remote".to_owned(),
        display_name: "Backup Remote".to_owned(),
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
        "docs-auto",
        "Docs Auto Backup",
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
    let remote = Arc::new(
        LocalFsProvider::new(
            ProviderId::new("remote-dst").expect("id"),
            "Remote",
            remote_root,
        )
        .expect("remote provider"),
    );
    (pair, local, remote)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn backup_snapshot_verify_bitrot_prune_and_restore_end_to_end() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let local_dir = tmp.path().join("src");
    let remote_dir = tmp.path().join("remote");
    let restore_dir = tmp.path().join("restore");
    std::fs::create_dir_all(local_dir.join("docs/2026")).expect("mkdir src");
    std::fs::create_dir_all(&remote_dir).expect("mkdir remote");

    std::fs::write(local_dir.join("docs/2026/report.txt"), b"important-v1").expect("write");
    std::fs::write(local_dir.join("notes.md"), b"notes-content").expect("write notes");
    std::fs::write(local_dir.join("scratch.tmp"), b"ignored").expect("write tmp");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (mut pair, local, remote) = setup_pair(&db, &local_dir, &remote_dir).await;
    pair.ignore_patterns = vec!["*.tmp".to_owned()];
    SyncStore::from_metadata_db(&db)
        .upsert_pair(&pair)
        .await
        .expect("update pair");

    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let resolver = Arc::new(TestResolver {
        pair: pair.clone(),
        local,
        remote: remote.clone(),
    });
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        resolver,
        None,
    );

    // Schedule due immediately with verification enabled and keep=2
    let mut sched = BackupScheduleConfig::new("docs-auto", 60);
    sched.engine_backend = BackupEngineBackend::Native;
    sched.verify_after_backup = true;
    sched.retention_keep_versions = 2;
    sched.watch_enabled = true;
    sched.debounce_secs = 0;
    sched.next_run_at = Some(0);
    rec_store.upsert_schedule(&sched).await.expect("save sched");

    let cancel = CancellationToken::new();
    let ran = scheduler.run_due_once(&cancel).await.expect("run due");
    assert_eq!(ran, vec!["docs-auto"]);

    let snaps = rec_store
        .list_snapshots("docs-auto", 10)
        .await
        .expect("snaps");
    assert_eq!(snaps.len(), 1);
    assert_eq!(snaps[0].file_count, 2);
    assert!(snaps[0].verified_at.is_some());
    assert!(remote_dir.join("docs/2026/report.txt").exists());
    assert!(!remote_dir.join("scratch.tmp").exists());

    // Debounced watcher trigger creates snapshot #2
    std::fs::write(local_dir.join("extra.txt"), b"added-by-watch").expect("write extra");
    scheduler.notify_change("docs-auto").await;
    let ran2 = scheduler.run_due_once(&cancel).await.expect("run watched");
    assert_eq!(ran2, vec!["docs-auto"]);
    assert_eq!(
        rec_store
            .list_snapshots("docs-auto", 10)
            .await
            .expect("snaps2")
            .len(),
        2
    );

    // Snapshot #3 triggers retention pruning to keep=2
    let _snap3 = create_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        None,
        Some("manual-3".to_owned()),
        true,
        &cancel,
    )
    .await
    .expect("snap3");
    let pruned = prune_snapshots(&rec_store, &pair, remote.as_ref(), 2, 0)
        .await
        .expect("prune");
    assert_eq!(pruned.kept_snapshots, 2);
    assert_eq!(pruned.pruned_snapshot_ids.len(), 1);

    // Selective restore dry-run creates zero files
    let latest_id = rec_store
        .list_snapshots("docs-auto", 1)
        .await
        .expect("latest")[0]
        .id
        .clone();
    let preview = restore_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        &latest_id,
        &restore_dir,
        &RestoreOptions {
            path_filter: Some("docs/2026".to_owned()),
            conflict_mode: RestoreConflictMode::Rename,
            dry_run: true,
            verify_blake3: true,
            timestamp_label: Some("20261231-000000Z".to_owned()),
        },
        &cancel,
    )
    .await
    .expect("preview restore");
    assert_eq!(preview.run.restored_count, 1);
    assert!(!restore_dir.exists());

    // Actual selective restore writes & verifies BLAKE3
    let restored = restore_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        &latest_id,
        &restore_dir,
        &RestoreOptions {
            path_filter: Some("docs/2026".to_owned()),
            conflict_mode: RestoreConflictMode::Rename,
            dry_run: false,
            verify_blake3: true,
            timestamp_label: Some("20261231-000000Z".to_owned()),
        },
        &cancel,
    )
    .await
    .expect("restore");
    assert_eq!(restored.run.state, "completed");
    assert_eq!(restored.run.restored_count, 1);
    assert_eq!(
        std::fs::read(restore_dir.join("docs/2026/report.txt")).expect("read restored"),
        b"important-v1"
    );

    // Re-restoring with Rename keeps original untouched and creates .restored- copy
    std::fs::write(restore_dir.join("docs/2026/report.txt"), b"local-edit").expect("edit");
    let renamed = restore_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        &latest_id,
        &restore_dir,
        &RestoreOptions {
            path_filter: Some("docs/2026".to_owned()),
            conflict_mode: RestoreConflictMode::Rename,
            dry_run: false,
            verify_blake3: true,
            timestamp_label: Some("20261231-010000Z".to_owned()),
        },
        &cancel,
    )
    .await
    .expect("restore rename");
    assert_eq!(renamed.run.restored_count, 1);
    assert_eq!(
        std::fs::read(restore_dir.join("docs/2026/report.txt")).expect("kept"),
        b"local-edit"
    );
    assert_eq!(
        std::fs::read(restore_dir.join("docs/2026/report.restored-20261231-010000Z.txt"))
            .expect("renamed copy"),
        b"important-v1"
    );

    // Audit log recorded both real restores
    let audit = rec_store
        .list_restore_runs("docs-auto", 10)
        .await
        .expect("audit");
    assert_eq!(audit.len(), 2);

    // Silent bit-rot corruption inside the immutable blob must be detected by deep BLAKE3 verification!
    let latest_entries = rec_store
        .load_snapshot_entries(&latest_id)
        .await
        .expect("latest entries");
    let report_entry = latest_entries
        .iter()
        .find(|e| e.rel_path == "docs/2026/report.txt")
        .expect("report entry");
    let blob_path = remote_dir.join(&report_entry.storage_rel_path);
    assert!(
        report_entry
            .storage_rel_path
            .contains(".drivequilt-archive/versions/"),
        "snapshot must point to immutable version blob, got {}",
        report_entry.storage_rel_path
    );
    std::fs::write(&blob_path, b"CORRUPTED-v1").expect("corrupt");
    let vrep = verify_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        &latest_id,
        true,
        &cancel,
    )
    .await
    .expect("verify");
    assert!(!vrep.is_healthy());
    assert_eq!(vrep.checksum_mismatch, vec!["docs/2026/report.txt"]);

    // Restore must also refuse corrupted bytes when verify_blake3 = true
    let bad_restore = restore_snapshot(
        &rec_store,
        &pair,
        remote.as_ref(),
        &latest_id,
        &tmp.path().join("bad-restore"),
        &RestoreOptions::default(),
        &cancel,
    )
    .await
    .expect("bad restore report");
    assert_eq!(bad_restore.run.state, "failed");
    assert_eq!(bad_restore.run.failed_count, 1);

    db.close().await.expect("close");
}

#[tokio::test]
async fn previous_file_versions_remain_independently_recoverable_and_deduplicated() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let local_dir = tmp.path().join("src");
    let remote_dir = tmp.path().join("remote");
    std::fs::create_dir_all(&local_dir).expect("mkdir src");
    std::fs::create_dir_all(&remote_dir).expect("mkdir remote");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("db");
    let (pair, local, remote) = setup_pair(&db, &local_dir, &remote_dir).await;
    let rec_store = BackupRecoveryStore::from_metadata_db(&db);
    let resolver = Arc::new(TestResolver {
        pair: pair.clone(),
        local,
        remote: remote.clone(),
    });
    let scheduler = BackupScheduler::new(
        SyncStore::from_metadata_db(&db),
        rec_store.clone(),
        resolver,
        None,
    );
    let cancel = CancellationToken::new();

    // Version 1 + unchanged companion file
    std::fs::write(local_dir.join("doc.txt"), b"version-one-content").expect("write v1");
    std::fs::write(local_dir.join("static.txt"), b"never-changes").expect("write static");
    let snap1 = scheduler
        .run_pair_now("docs-auto", &cancel)
        .await
        .expect("backup v1");

    // Version 2
    std::fs::write(local_dir.join("doc.txt"), b"version-two-updated-bytes").expect("write v2");
    let snap2 = scheduler
        .run_pair_now("docs-auto", &cancel)
        .await
        .expect("backup v2");

    // Version 3
    std::fs::write(local_dir.join("doc.txt"), b"version-three-final-data!!").expect("write v3");
    let snap3 = scheduler
        .run_pair_now("docs-auto", &cancel)
        .await
        .expect("backup v3");

    // Local deletion in Preserve mode must leave live remote & all snapshots intact
    std::fs::remove_file(local_dir.join("doc.txt")).expect("delete local");
    let _snap4 = scheduler
        .run_pair_now("docs-auto", &cancel)
        .await
        .expect("backup after local delete");
    assert!(remote_dir.join("doc.txt").exists());

    // All three historical snapshots must verify healthy independently!
    for sid in [&snap1.id, &snap2.id, &snap3.id] {
        let rep = verify_snapshot(&rec_store, &pair, remote.as_ref(), sid, true, &cancel)
            .await
            .expect("verify snap");
        assert!(rep.is_healthy(), "snapshot {sid} failed: {rep:?}");
    }

    // List file version history and verify 3 distinct hashes
    let versions = rec_store
        .list_file_versions("docs-auto", "doc.txt")
        .await
        .expect("file versions");
    assert!(versions.len() >= 3);
    let distinct_hashes: std::collections::BTreeSet<_> = versions
        .iter()
        .filter_map(|(_, e)| e.checksum_value.as_deref())
        .collect();
    assert_eq!(distinct_hashes.len(), 3);

    // Unchanged `static.txt` must share a SINGLE immutable blob across all snapshots!
    let static_versions = rec_store
        .list_file_versions("docs-auto", "static.txt")
        .await
        .expect("static versions");
    let static_blobs: std::collections::BTreeSet<_> = static_versions
        .iter()
        .map(|(_, e)| e.storage_rel_path.as_str())
        .collect();
    assert_eq!(
        static_blobs.len(),
        1,
        "unchanged file must deduplicate to 1 immutable blob"
    );

    // Independently restore v1, v2, and v3 and assert exact original bytes
    for (sid, expected) in [
        (&snap1.id, b"version-one-content".as_slice()),
        (&snap2.id, b"version-two-updated-bytes".as_slice()),
        (&snap3.id, b"version-three-final-data!!".as_slice()),
    ] {
        let out_dir = tmp.path().join(format!("restore-{sid}"));
        let r = restore_snapshot(
            &rec_store,
            &pair,
            remote.as_ref(),
            sid,
            &out_dir,
            &RestoreOptions {
                path_filter: Some("doc.txt".to_owned()),
                ..RestoreOptions::default()
            },
            &cancel,
        )
        .await
        .expect("restore");
        assert_eq!(r.run.state, "completed");
        assert_eq!(
            std::fs::read(out_dir.join("doc.txt")).expect("read"),
            expected
        );
    }

    // Pruning to keep=2 removes v1 blob ONLY, keeps shared static.txt blob & v2/v3 intact
    let prune = prune_snapshots(&rec_store, &pair, remote.as_ref(), 2, 0)
        .await
        .expect("prune");
    assert_eq!(prune.kept_snapshots, 2);
    assert!(prune.removed_archive_files >= 1);
    let shared_blob = static_blobs.into_iter().next().expect("shared blob");
    assert!(
        remote_dir.join(shared_blob).exists(),
        "shared blob referenced by kept snapshots must NEVER be pruned"
    );
    let v3_check = verify_snapshot(&rec_store, &pair, remote.as_ref(), &snap3.id, true, &cancel)
        .await
        .expect("verify v3 after prune");
    assert!(v3_check.is_healthy());

    db.close().await.expect("close");
}

#[test]
fn path_traversal_rejected_during_restore() {
    for bad in [
        "../escape.txt",
        "a/../../b",
        "C:\\Windows\\win.ini",
        "",
        "a\0b",
    ] {
        assert!(
            validate_safe_rel_path(bad).is_err(),
            "expected '{bad}' to be rejected"
        );
    }
    assert!(validate_safe_rel_path("docs/2026/report.pdf").is_ok());
}
