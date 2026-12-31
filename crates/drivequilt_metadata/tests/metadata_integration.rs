//! Integration tests for `drivequilt_metadata`: migrations, partial unique indexes,
//! FTS5 trigger sync, tiered Spacedrive-inspired indexing, cancellation, offline browse,
//! and corruption quarantine/recovery.

#![allow(clippy::expect_used)]

use bytes::Bytes;
use drivequilt_core::{OverwritePolicy, ProviderCapabilities, ProviderId, ProviderPath};
use drivequilt_metadata::{
    AccountRecord, EntryRecord, IndexMode, IndexOptions, LATEST_SCHEMA_VERSION, MetadataDb,
    MetadataError, index_provider,
};
use drivequilt_storage::{LocalFsProvider, StorageProvider};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

fn sample_account(id: &str, label: &str, health: &str) -> AccountRecord {
    AccountRecord {
        id: id.to_owned(),
        provider_kind: "google_drive".to_owned(),
        label: label.to_owned(),
        display_name: label.to_owned(),
        root_locator: "gdrive://My Drive".to_owned(),
        volume_uuid: None,
        capabilities: ProviderCapabilities::default(),
        quota_total: Some(15_000_000_000),
        quota_used: Some(1_000_000_000),
        quota_shared: true,
        health_state: health.to_owned(),
        priority: 0,
        last_sync_at: None,
        change_cursor: None,
        created_at: 1_700_000_000_000,
    }
}

fn sample_entry(
    account_id: &str,
    native_id: Option<&str>,
    name: &str,
    logical_path: &str,
    parent_key: &str,
    size: u64,
    indexed_at: i64,
) -> EntryRecord {
    EntryRecord {
        id: 0,
        account_id: account_id.to_owned(),
        native_id: native_id.map(str::to_owned),
        parent_key: parent_key.to_owned(),
        name: name.to_owned(),
        name_folded: name.to_lowercase(),
        logical_path: logical_path.to_owned(),
        entry_kind: "file".to_owned(),
        size_bytes: Some(size),
        mime_type: None,
        extension: EntryRecord::extract_extension(name),
        modified_at: Some(1_700_000_000_000),
        checksum_kind: None,
        checksum_value: None,
        is_trashed: false,
        is_shared: false,
        indexed_at,
    }
}

#[tokio::test]
async fn shallow_rescan_invalidates_changed_or_unknown_content_checksums() {
    let tmp = TempDir::new().expect("temp dir");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("open db");
    db.upsert_account(sample_account("acc", "local", "online"))
        .await
        .expect("account");

    // Exercise both native-id and path-keyed upserts, including same-size edits.
    for native_id in [None, Some("stable-id")] {
        let path = if native_id.is_some() {
            "/native.txt"
        } else {
            "/路径.txt"
        };
        let original = sample_entry("acc", native_id, "路径.txt", path, "/", 8, 100);
        for mutation in 0..5 {
            let mut verified = original.clone();
            verified.checksum_kind = Some("blake3".to_owned());
            verified.checksum_value = Some("a".repeat(64));
            db.upsert_entries_batch(vec![verified])
                .await
                .expect("verified");
            let mut rescanned = original.clone();
            rescanned.indexed_at = 200;
            match mutation {
                0 => rescanned.size_bytes = Some(9),
                1 => rescanned.modified_at = original.modified_at.map(|value| value + 1),
                2 => rescanned.modified_at = None,
                3 => rescanned.size_bytes = None,
                _ => rescanned.entry_kind = "virtual_doc".to_owned(),
            }
            db.upsert_entries_batch(vec![rescanned])
                .await
                .expect("rescan");
            let conn = db.open_reader().expect("reader");
            let pair: (Option<String>, Option<String>) = conn.query_row(
                "SELECT checksum_kind, checksum_value FROM entries WHERE account_id = 'acc' AND logical_path = ?1",
                [path], |row| Ok((row.get(0)?, row.get(1)?)),
            ).expect("checksum");
            assert_eq!(
                pair,
                (None, None),
                "mutation {mutation}, native {native_id:?}"
            );
        }

        let mut verified = original.clone();
        verified.checksum_kind = Some("blake3".to_owned());
        verified.checksum_value = Some("b".repeat(64));
        db.upsert_entries_batch(vec![verified])
            .await
            .expect("verified");
        let mut unchanged = original;
        unchanged.indexed_at = 300;
        db.upsert_entries_batch(vec![unchanged])
            .await
            .expect("unchanged");
        let conn = db.open_reader().expect("reader");
        let digest: Option<String> = conn
            .query_row(
                "SELECT checksum_value FROM entries WHERE logical_path = ?1",
                [path],
                |row| row.get(0),
            )
            .expect("preserved checksum");
        assert_eq!(digest, Some("b".repeat(64)));
    }
    db.close().await.expect("close");
}

#[tokio::test]
async fn incomplete_checksum_pair_rejects_entire_batch() {
    let tmp = TempDir::new().expect("temp dir");
    let db = MetadataDb::open(tmp.path().join("metadata.db"), true).expect("open db");
    db.upsert_account(sample_account("acc", "local", "online"))
        .await
        .expect("account");
    for pair in [
        (Some("blake3"), None),
        (None, Some("digest")),
        (Some(""), Some("digest")),
        (Some("blake3"), Some("")),
    ] {
        let good = sample_entry("acc", None, "good", "/good", "/", 8, 100);
        let mut bad = sample_entry("acc", None, "bad", "/bad", "/", 8, 100);
        bad.checksum_kind = pair.0.map(str::to_owned);
        bad.checksum_value = pair.1.map(str::to_owned);
        assert!(matches!(
            db.upsert_entries_batch(vec![good, bad]).await,
            Err(drivequilt_metadata::MetadataError::InvalidChecksum)
        ));
        assert_eq!(db.stats().await.expect("stats").total_entries, 0);
    }
    db.close().await.expect("close");
}

#[tokio::test]
async fn migrations_idempotent_and_partial_unique_indexes_work() {
    let tmp = TempDir::new().expect("temp dir");
    let db_path = tmp.path().join("metadata.db");

    {
        let db = MetadataDb::open(&db_path, true).expect("open db");
        assert_eq!(db.schema_version(), LATEST_SCHEMA_VERSION);
        db.upsert_account(sample_account("acc-1", "gdrive-a", "online"))
            .await
            .expect("upsert acct");

        // Duplicate filenames with distinct Google Drive native IDs must both coexist!
        let batch = vec![
            sample_entry(
                "acc-1",
                Some("fid_1"),
                "notes.txt",
                "/notes.txt",
                "/",
                12,
                100,
            ),
            sample_entry(
                "acc-1",
                Some("fid_2"),
                "notes.txt",
                "/notes.txt",
                "/",
                34,
                100,
            ),
            // Local/null native_id upserts idempotently by logical_path.
            sample_entry("acc-1", None, "local.pdf", "/local.pdf", "/", 50, 100),
            sample_entry("acc-1", None, "local.pdf", "/local.pdf", "/", 99, 101),
        ];
        db.upsert_entries_batch(batch).await.expect("batch upsert");

        let stats = db.stats().await.expect("stats");
        assert_eq!(stats.total_entries, 3);
        assert_eq!(stats.file_count, 3);
        assert_eq!(stats.total_indexed_bytes, 12 + 34 + 99);
        db.close().await.expect("close");
    }

    // Re-open must be idempotent and keep all rows intact.
    let db2 = MetadataDb::open(&db_path, true).expect("reopen");
    assert_eq!(db2.schema_version(), LATEST_SCHEMA_VERSION);
    assert_eq!(db2.stats().await.expect("stats2").total_entries, 3);

    // Confirm FTS5 trigger sync reflects deletions immediately.
    let pruned = db2
        .prune_stale_entries("acc-1".to_owned(), 101)
        .await
        .expect("prune");
    assert_eq!(pruned, 2);
    let reader = db2.open_reader().expect("reader");
    let fts_count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM entries_fts WHERE entries_fts MATCH '\"notes\"*'",
            [],
            |r| r.get(0),
        )
        .expect("fts query");
    assert_eq!(fts_count, 0);
    let local_count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM entries_fts WHERE entries_fts MATCH '\"local\"*'",
            [],
            |r| r.get(0),
        )
        .expect("fts local");
    assert_eq!(local_count, 1);
}

#[tokio::test]
async fn tiered_indexer_computes_full_and_partial_blake3_and_preserves_offline_browse() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path().join("store");
    std::fs::create_dir_all(&root).expect("mkdir");
    let db_path = tmp.path().join("metadata.db");

    let provider =
        LocalFsProvider::new(ProviderId::new("docs").expect("pid"), "Docs", &root).expect("local");

    let small_path = ProviderPath::parse("reports/small.txt").expect("p");
    let mut w = provider
        .open_writer(&small_path, OverwritePolicy::Overwrite)
        .await
        .expect("writer");
    w.write_chunk(Bytes::from_static(b"hello spacedrive pattern"))
        .await
        .expect("write");
    let _ = w.finish().await.expect("finish");

    // Large file > 128 KiB triggers fast partial content-identity fingerprint (`blake3-partial`).
    let large_path = ProviderPath::parse("videos/big.bin").expect("p");
    let mut w2 = provider
        .open_writer(&large_path, OverwritePolicy::Overwrite)
        .await
        .expect("writer2");
    w2.write_chunk(Bytes::from(vec![0x42u8; 200 * 1024]))
        .await
        .expect("write2");
    let _ = w2.finish().await.expect("finish2");

    let db = MetadataDb::open(&db_path, true).expect("open db");
    let cancel = CancellationToken::new();

    // Deep mode is honestly unsupported in Phase 3.
    let deep_err = index_provider(
        &db,
        &provider,
        &ProviderPath::root(),
        &IndexOptions {
            mode: IndexMode::Deep,
            ..IndexOptions::default()
        },
        &cancel,
    )
    .await
    .expect_err("deep unsupported");
    assert!(matches!(deep_err, MetadataError::Unsupported(_)));

    let summary = index_provider(
        &db,
        &provider,
        &ProviderPath::root(),
        &IndexOptions {
            mode: IndexMode::Content,
            batch_size: 64,
            prune_stale: true,
        },
        &cancel,
    )
    .await
    .expect("index content");
    assert_eq!(summary.state, "completed");
    assert!(summary.entries_written >= 4);

    // Simulate provider going offline and confirm metadata remains browsable.
    let accounts = db.list_accounts().await.expect("accounts");
    db.update_account_health(accounts[0].id.clone(), "offline".to_owned(), None)
        .await
        .expect("mark offline");
    drop(provider);
    std::fs::remove_dir_all(&root).expect("remove source dir");

    let reports = db
        .list_children_offline("docs".to_owned(), "/reports".to_owned(), false, 50, 0)
        .await
        .expect("offline list");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].checksum_kind.as_deref(), Some("blake3"));

    let videos = db
        .list_children_offline("docs".to_owned(), "/videos".to_owned(), false, 50, 0)
        .await
        .expect("offline videos");
    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0].checksum_kind.as_deref(), Some("blake3-partial"));
}

#[tokio::test]
async fn cancelled_index_never_prunes_existing_rows() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path().join("store");
    std::fs::create_dir_all(&root).expect("mkdir");
    let provider =
        LocalFsProvider::new(ProviderId::new("keep").expect("pid"), "Keep", &root).expect("local");
    let db = MetadataDb::open(tmp.path().join("meta.db"), true).expect("open db");

    db.upsert_account(sample_account("a1", "keep", "online"))
        .await
        .expect("acct");
    db.upsert_entries_batch(vec![sample_entry(
        "a1",
        None,
        "keep_me.txt",
        "/keep_me.txt",
        "/",
        10,
        10,
    )])
    .await
    .expect("seed");

    let cancel = CancellationToken::new();
    cancel.cancel();
    let err = index_provider(
        &db,
        &provider,
        &ProviderPath::root(),
        &IndexOptions::default(),
        &cancel,
    )
    .await
    .expect_err("should cancel");
    assert!(matches!(err, MetadataError::Cancelled));
    assert_eq!(db.stats().await.expect("stats").total_entries, 1);
}

#[tokio::test]
async fn corrupt_database_is_quarantined_and_rebuilt() {
    let tmp = TempDir::new().expect("temp dir");
    let db_path = tmp.path().join("metadata.db");
    std::fs::write(
        &db_path,
        b"this is definitely not a valid sqlite database file",
    )
    .expect("corrupt");

    let report = MetadataDb::open_with_recovery(&db_path).expect("recover");
    let quarantined = report.quarantined_path.expect("quarantine path");
    assert!(quarantined.exists(), "corrupt DB must be preserved");
    assert_eq!(report.db.schema_version(), LATEST_SCHEMA_VERSION);
    assert_eq!(report.db.stats().await.expect("stats").total_entries, 0);
}

#[tokio::test]
async fn migrations_create_pool_sync_and_replica_tables() {
    assert_eq!(LATEST_SCHEMA_VERSION, 6);
    let tmp = TempDir::new().expect("temp dir");
    let db_path = tmp.path().join("metadata.db");
    let db = MetadataDb::open(&db_path, true).expect("open db");
    assert_eq!(db.schema_version(), LATEST_SCHEMA_VERSION);
    db.close().await.expect("close");

    let conn = rusqlite::Connection::open(&db_path).expect("raw open");
    for table in [
        "pools",
        "pool_members",
        "sync_pairs",
        "sync_baselines",
        "sync_runs",
        "sync_conflicts",
        "replica_health",
        "backup_schedules",
        "backup_snapshots",
        "backup_snapshot_entries",
        "backup_restore_runs",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("query sqlite_master");
        assert_eq!(count, 1, "expected table '{table}' from migrations");
    }
}

#[tokio::test]
async fn migration_0003_upgrades_existing_sync_pairs_conservatively() {
    let tmp = TempDir::new().expect("temp dir");
    let db_path = tmp.path().join("legacy.db");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open legacy db");
        conn.execute_batch(include_str!("../migrations/0001_initial.sql"))
            .expect("apply migration 1");
        conn.execute_batch(include_str!("../migrations/0002_pool_sync.sql"))
            .expect("apply migration 2");
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL);
             INSERT INTO schema_migrations VALUES (1, '0001_initial', 0), (2, '0002_pool_sync', 0);
             INSERT INTO accounts (id, provider_kind, label, display_name, root_locator,
                capabilities, health_state, created_at)
             VALUES ('account', 'memory', 'account', 'Account', 'memory://', '{}', 'online', 0);
             INSERT INTO sync_pairs (id, name, mode, local_root, remote_account_id, remote_root,
                ignore_patterns_json, delete_guard_pct, soft_delete, enabled, created_at, updated_at)
             VALUES ('old', 'Old pair', 'bidirectional', '', 'account', '', '[]', 20, 1, 1, 0, 0);",
        )
        .expect("seed legacy pair");
    }

    let db = MetadataDb::open(&db_path, true).expect("upgrade legacy db");
    assert_eq!(db.schema_version(), LATEST_SCHEMA_VERSION);
    db.close().await.expect("close upgraded db");
    let conn = rusqlite::Connection::open(&db_path).expect("reopen upgraded db");
    let (min_files, device, archive): (i64, String, String) = conn
        .query_row(
            "SELECT delete_guard_min_files, device_label, archive_prefix FROM sync_pairs WHERE id = 'old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("read migrated settings");
    assert_eq!(min_files, 0);
    assert_eq!(device, "local");
    assert_eq!(archive, ".drivequilt-archive");
}

struct FailingReadProvider {
    desc: drivequilt_core::ProviderDescriptor,
    entry: drivequilt_core::EntryMetadata,
}

type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

impl StorageProvider for FailingReadProvider {
    fn descriptor(&self) -> drivequilt_core::ProviderDescriptor {
        self.desc.clone()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.desc.capabilities
    }

    fn health<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, drivequilt_core::ProviderHealth>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { drivequilt_core::ProviderHealth::Online })
    }

    fn quota<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<drivequilt_core::QuotaInfo>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "quota".to_owned(),
            })
        })
    }

    fn list<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<Vec<drivequilt_core::EntryMetadata>>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let is_root = path.is_root();
        let entry = self.entry.clone();
        Box::pin(async move {
            if is_root {
                Ok(vec![entry])
            } else {
                Ok(Vec::new())
            }
        })
    }

    fn stat<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<drivequilt_core::EntryMetadata>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let entry = self.entry.clone();
        Box::pin(async move { Ok(entry) })
    }

    fn exists<'life0, 'life1, 'async_trait>(
        &'life0 self,
        path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let hit = path.is_root() || path == &self.entry.path;
        Box::pin(async move { Ok(hit) })
    }

    fn create_dir<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<()>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "create_dir".to_owned(),
            })
        })
    }

    fn read_stream<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
        _range: Option<std::ops::Range<u64>>,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<drivequilt_storage::BoxByteStream>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async {
            Err(drivequilt_core::DriveQuiltError::Internal(
                "simulated read failure during content indexing".to_owned(),
            ))
        })
    }

    fn read_range<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
        _range: std::ops::Range<u64>,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<Bytes>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async {
            Err(drivequilt_core::DriveQuiltError::Internal(
                "simulated range failure during content indexing".to_owned(),
            ))
        })
    }

    fn open_writer<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
        _policy: OverwritePolicy,
    ) -> BoxFut<
        'async_trait,
        drivequilt_core::DriveQuiltResult<Box<dyn drivequilt_storage::StorageWriter>>,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "write".to_owned(),
            })
        })
    }

    fn delete_file<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<()>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "delete_file".to_owned(),
            })
        })
    }

    fn delete_empty_dir<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _path: &'life1 ProviderPath,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<()>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "delete_empty_dir".to_owned(),
            })
        })
    }

    fn copy<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _from: &'life1 ProviderPath,
        _to: &'life2 ProviderPath,
        _policy: OverwritePolicy,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<drivequilt_core::EntryMetadata>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "copy".to_owned(),
            })
        })
    }

    fn rename<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _from: &'life1 ProviderPath,
        _to: &'life2 ProviderPath,
        _policy: OverwritePolicy,
    ) -> BoxFut<'async_trait, drivequilt_core::DriveQuiltResult<()>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let provider = self.desc.id.to_string();
        Box::pin(async move {
            Err(drivequilt_core::DriveQuiltError::UnsupportedOperation {
                provider,
                operation: "rename".to_owned(),
            })
        })
    }
}

#[tokio::test]
async fn content_index_propagates_read_errors_and_records_failed_run() {
    let tmp = TempDir::new().expect("temp dir");
    let db_path = tmp.path().join("meta.db");
    let db = MetadataDb::open(&db_path, true).expect("open db");

    let provider = FailingReadProvider {
        desc: drivequilt_core::ProviderDescriptor {
            id: ProviderId::new("flaky").expect("pid"),
            display_name: "Flaky".to_owned(),
            kind: drivequilt_core::ProviderKind::LocalFs,
            location: "mock://flaky".to_owned(),
            capabilities: ProviderCapabilities {
                range_read: false,
                ..ProviderCapabilities::default()
            },
        },
        entry: drivequilt_core::EntryMetadata {
            path: ProviderPath::parse("broken.bin").expect("path"),
            name: "broken.bin".to_owned(),
            kind: drivequilt_core::EntryKind::File,
            size_bytes: Some(1024),
            modified_at: None,
            content_type: None,
            etag: None,
            checksum: None,
            file_id: None,
            dir_id: None,
        },
    };

    let cancel = CancellationToken::new();
    let err = index_provider(
        &db,
        &provider,
        &ProviderPath::root(),
        &IndexOptions {
            mode: IndexMode::Content,
            batch_size: 64,
            prune_stale: true,
        },
        &cancel,
    )
    .await
    .expect_err("content indexing must propagate read failure");
    assert!(
        err.to_string().contains("simulated read failure"),
        "unexpected error: {err}"
    );
    db.close().await.expect("close");

    let conn = rusqlite::Connection::open(&db_path).expect("reopen");
    let (state, msg): (String, Option<String>) = conn
        .query_row(
            "SELECT state, error_message FROM index_runs ORDER BY started_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("query index run");
    assert_eq!(state, "failed");
    assert!(
        msg.unwrap_or_default().contains("simulated read failure"),
        "index_runs error_message should preserve root cause"
    );
}
