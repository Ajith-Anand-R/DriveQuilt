//! Reviewed copy placement, durable source guards, and failure-preserving execution.

use std::sync::Arc;

use drivequilt_core::{ProviderId, ProviderPath, VirtualPath};
use drivequilt_metadata::{
    IndexOptions, MetadataDb, TransferJobState, index_provider, verify_indexed_file,
};
use drivequilt_storage::{LocalFsProvider, MemoryProvider, StorageRegistry};
use drivequilt_testkit::FaultInjectingProvider;
use drivequilt_transfer::{
    CopyDestinationState, TransferEngine, TransferEngineConfig, enqueue_copy_placement,
    preview_copy_placement,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct Fixture {
    temp: TempDir,
    db: MetadataDb,
    registry: Arc<StorageRegistry>,
    source_id: i64,
    content: Vec<u8>,
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let temp = TempDir::new()?;
    let db = MetadataDb::open(temp.path().join("metadata.db"), true)?;
    let registry = Arc::new(StorageRegistry::new());
    let content = vec![71u8; 256 * 1024];
    for name in ["source", "first", "second"] {
        let root = temp.path().join(name);
        std::fs::create_dir(&root)?;
        let provider = Arc::new(LocalFsProvider::new(ProviderId::new(name)?, name, &root)?);
        if name == "source" {
            std::fs::write(root.join("file.bin"), &content)?;
            index_provider(
                &db,
                provider.as_ref(),
                &ProviderPath::root(),
                &IndexOptions::default(),
                &CancellationToken::new(),
            )
            .await?;
        }
        registry.register(provider)?;
    }
    let source_id = db
        .indexed_file_at("source".to_owned(), "/file.bin".to_owned())
        .await?
        .entry
        .id;
    let provider = registry.get(&ProviderId::new("source")?)?;
    verify_indexed_file(&db, provider.as_ref(), source_id, &CancellationToken::new()).await?;
    Ok(Fixture {
        temp,
        db,
        registry,
        source_id,
        content,
    })
}

fn targets(paths: &[&str]) -> Result<Vec<VirtualPath>, drivequilt_core::DriveQuiltError> {
    paths.iter().map(VirtualPath::parse).collect()
}

#[tokio::test]
async fn preview_is_read_only_and_confirmed_batch_survives_restart() {
    let fixture = fixture().await.expect("fixture");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/副本.bin", "/second/renamed.bin"]).expect("paths"),
    )
    .await
    .expect("preview");
    assert!(preview.can_queue());
    assert_eq!(
        preview.transfer_bytes,
        u64::try_from(fixture.content.len() * 2).expect("size")
    );
    assert_eq!(preview.reclaimable_bytes, 0);
    assert!(
        fixture
            .db
            .list_transfer_jobs(None, 100)
            .await
            .expect("jobs")
            .is_empty()
    );
    assert!(!fixture.temp.path().join("first/副本.bin").exists());
    let jobs = enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
        .await
        .expect("queue");
    assert_eq!(jobs.len(), 2);
    assert!(jobs.iter().all(|job| {
        job.routing_reason
            .as_ref()
            .is_some_and(|tag| tag.contains("source-blake3="))
    }));
    let pending = fixture
        .db
        .pending_transfer_allocation("first".to_owned())
        .await
        .expect("allocation");
    assert_eq!(
        pending.known_bytes,
        u64::try_from(fixture.content.len()).expect("size")
    );
    fixture.db.close().await.expect("close");
    let reopened = MetadataDb::open(fixture.temp.path().join("metadata.db"), true).expect("reopen");
    let engine = TransferEngine::new(
        reopened.clone(),
        fixture.registry,
        TransferEngineConfig {
            verify_blake3: false,
            ..TransferEngineConfig::default()
        },
    );
    let summary = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .expect("run");
    assert_eq!(summary.completed, 2);
    for path in ["first/副本.bin", "second/renamed.bin", "source/file.bin"] {
        assert_eq!(
            std::fs::read(fixture.temp.path().join(path)).expect("bytes"),
            fixture.content
        );
    }
    assert_eq!(
        reopened
            .pending_transfer_allocation("first".to_owned())
            .await
            .expect("remaining")
            .known_bytes,
        0
    );
    for job in jobs {
        let completed = reopened
            .get_transfer_job(job.id)
            .await
            .expect("job")
            .expect("exists");
        assert_eq!(completed.state, TransferJobState::Completed);
        assert!(
            completed.expected_hash.is_some(),
            "guard forces verification even when config disables it"
        );
    }
    reopened.close().await.expect("close");
}

#[tokio::test]
async fn changed_source_after_queue_is_rejected_before_destination_commit() {
    let fixture = fixture().await.expect("fixture");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin"]).expect("path"),
    )
    .await
    .expect("preview");
    let jobs = enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
        .await
        .expect("queue");
    let changed = vec![72u8; fixture.content.len()]; // Same size: the full digest must guard it.
    std::fs::write(fixture.temp.path().join("source/file.bin"), &changed).expect("edit source");
    let engine = TransferEngine::new(
        fixture.db.clone(),
        fixture.registry,
        TransferEngineConfig {
            verify_blake3: false,
            ..TransferEngineConfig::default()
        },
    );
    let result = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .expect("queue result");
    assert_eq!(result.failed, 1);
    assert_eq!(result.completed, 0);
    assert!(!fixture.temp.path().join("first/copy.bin").exists());
    assert_eq!(
        std::fs::read(fixture.temp.path().join("source/file.bin")).expect("source"),
        changed
    );
    assert_eq!(
        std::fs::read_dir(fixture.temp.path().join("first/.drivequilt-stage"))
            .expect("directory")
            .count(),
        0,
        "staging aborted"
    );
    let job = fixture
        .db
        .get_transfer_job(jobs[0].id.clone())
        .await
        .expect("job")
        .expect("exists");
    assert_eq!(job.state, TransferJobState::Failed);
    assert!(
        job.error_message
            .as_ref()
            .is_some_and(|error| error.contains("integrity mismatch"))
    );
    fixture.db.close().await.expect("close");
}

#[tokio::test]
async fn conflicts_and_stale_previews_queue_nothing_and_preserve_existing_files() {
    let fixture = fixture().await.expect("fixture");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin", "/second/copy.bin"]).expect("paths"),
    )
    .await
    .expect("preview");
    std::fs::write(
        fixture.temp.path().join("second/copy.bin"),
        b"existing destination",
    )
    .expect("racing destination");
    assert!(
        enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
            .await
            .is_err()
    );
    assert!(
        fixture
            .db
            .list_transfer_jobs(None, 100)
            .await
            .expect("jobs")
            .is_empty()
    );
    assert_eq!(
        std::fs::read(fixture.temp.path().join("second/copy.bin")).expect("preserved"),
        b"existing destination"
    );
    let blocked = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&[
            "/source/file.bin",
            "/second/copy.bin",
            "/missing/copy.bin",
            "/first/missing/folder.bin",
        ])
        .expect("paths"),
    )
    .await
    .expect("blocked preview");
    assert_eq!(
        blocked.destinations[0].state,
        CopyDestinationState::SameLocation
    );
    assert_eq!(
        blocked.destinations[1].state,
        CopyDestinationState::Conflict
    );
    assert_eq!(
        blocked.destinations[2].state,
        CopyDestinationState::Unavailable
    );
    assert_eq!(
        blocked.destinations[3].state,
        CopyDestinationState::Unavailable
    );
    assert!(!blocked.can_queue());
    assert!(
        preview_copy_placement(
            &fixture.db,
            &fixture.registry,
            fixture.source_id,
            targets(&["/first/a", "/first/a"]).expect("duplicate paths")
        )
        .await
        .is_err()
    );
    fixture.db.close().await.expect("close");
}

#[tokio::test]
async fn batch_failure_is_atomic_and_known_pending_bytes_block_overcommit() {
    let fixture = fixture().await.expect("fixture");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin"]).expect("path"),
    )
    .await
    .expect("preview");
    let mut jobs = enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
        .await
        .expect("queue");
    let mut reservation = jobs.remove(0);
    reservation.id = "huge-pending-allocation".to_owned();
    reservation.total_bytes = Some(u64::try_from(i64::MAX).expect("positive"));
    fixture
        .db
        .enqueue_transfer_job(reservation.clone())
        .await
        .expect("reservation");
    let blocked = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/another.bin"]).expect("path"),
    )
    .await
    .expect("capacity preview");
    assert_eq!(
        blocked.destinations[0].state,
        CopyDestinationState::InsufficientSpace
    );
    reservation.id = "rollback-batch".to_owned();
    assert!(
        fixture
            .db
            .enqueue_transfer_batch(vec![reservation.clone(), reservation])
            .await
            .is_err()
    );
    assert!(
        fixture
            .db
            .get_transfer_job("rollback-batch".to_owned())
            .await
            .expect("lookup")
            .is_none()
    );
    fixture.db.close().await.expect("close");
}

#[tokio::test]
async fn unknown_capacity_is_disclosed_and_offline_source_cannot_queue() {
    let fixture = fixture().await.expect("fixture");
    fixture
        .registry
        .register(Arc::new(
            MemoryProvider::new(ProviderId::new("unknown").expect("id"), "Unknown quota")
                .expect("memory"),
        ))
        .expect("register");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/unknown/copy.bin"]).expect("path"),
    )
    .await
    .expect("preview");
    assert!(preview.destinations[0].available_bytes.is_none());
    assert!(
        preview.destinations[0]
            .notes
            .iter()
            .any(|note| note.contains("unknown"))
    );
    fixture
        .registry
        .unregister(&ProviderId::new("source").expect("id"))
        .expect("offline");
    let offline = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin"]).expect("path"),
    )
    .await
    .expect("offline preview");
    assert!(!offline.source_current);
    assert!(!offline.can_queue());
    assert!(
        enqueue_copy_placement(&fixture.db, &fixture.registry, &offline)
            .await
            .is_err()
    );
    fixture.db.close().await.expect("close");
}

#[tokio::test]
async fn interrupted_guarded_copy_preserves_source_and_aborts_staging() {
    let fixture = fixture().await.expect("fixture");
    let original = fixture
        .registry
        .unregister(&ProviderId::new("source").expect("id"))
        .expect("original");
    let faulty = Arc::new(FaultInjectingProvider::new(original));
    faulty.set_fail_reads(true);
    fixture.registry.register(faulty).expect("fault wrapper");
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin"]).expect("path"),
    )
    .await
    .expect("preview");
    enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
        .await
        .expect("queue");
    let engine = TransferEngine::new(
        fixture.db.clone(),
        fixture.registry,
        TransferEngineConfig {
            max_retries: 0,
            ..TransferEngineConfig::default()
        },
    );
    let result = engine
        .run_until_idle(&CancellationToken::new(), None)
        .await
        .expect("run");
    assert_eq!(result.failed, 1);
    assert!(!fixture.temp.path().join("first/copy.bin").exists());
    assert_eq!(
        std::fs::read(fixture.temp.path().join("source/file.bin")).expect("source"),
        fixture.content
    );
    fixture.db.close().await.expect("close");
}

#[tokio::test]
async fn safe_redundant_removal_guards_backups_final_copy_and_upload_check() {
    use drivequilt_transfer::{check_local_upload_duplicates, remove_redundant_copy};

    let fixture = fixture().await.expect("fixture");
    let cancel = CancellationToken::new();

    // Final copy cannot be removed.
    assert!(
        remove_redundant_copy(&fixture.db, &fixture.registry, fixture.source_id, &cancel)
            .await
            .is_err()
    );

    // Duplicate upload check detects the existing verified copy cleanly.
    let local_src = fixture.temp.path().join("source/file.bin");
    let same_dest = check_local_upload_duplicates(&fixture.db, &local_src, "source")
        .await
        .expect("check same");
    assert_eq!(same_dest.at_destination.len(), 1);
    assert!(same_dest.elsewhere.is_empty());
    let other_dest = check_local_upload_duplicates(&fixture.db, &local_src, "first")
        .await
        .expect("check other");
    assert!(other_dest.at_destination.is_empty());
    assert_eq!(other_dest.elsewhere.len(), 1);

    // Index `first` so completed verified copies auto-register in its account index.
    let first_provider = fixture
        .registry
        .get(&ProviderId::new("first").expect("id"))
        .expect("first provider");
    index_provider(
        &fixture.db,
        first_provider.as_ref(),
        &ProviderPath::root(),
        &IndexOptions::default(),
        &cancel,
    )
    .await
    .expect("index first");

    // Create and run a verified copy to /first/copy.bin (auto-registered in SQLite).
    let preview = preview_copy_placement(
        &fixture.db,
        &fixture.registry,
        fixture.source_id,
        targets(&["/first/copy.bin"]).expect("path"),
    )
    .await
    .expect("preview");
    enqueue_copy_placement(&fixture.db, &fixture.registry, &preview)
        .await
        .expect("queue");
    let engine = TransferEngine::new(
        fixture.db.clone(),
        Arc::clone(&fixture.registry),
        TransferEngineConfig::default(),
    );
    assert_eq!(
        engine
            .run_until_idle(&cancel, None)
            .await
            .expect("run")
            .completed,
        1
    );
    let copy_id = fixture
        .db
        .indexed_file_at("first".to_owned(), "/copy.bin".to_owned())
        .await
        .expect("copy indexed")
        .entry
        .id;

    // Protected copy cannot be removed.
    fixture
        .db
        .set_copy_protected(copy_id, true, Some("do not delete".to_owned()))
        .await
        .expect("protect");
    assert!(
        remove_redundant_copy(&fixture.db, &fixture.registry, copy_id, &cancel)
            .await
            .is_err()
    );
    assert!(fixture.temp.path().join("first/copy.bin").exists());

    // Unprotecting and removing while retained copy is offline must still refuse deletion.
    fixture
        .db
        .set_copy_protected(copy_id, false, None)
        .await
        .expect("unprotect");
    let saved_src = fixture
        .registry
        .unregister(&ProviderId::new("source").expect("id"))
        .expect("unregister");
    assert!(
        remove_redundant_copy(&fixture.db, &fixture.registry, copy_id, &cancel)
            .await
            .is_err()
    );
    assert!(fixture.temp.path().join("first/copy.bin").exists());

    // Once the retained copy is online and live-verified, redundant removal succeeds cleanly.
    fixture.registry.register(saved_src).expect("re-register");
    let removed = remove_redundant_copy(&fixture.db, &fixture.registry, copy_id, &cancel)
        .await
        .expect("remove redundant");
    assert_eq!(removed.removed.to_string(), "/first/copy.bin");
    assert_eq!(removed.retained_verified.to_string(), "/source/file.bin");
    assert!(!fixture.temp.path().join("first/copy.bin").exists());
    assert!(fixture.temp.path().join("source/file.bin").exists());
    assert!(
        fixture
            .db
            .indexed_file_at("first".to_owned(), "/copy.bin".to_owned())
            .await
            .is_err()
    );
    fixture.db.close().await.expect("close");
}
