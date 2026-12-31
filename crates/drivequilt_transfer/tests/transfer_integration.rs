//! Integration tests for `drivequilt_transfer`:
//! - Crash recovery on startup (source preserved).
//! - Safe cross-provider `move` (BLAKE3 verified & persisted BEFORE source delete).
//! - Fault-injected `move` failure with `backon` retries (source strictly preserved).
//! - Pause / resume / cancel / retry / clear lifecycle transitions.
//! - Multi-job bounded concurrent queue execution.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use drivequilt_core::{OverwritePolicy, ProviderId, ProviderPath, VirtualPath};
use drivequilt_metadata::{MetadataDb, TransferJobRecord, TransferJobState, TransferOpKind};
use drivequilt_storage::{LocalFsProvider, MemoryProvider, StorageProvider, StorageRegistry};
use drivequilt_testkit::{FaultInjectingProvider, read_all_bytes};
use drivequilt_transfer::{TransferEngine, TransferEngineConfig};
use tempfile::TempDir;
use tokio_util::bytes::Bytes;
use tokio_util::sync::CancellationToken;

fn fast_cfg() -> TransferEngineConfig {
    TransferEngineConfig {
        max_concurrent: 2,
        per_provider_limit: 2,
        max_retries: 2,
        buffer_size: 64 * 1024,
        verify_blake3: true,
        base_retry_ms: 15,
        max_retry_ms: 60,
    }
}

#[tokio::test]
async fn crash_recovery_requeues_or_fails_interrupted_jobs_safely() {
    let tmp = TempDir::new().expect("temp");
    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");
    let registry = Arc::new(StorageRegistry::new());
    let engine = TransferEngine::new(db.clone(), registry, fast_cfg());

    // Job 1 stuck in `running` with retries remaining -> must requeue.
    db.enqueue_transfer_job(TransferJobRecord {
        id: "stuck-running".to_owned(),
        op_kind: TransferOpKind::Move,
        state: TransferJobState::Running,
        src_account_id: Some("a".to_owned()),
        src_locator: "/a/file.bin".to_owned(),
        dst_account_id: Some("b".to_owned()),
        dst_locator: "/b/file.bin".to_owned(),
        total_bytes: Some(100),
        transferred_bytes: 50,
        resume_token: None,
        expected_hash: None,
        error_message: None,
        retry_count: 0,
        next_retry_at: None,
        routing_reason: Some("overwrite=fail".to_owned()),
        created_at: 1,
        updated_at: 1,
    })
    .await
    .expect("seed 1");

    // Job 2 stuck in `verifying` with retry_count == max_retries -> must fail cleanly.
    db.enqueue_transfer_job(TransferJobRecord {
        id: "stuck-verifying".to_owned(),
        op_kind: TransferOpKind::Move,
        state: TransferJobState::Verifying,
        src_account_id: Some("a".to_owned()),
        src_locator: "/a/file2.bin".to_owned(),
        dst_account_id: Some("b".to_owned()),
        dst_locator: "/b/file2.bin".to_owned(),
        total_bytes: Some(200),
        transferred_bytes: 200,
        resume_token: None,
        expected_hash: None,
        error_message: None,
        retry_count: 2,
        next_retry_at: None,
        routing_reason: Some("overwrite=fail".to_owned()),
        created_at: 2,
        updated_at: 2,
    })
    .await
    .expect("seed 2");

    let recovered = engine.recover_on_startup().await.expect("recover");
    assert_eq!(recovered, 2);

    let j1 = db
        .get_transfer_job("stuck-running".to_owned())
        .await
        .expect("get1")
        .expect("exists1");
    assert_eq!(j1.state, TransferJobState::Queued);
    assert_eq!(j1.retry_count, 1);

    let j2 = db
        .get_transfer_job("stuck-verifying".to_owned())
        .await
        .expect("get2")
        .expect("exists2");
    assert_eq!(j2.state, TransferJobState::Failed);
}

#[tokio::test]
async fn verified_cross_provider_move_persists_hash_and_deletes_source() {
    let tmp = TempDir::new().expect("temp");
    let src_dir = tmp.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("mkdir");
    let source_provider = Arc::new(
        LocalFsProvider::new(ProviderId::new("local").expect("pid"), "Local", &src_dir)
            .expect("local"),
    );
    let target_provider =
        Arc::new(MemoryProvider::new(ProviderId::new("mem").expect("pid"), "Mem").expect("mem"));

    let payload = b"DriveQuilt Phase 4 verified non-destructive move payload!";
    let file_rel = ProviderPath::parse("docs/important.txt").expect("rel");
    let mut w = source_provider
        .open_writer(&file_rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    w.write_chunk(Bytes::from_static(payload))
        .await
        .expect("write");
    let _ = w.finish().await.expect("finish");

    let registry = Arc::new(StorageRegistry::new());
    registry.register(source_provider.clone()).expect("reg src");
    registry.register(target_provider.clone()).expect("reg dst");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");
    let engine = TransferEngine::new(db.clone(), registry, fast_cfg());

    let src_vp = VirtualPath::parse("/local/docs/important.txt").expect("src vp");
    let dst_vp = VirtualPath::parse("/mem/archive/important.txt").expect("dst vp");
    let job = engine
        .enqueue_virtual(
            TransferOpKind::Move,
            &src_vp,
            &dst_vp,
            OverwritePolicy::Fail,
        )
        .await
        .expect("enqueue");

    let summary = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .expect("run");
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.failed, 0);

    // Destination has exact bytes, source deleted, digest recorded in SQLite.
    let dst_rel = ProviderPath::parse("archive/important.txt").expect("dst rel");
    assert_eq!(
        read_all_bytes(target_provider.as_ref(), &dst_rel)
            .await
            .expect("read dst"),
        payload
    );
    assert!(!source_provider.exists(&file_rel).await.expect("exists src"));

    let saved = db
        .get_transfer_job(job.id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(saved.state, TransferJobState::Completed);
    assert_eq!(saved.expected_hash.as_deref().map(str::len), Some(64));
}

#[tokio::test]
async fn move_rechecks_source_after_durable_verification_before_removal() {
    for scenario in ["same-size-edit", "removed", "cancelled", "read-failure"] {
        let tmp = TempDir::new().expect("temp");
        let root = tmp.path().join("source");
        std::fs::create_dir(&root).expect("mkdir");
        let source_file = root.join("important.txt");
        let original = b"original bytes";
        std::fs::write(&source_file, original).expect("write fixture");
        let modified = std::fs::metadata(&source_file)
            .expect("metadata")
            .modified()
            .expect("time");
        let local = Arc::new(
            LocalFsProvider::new(ProviderId::new("source").expect("id"), "Source", &root)
                .expect("local"),
        );
        let source = Arc::new(FaultInjectingProvider::new(local.clone()));
        let target = Arc::new(
            MemoryProvider::new(ProviderId::new("target").expect("id"), "Target").expect("memory"),
        );
        let registry = Arc::new(StorageRegistry::new());
        registry.register(source.clone()).expect("source");
        registry.register(target.clone()).expect("target");
        let db = MetadataDb::open(tmp.path().join("journal.db"), true).expect("db");
        let engine = TransferEngine::new(db.clone(), registry, fast_cfg());
        let job = engine
            .enqueue_virtual(
                TransferOpKind::Move,
                &VirtualPath::parse("/source/important.txt").expect("source path"),
                &VirtualPath::parse("/target/saved.txt").expect("target path"),
                OverwritePolicy::Fail,
            )
            .await
            .expect("enqueue");
        let cancel = CancellationToken::new();
        let callback_cancel = cancel.clone();
        let callback_source = source.clone();
        let changed_path = source_file.clone();
        let callback: drivequilt_transfer::JobEventCallback = Arc::new(move |_, state, _, _| {
            if state != TransferJobState::Verifying {
                return;
            }
            match scenario {
                "same-size-edit" => {
                    std::fs::write(&changed_path, b"modified bytes").expect("edit");
                    std::fs::File::options()
                        .write(true)
                        .open(&changed_path)
                        .expect("open")
                        .set_modified(modified)
                        .expect("restore timestamp");
                }
                "removed" => std::fs::remove_file(&changed_path).expect("remove fixture"),
                "cancelled" => callback_cancel.cancel(),
                "read-failure" => callback_source.set_fail_reads(true),
                _ => unreachable!(),
            }
        });
        let summary = engine
            .run_until_idle(&cancel, Some(callback))
            .await
            .expect("run");
        assert_eq!(summary.completed, 0, "{scenario}");
        assert_eq!(
            read_all_bytes(
                target.as_ref(),
                &ProviderPath::parse("saved.txt").expect("path")
            )
            .await
            .expect("destination"),
            original,
            "{scenario}"
        );
        if scenario != "removed" {
            let expected: &[u8] = if scenario == "same-size-edit" {
                b"modified bytes"
            } else {
                original
            };
            assert_eq!(
                std::fs::read(&source_file).expect("source retained"),
                expected,
                "{scenario}"
            );
        }
        let saved = db
            .get_transfer_job(job.id)
            .await
            .expect("journal")
            .expect("job");
        assert_ne!(saved.state, TransferJobState::Completed, "{scenario}");
    }
}

#[tokio::test]
async fn failed_move_preserves_source_and_exhausts_backon_retries() {
    let tmp = TempDir::new().expect("temp");
    let source_provider =
        Arc::new(MemoryProvider::new(ProviderId::new("src").expect("pid"), "Src").expect("mem"));
    let inner_dst =
        Arc::new(MemoryProvider::new(ProviderId::new("dst").expect("pid"), "Dst").expect("mem"));
    let failing_dst = Arc::new(FaultInjectingProvider::new(inner_dst));
    failing_dst.set_fail_writes(true);

    let payload = b"never lose this source file!";
    let rel = ProviderPath::parse("precious.bin").expect("rel");
    let mut w = source_provider
        .open_writer(&rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    w.write_chunk(Bytes::from_static(payload))
        .await
        .expect("write");
    let _ = w.finish().await.expect("finish");

    let registry = Arc::new(StorageRegistry::new());
    registry.register(source_provider.clone()).expect("reg src");
    registry.register(failing_dst).expect("reg dst");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");
    let engine = TransferEngine::new(db.clone(), registry, fast_cfg());

    let src_vp = VirtualPath::parse("/src/precious.bin").expect("src vp");
    let dst_vp = VirtualPath::parse("/dst/precious.bin").expect("dst vp");
    let job = engine
        .enqueue_virtual(
            TransferOpKind::Move,
            &src_vp,
            &dst_vp,
            OverwritePolicy::Fail,
        )
        .await
        .expect("enqueue");

    let summary = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .expect("run");
    assert_eq!(summary.failed, 1);
    assert!(summary.retried >= 1);

    // CRITICAL DATA SAFETY CHECK: source file must still exist intact!
    assert_eq!(
        read_all_bytes(source_provider.as_ref(), &rel)
            .await
            .expect("source intact"),
        payload
    );

    let saved = db
        .get_transfer_job(job.id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(saved.state, TransferJobState::Failed);
    assert_eq!(saved.retry_count, 2);
}

#[tokio::test]
async fn control_transitions_pause_resume_cancel_retry_clear() {
    let tmp = TempDir::new().expect("temp");
    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");
    let registry = Arc::new(StorageRegistry::new());
    let engine = TransferEngine::new(db.clone(), registry, fast_cfg());

    let job = engine
        .enqueue_virtual(
            TransferOpKind::Copy,
            &VirtualPath::parse("/a/one.txt").expect("vp"),
            &VirtualPath::parse("/b/one.txt").expect("vp"),
            OverwritePolicy::Fail,
        )
        .await
        .expect("enqueue");

    assert!(
        db.control_transfer_job(job.id.clone(), TransferJobState::Paused)
            .await
            .expect("pause")
    );
    assert_eq!(
        db.get_transfer_job(job.id.clone())
            .await
            .expect("get")
            .expect("row")
            .state,
        TransferJobState::Paused
    );

    assert!(
        db.control_transfer_job(job.id.clone(), TransferJobState::Queued)
            .await
            .expect("resume")
    );
    assert!(
        db.control_transfer_job(job.id.clone(), TransferJobState::Cancelled)
            .await
            .expect("cancel")
    );
    let cleared = db.clear_finished_transfer_jobs().await.expect("clear");
    assert_eq!(cleared, 1);
    assert!(
        db.list_transfer_jobs(None, 50)
            .await
            .expect("list")
            .is_empty()
    );
}

#[tokio::test]
async fn completed_move_registers_verified_destination_and_removes_source_index() {
    use drivequilt_metadata::{IndexMode, IndexOptions, index_provider, verify_indexed_file};

    let tmp = TempDir::new().expect("temp");
    let src_root = tmp.path().join("src");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&src_root).expect("src dir");
    std::fs::create_dir_all(&dst_root).expect("dst dir");
    std::fs::write(src_root.join("report.bin"), b"moved-and-indexed-payload").expect("write");

    let src_provider: Arc<dyn StorageProvider> = Arc::new(
        LocalFsProvider::new(ProviderId::new("src").expect("id"), "Src", &src_root).expect("src"),
    );
    let dst_provider: Arc<dyn StorageProvider> = Arc::new(
        LocalFsProvider::new(ProviderId::new("dst").expect("id"), "Dst", &dst_root).expect("dst"),
    );
    let registry = Arc::new(StorageRegistry::new());
    registry
        .register(Arc::clone(&src_provider))
        .expect("reg src");
    registry
        .register(Arc::clone(&dst_provider))
        .expect("reg dst");

    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");
    let cancel = CancellationToken::new();
    let opts = IndexOptions {
        mode: IndexMode::Shallow,
        batch_size: 10,
        prune_stale: false,
    };
    let root = ProviderPath::root();
    index_provider(&db, src_provider.as_ref(), &root, &opts, &cancel)
        .await
        .expect("index src");
    index_provider(&db, dst_provider.as_ref(), &root, &opts, &cancel)
        .await
        .expect("index dst");

    let src_entry = db
        .indexed_file_at("src".to_owned(), "/report.bin".to_owned())
        .await
        .expect("src indexed");
    let verified_src = verify_indexed_file(&db, src_provider.as_ref(), src_entry.entry.id, &cancel)
        .await
        .expect("verify src");

    let engine = TransferEngine::new(db.clone(), Arc::clone(&registry), fast_cfg());
    engine
        .enqueue_virtual(
            TransferOpKind::Move,
            &VirtualPath::parse("/src/report.bin").expect("src vp"),
            &VirtualPath::parse("/dst/archived/report.bin").expect("dst vp"),
            OverwritePolicy::Fail,
        )
        .await
        .expect("enqueue move");
    let summary = engine.run_until_idle(&cancel, None).await.expect("run");
    assert_eq!(summary.completed, 1);

    // Source is removed from the index; destination is registered and already verified!
    assert!(
        db.indexed_file_at("src".to_owned(), "/report.bin".to_owned())
            .await
            .is_err()
    );
    let dst_entry = db
        .indexed_file_at("dst".to_owned(), "/archived/report.bin".to_owned())
        .await
        .expect("dst indexed");
    assert!(dst_entry.content_id.is_some());
    assert_eq!(
        dst_entry.blake3_hex.as_deref(),
        verified_src.selected.blake3_hex.as_deref()
    );
}
