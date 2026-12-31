//! End-to-end file intelligence against temporary physical storage.

use std::sync::Arc;

use drivequilt_core::{ProviderId, ProviderPath};
use drivequilt_metadata::{
    IndexOptions, MetadataDb, MetadataError, index_provider, verify_indexed_file,
};
use drivequilt_storage::LocalFsProvider;
use drivequilt_testkit::FaultInjectingProvider;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

fn provider(tmp: &TempDir, label: &str) -> Result<LocalFsProvider, Box<dyn std::error::Error>> {
    let root = tmp.path().join(label);
    std::fs::create_dir(&root)?;
    Ok(LocalFsProvider::new(ProviderId::new(label)?, label, root)?)
}

async fn index(
    db: &MetadataDb,
    provider: &LocalFsProvider,
) -> drivequilt_metadata::MetadataResult<()> {
    index_provider(
        db,
        provider,
        &ProviderPath::root(),
        &IndexOptions::default(),
        &CancellationToken::new(),
    )
    .await
    .map(|_| ())
}

async fn entry_id(
    db: &MetadataDb,
    label: &str,
    path: &str,
) -> drivequilt_metadata::MetadataResult<i64> {
    db.indexed_file_at(label.to_owned(), path.to_owned())
        .await
        .map(|file| file.entry.id)
}

#[tokio::test]
async fn verified_copies_survive_restart_and_remain_queryable_offline() {
    let tmp = TempDir::new().expect("temp");
    let first = provider(&tmp, "first").expect("provider");
    let second = provider(&tmp, "second").expect("provider");
    let content = vec![42u8; 256 * 1024]; // Larger than metadata partial-hash threshold.
    std::fs::write(tmp.path().join("first/报告.txt"), &content).expect("first copy");
    std::fs::write(tmp.path().join("second/renamed.bin"), &content).expect("renamed copy");
    std::fs::write(
        tmp.path().join("second/报告.txt"),
        vec![43u8; content.len()],
    )
    .expect("different bytes");
    let path = tmp.path().join("metadata.db");
    let db = MetadataDb::open(&path, true).expect("db");
    index(&db, &first).await.expect("index");
    index(&db, &second).await.expect("index");
    let source = entry_id(&db, "first", "/报告.txt").await.expect("entry id");
    let same = entry_id(&db, "second", "/renamed.bin")
        .await
        .expect("entry id");
    let different = entry_id(&db, "second", "/报告.txt")
        .await
        .expect("entry id");
    let pending = db.lookup_file_copies(source, 50).await.expect("lookup");
    assert!(pending.known_copies.is_empty());
    assert_eq!(pending.candidates.len(), 2);
    verify_indexed_file(&db, &first, source, &CancellationToken::new())
        .await
        .expect("verify source");
    verify_indexed_file(&db, &second, same, &CancellationToken::new())
        .await
        .expect("verify renamed copy");
    verify_indexed_file(&db, &second, different, &CancellationToken::new())
        .await
        .expect("verify different bytes");
    index(&db, &first).await.expect("index"); // An unchanged shallow scan keeps explicit evidence.
    let other_account = db
        .indexed_file_at("second".to_owned(), "/renamed.bin".to_owned())
        .await
        .expect("file")
        .entry
        .account_id;
    db.update_account_health(other_account, "offline".to_owned(), None)
        .await
        .expect("offline");
    db.close().await.expect("close");

    // No provider or registry is passed to lookup, including after restart.
    let db = MetadataDb::open(path, true).expect("reopen");
    let report = db
        .lookup_file_copies(source, 50)
        .await
        .expect("cached copies");
    assert_eq!(report.known_copies.len(), 1);
    assert_eq!(report.known_copies[0].entry_id, same);
    assert_eq!(report.known_copies[0].health_state, "offline");
    assert!(report.known_copies[0].verified_at.is_some());
    assert!(
        report.candidates.is_empty(),
        "verified different bytes are not candidates"
    );
    assert_eq!(
        report.selected.blake3_hex.as_deref(),
        Some(blake3::hash(&content).to_hex().as_str())
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn changed_metadata_clears_evidence_and_rejects_stale_verification() {
    let tmp = TempDir::new().expect("temp");
    let store = provider(&tmp, "files").expect("provider");
    let file_path = tmp.path().join("files/data.txt");
    std::fs::write(&file_path, b"old data").expect("write");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &store).await.expect("index");
    let id = entry_id(&db, "files", "/data.txt").await.expect("entry id");
    verify_indexed_file(&db, &store, id, &CancellationToken::new())
        .await
        .expect("verify");

    std::fs::write(&file_path, b"new data").expect("same size edit");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
    std::fs::File::options()
        .write(true)
        .open(&file_path)
        .expect("file")
        .set_times(std::fs::FileTimes::new().set_modified(later))
        .expect("timestamp");
    assert!(matches!(
        verify_indexed_file(&db, &store, id, &CancellationToken::new()).await,
        Err(MetadataError::ContentChanged)
    ));
    assert!(
        db.lookup_file_copies(id, 50)
            .await
            .expect("changed live file")
            .selected
            .content_id
            .is_none()
    );
    index(&db, &store).await.expect("index");
    let report = db.lookup_file_copies(id, 50).await.expect("after rescan");
    assert!(report.selected.content_id.is_none());
    assert!(report.selected.verified_at.is_none());
    verify_indexed_file(&db, &store, id, &CancellationToken::new())
        .await
        .expect("new verification");

    let mut changed_kind = db
        .indexed_file_at("files".to_owned(), "/data.txt".to_owned())
        .await
        .expect("file")
        .entry;
    changed_kind.entry_kind = "symlink".to_owned();
    db.upsert_entries_batch(vec![changed_kind])
        .await
        .expect("changed kind");
    assert!(matches!(
        db.lookup_file_copies(id, 50).await,
        Err(MetadataError::NotFound(_))
    ));
    let reader = db.open_reader().expect("reader");
    assert_eq!(
        reader
            .query_row("SELECT COUNT(*) FROM entry_content", [], |row| row
                .get::<_, i64>(0))
            .expect("count"),
        0
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn cancellation_read_failure_and_wrong_provider_do_not_create_evidence() {
    let tmp = TempDir::new().expect("temp");
    let store = provider(&tmp, "files").expect("provider");
    let wrong = provider(&tmp, "wrong").expect("provider");
    std::fs::write(tmp.path().join("files/data.bin"), vec![7u8; 512 * 1024]).expect("write");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &store).await.expect("index");
    let id = entry_id(&db, "files", "/data.bin").await.expect("entry id");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        verify_indexed_file(&db, &store, id, &cancel).await,
        Err(MetadataError::Cancelled)
    ));
    assert!(matches!(
        verify_indexed_file(&db, &wrong, id, &CancellationToken::new()).await,
        Err(MetadataError::Unsupported(_))
    ));
    let faulty = FaultInjectingProvider::new(Arc::new(store));
    faulty.set_fail_reads(true);
    assert!(
        verify_indexed_file(&db, &faulty, id, &CancellationToken::new())
            .await
            .is_err()
    );
    assert!(
        db.lookup_file_copies(id, 50)
            .await
            .expect("lookup")
            .selected
            .content_id
            .is_none()
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn empty_files_limits_and_untrusted_checksums_are_handled_conservatively() {
    let tmp = TempDir::new().expect("temp");
    let store = provider(&tmp, "files").expect("provider");
    for name in ["empty", "empty-copy"] {
        std::fs::write(tmp.path().join("files").join(name), []).expect("empty file");
    }
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &store).await.expect("index");
    let first = entry_id(&db, "files", "/empty").await.expect("entry id");
    let second = entry_id(&db, "files", "/empty-copy")
        .await
        .expect("entry id");
    verify_indexed_file(&db, &store, first, &CancellationToken::new())
        .await
        .expect("verify empty");
    verify_indexed_file(&db, &store, second, &CancellationToken::new())
        .await
        .expect("verify copy");
    assert_eq!(
        db.lookup_file_copies(first, 0)
            .await
            .expect("bounded")
            .known_copies
            .len(),
        1
    );

    let template = db
        .indexed_file_at("files".to_owned(), "/empty".to_owned())
        .await
        .expect("template")
        .entry;
    let entries = (0..105)
        .map(|i| {
            let mut record = template.clone();
            record.id = 0;
            record.native_id = None;
            record.name = format!("candidate-{i}");
            record.logical_path = format!("/candidate-{i}");
            // Matching partial/provider checksums must not create verified identities.
            record.checksum_kind = Some("blake3-partial".to_owned());
            record.checksum_value = Some("a".repeat(64));
            record
        })
        .collect();
    db.upsert_entries_batch(entries)
        .await
        .expect("candidate batch");
    let report = db
        .lookup_file_copies(first, usize::MAX)
        .await
        .expect("capped");
    assert_eq!(report.known_copies.len(), 1);
    assert_eq!(report.candidates.len(), 100);
    assert!(report.has_more_candidates);
    assert!(!report.has_more_known);
    db.close().await.expect("close");
}

#[tokio::test]
async fn ambiguous_duplicate_paths_are_not_resolved_arbitrarily() {
    let tmp = TempDir::new().expect("temp");
    let store = provider(&tmp, "files").expect("provider");
    std::fs::write(tmp.path().join("files/file.txt"), b"data").expect("write");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &store).await.expect("index");
    let mut record = db
        .indexed_file_at("files".to_owned(), "/file.txt".to_owned())
        .await
        .expect("template")
        .entry;
    record.native_id = Some("different-native-id".to_owned());
    db.upsert_entries_batch(vec![record])
        .await
        .expect("same path");
    assert!(matches!(
        db.indexed_file_at("files".to_owned(), "/file.txt".to_owned())
            .await,
        Err(MetadataError::Unsupported(_))
    ));
    db.close().await.expect("close");
}

#[tokio::test]
async fn register_verified_transfer_links_content_and_remove_cleans_source() {
    use drivequilt_core::{EntryKind, EntryMetadata, ProviderPath};
    use drivequilt_metadata::VerifiedTransferRegistration;
    use drivequilt_storage::StorageProvider;
    use time::OffsetDateTime;

    let tmp = TempDir::new().expect("temp");
    let src = provider(&tmp, "src").expect("src");
    let dst = provider(&tmp, "dst").expect("dst");
    let payload = b"verified-transfer-content";
    let digest = blake3::hash(payload).to_hex().to_string();
    std::fs::write(tmp.path().join("src/orig.txt"), payload).expect("write src");
    std::fs::write(tmp.path().join("dst/copied.txt"), payload).expect("write dst");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &src).await.expect("index src");
    let src_row = db
        .indexed_file_at("src".to_owned(), "/orig.txt".to_owned())
        .await
        .expect("src row")
        .entry
        .id;
    let cancel = CancellationToken::new();
    verify_indexed_file(&db, &src, src_row, &cancel)
        .await
        .expect("verify src");

    let copied_meta = dst
        .stat(&ProviderPath::parse("copied.txt").expect("path"))
        .await
        .expect("stat dst");

    // Unindexed destination account is skipped cleanly without creating a fake account.
    assert_eq!(
        db.register_verified_transfer("dst".to_owned(), copied_meta.clone(), digest.clone(), 100)
            .await
            .expect("unindexed"),
        VerifiedTransferRegistration::AccountNotIndexed
    );

    // Rejects invalid digests and entries lacking timestamp/etag.
    assert!(matches!(
        db.register_verified_transfer(
            "src".to_owned(),
            copied_meta.clone(),
            "not-a-digest".to_owned(),
            100,
        )
        .await,
        Err(MetadataError::Unsupported(_))
    ));
    let markerless = EntryMetadata {
        name: "no-marker.txt".to_owned(),
        path: ProviderPath::parse("no-marker.txt").expect("p"),
        kind: EntryKind::File,
        size_bytes: Some(payload.len() as u64),
        modified_at: None,
        content_type: None,
        etag: None,
        checksum: None,
        file_id: None,
        dir_id: None,
    };
    assert!(matches!(
        db.register_verified_transfer("src".to_owned(), markerless, digest.clone(), 100)
            .await,
        Err(MetadataError::Unsupported(_))
    ));

    // Once dst is indexed, registration inserts the row and links verified identity immediately.
    index(&db, &dst).await.expect("index dst");
    let VerifiedTransferRegistration::Registered { entry_id: dst_id } = db
        .register_verified_transfer(
            "dst".to_owned(),
            EntryMetadata {
                name: "nested-copy.txt".to_owned(),
                path: ProviderPath::parse("folder/nested-copy.txt").expect("nested"),
                kind: EntryKind::File,
                size_bytes: Some(payload.len() as u64),
                modified_at: Some(OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("ts")),
                content_type: None,
                etag: None,
                checksum: None,
                file_id: None,
                dir_id: None,
            },
            digest.clone(),
            200,
        )
        .await
        .expect("register dst")
    else {
        panic!("expected Registered");
    };
    let report = db.lookup_file_copies(src_row, 10).await.expect("lookup");
    assert_eq!(report.known_copies.len(), 1);
    assert_eq!(report.known_copies[0].entry_id, dst_id);
    assert_eq!(report.known_copies[0].account_label, "dst");
    assert_eq!(
        report.known_copies[0].logical_path,
        "/folder/nested-copy.txt"
    );

    // Removing the moved source cleans up both entries and entry_content via cascade.
    let removed = db
        .remove_indexed_file("src".to_owned(), "/orig.txt".to_owned(), None)
        .await
        .expect("remove");
    assert_eq!(removed, 1);
    assert!(matches!(
        db.indexed_file_at("src".to_owned(), "/orig.txt".to_owned())
            .await,
        Err(MetadataError::NotFound(_))
    ));
    db.close().await.expect("close");
}

#[tokio::test]
async fn verified_duplicate_groups_respect_backup_protection_and_lookup_by_digest() {
    let tmp = TempDir::new().expect("temp");
    let a = provider(&tmp, "a").expect("a");
    let b = provider(&tmp, "b").expect("b");
    let payload = b"shared-important-document-bytes";
    let digest = blake3::hash(payload).to_hex().to_string();
    std::fs::write(tmp.path().join("a/doc.txt"), payload).expect("write a");
    std::fs::write(tmp.path().join("b/backup.txt"), payload).expect("write b");
    // Unverified same-size file must never appear in verified duplicate groups.
    std::fs::write(
        tmp.path().join("b/same-size-other.txt"),
        vec![b'X'; payload.len()],
    )
    .expect("write c");

    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("db");
    index(&db, &a).await.expect("index a");
    index(&db, &b).await.expect("index b");
    let id_a = db
        .indexed_file_at("a".to_owned(), "/doc.txt".to_owned())
        .await
        .expect("a row")
        .entry
        .id;
    let id_b = db
        .indexed_file_at("b".to_owned(), "/backup.txt".to_owned())
        .await
        .expect("b row")
        .entry
        .id;
    let cancel = CancellationToken::new();
    verify_indexed_file(&db, &a, id_a, &cancel)
        .await
        .expect("verify a");
    verify_indexed_file(&db, &b, id_b, &cancel)
        .await
        .expect("verify b");

    let summary = db
        .list_verified_duplicate_groups(10, 0)
        .await
        .expect("groups");
    assert_eq!(summary.group_count, 1);
    assert_eq!(summary.protected_copy_count, 0);
    assert_eq!(summary.groups[0].members.len(), 2);
    assert_eq!(summary.groups[0].reclaimable_bytes, payload.len() as u64);
    assert_eq!(
        summary.groups[0].total_occupied_bytes,
        (payload.len() as u64) * 2
    );

    // Protect one copy: reclaimable stays 1 copy (the unprotected one).
    db.set_copy_protected(id_b, true, Some("primary backup".to_owned()))
        .await
        .expect("protect b");
    let after_one = db
        .list_verified_duplicate_groups(10, 0)
        .await
        .expect("groups 1");
    assert_eq!(after_one.protected_copy_count, 1);
    assert_eq!(after_one.groups[0].reclaimable_bytes, payload.len() as u64);

    // Protect both copies: reclaimable drops to 0.
    db.set_copy_protected(id_a, true, None)
        .await
        .expect("protect a");
    let after_both = db
        .list_verified_duplicate_groups(10, 0)
        .await
        .expect("groups 2");
    assert_eq!(after_both.protected_copy_count, 2);
    assert_eq!(after_both.groups[0].reclaimable_bytes, 0);

    // Lookup by exact BLAKE3 digest returns both verified copies for upload warnings.
    let matches = db
        .find_verified_by_blake3(digest, payload.len() as u64, 10)
        .await
        .expect("digest lookup");
    assert_eq!(matches.len(), 2);
    assert!(matches.iter().all(|m| m.is_protected));
    db.close().await.expect("close");
}
