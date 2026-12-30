//! Integration tests for `drivequilt_sync` covering backup, bidirectional sync,
//! conflict preservation/resolution, ignore rules, deletion guard, dry-run, and
//! `SQLite` baseline persistence/idempotency.

// Test fixtures use `expect` so failures identify the setup or assertion step.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use drivequilt_core::{OverwritePolicy, ProviderCapabilities, ProviderId, ProviderPath};
use drivequilt_metadata::{AccountRecord, MetadataDb};
use drivequilt_storage::{MemoryProvider, StorageProvider};
use drivequilt_sync::{
    ConflictResolution, DeletePolicy, SyncConflictKind, SyncEngine, SyncExecuteOptions, SyncMode,
    SyncPairConfig, SyncRunState, SyncStore,
};
use drivequilt_testkit::{read_all_bytes, temp_workspace, write_bytes};
use tokio_util::sync::CancellationToken;

struct TestEnv {
    _dir: tempfile::TempDir,
    db_path: std::path::PathBuf,
    db: MetadataDb,
    local: Arc<MemoryProvider>,
    remote: Arc<MemoryProvider>,
    engine: SyncEngine,
}

impl TestEnv {
    async fn new(account_id: &str) -> Self {
        let dir = temp_workspace().expect("temp workspace");
        let db_path = dir.path().join("metadata.db");
        let db = MetadataDb::open(&db_path, true).expect("open metadata db");
        db.upsert_account(AccountRecord {
            id: account_id.to_owned(),
            provider_kind: "memory".to_owned(),
            label: format!("label-{account_id}"),
            display_name: "Remote Test".to_owned(),
            root_locator: "memory://".to_owned(),
            volume_uuid: None,
            capabilities: ProviderCapabilities::default(),
            quota_total: None,
            quota_used: None,
            quota_shared: false,
            health_state: "online".to_owned(),
            priority: 0,
            last_sync_at: None,
            change_cursor: None,
            created_at: 0,
        })
        .await
        .expect("seed account");

        let local = Arc::new(
            MemoryProvider::new(ProviderId::new("local").expect("id"), "Local").expect("mem"),
        );
        let remote = Arc::new(
            MemoryProvider::new(ProviderId::new("remote").expect("id"), "Remote").expect("mem"),
        );
        let store = SyncStore::from_metadata_db(&db);
        let engine = SyncEngine::new(store);

        Self {
            _dir: dir,
            db_path,
            db,
            local,
            remote,
            engine,
        }
    }

    async fn put_local(&self, rel: &str, data: &[u8]) {
        let p = ProviderPath::parse(rel).expect("valid local path");
        write_bytes(self.local.as_ref(), &p, data, OverwritePolicy::Overwrite)
            .await
            .expect("write local");
    }

    async fn put_remote(&self, rel: &str, data: &[u8]) {
        let p = ProviderPath::parse(rel).expect("valid remote path");
        write_bytes(self.remote.as_ref(), &p, data, OverwritePolicy::Overwrite)
            .await
            .expect("write remote");
    }

    async fn get_local(&self, rel: &str) -> Vec<u8> {
        let p = ProviderPath::parse(rel).expect("valid local path");
        read_all_bytes(self.local.as_ref(), &p)
            .await
            .expect("read local")
    }

    async fn get_remote(&self, rel: &str) -> Vec<u8> {
        let p = ProviderPath::parse(rel).expect("valid remote path");
        read_all_bytes(self.remote.as_ref(), &p)
            .await
            .expect("read remote")
    }

    async fn local_exists(&self, rel: &str) -> bool {
        let p = ProviderPath::parse(rel).expect("valid local path");
        self.local.exists(&p).await.expect("exists local")
    }

    async fn remote_exists(&self, rel: &str) -> bool {
        let p = ProviderPath::parse(rel).expect("valid remote path");
        self.remote.exists(&p).await.expect("exists remote")
    }
}

fn default_opts(ts: &str) -> SyncExecuteOptions {
    SyncExecuteOptions {
        timestamp_label: Some(ts.to_owned()),
        ..SyncExecuteOptions::default()
    }
}

#[tokio::test]
async fn deletion_policy_survives_database_reopen_and_legacy_rows_fail_safe() {
    let env = TestEnv::new("acc-policy").await;
    let policies = [
        DeletePolicy::Mirror,
        DeletePolicy::Preserve,
        DeletePolicy::TrashOrArchive,
    ];
    for mode in [SyncMode::OneWayBackup, SyncMode::Bidirectional] {
        for policy in policies {
            let id = format!("{}-{}", mode.as_str(), policy.as_str());
            let mut pair = SyncPairConfig::new(&id, &id, mode, "", "acc-policy", "");
            pair.delete_policy = policy;
            pair.delete_guard_min_files = 2;
            pair.device_label = "test-device".to_owned();
            pair.archive_prefix = "archives/sync".to_owned();
            env.engine
                .store()
                .upsert_pair(&pair)
                .await
                .expect("save pair");
        }
    }

    // Use a fresh store to exercise the persisted representation rather than
    // the configuration values retained by the current engine.
    let reopened = SyncStore::new(&env.db_path);
    for mode in [SyncMode::OneWayBackup, SyncMode::Bidirectional] {
        for policy in policies {
            let id = format!("{}-{}", mode.as_str(), policy.as_str());
            let loaded = reopened
                .get_pair(&id)
                .await
                .expect("load pair")
                .expect("pair");
            assert_eq!(loaded.delete_policy, policy, "pair {id}");
            assert_eq!(loaded.delete_guard_min_files, 2, "pair {id}");
            assert_eq!(loaded.device_label, "test-device", "pair {id}");
            assert_eq!(loaded.archive_prefix, "archives/sync", "pair {id}");
        }
    }

    // A pre-fix bidirectional row with value 1 is ambiguous. Preserve is the
    // only safe interpretation: it cannot turn an old setting into deletion.
    let legacy_id = "bidirectional-trash_or_archive";
    let conn = rusqlite::Connection::open(&env.db_path).expect("open legacy database");
    conn.execute(
        "UPDATE sync_pairs SET soft_delete = 1 WHERE id = ?1",
        [legacy_id],
    )
    .expect("set legacy value");
    let legacy = reopened
        .get_pair(legacy_id)
        .await
        .expect("load legacy pair")
        .expect("legacy pair");
    assert_eq!(legacy.delete_policy, DeletePolicy::Preserve);
}

#[tokio::test]
async fn one_way_backup_preserves_remote_on_local_delete_and_archives_when_configured() {
    let env = TestEnv::new("acc-bk").await;
    let cancel = CancellationToken::new();

    let mut cfg = SyncPairConfig::new(
        "bk-pair",
        "Backup Pair",
        SyncMode::OneWayBackup,
        "",
        "acc-bk",
        "",
    );
    assert_eq!(cfg.delete_policy, DeletePolicy::Preserve);
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    env.put_local("docs/notes.txt", b"hello backup").await;
    env.put_local("docs/keep.txt", b"stay safe").await;

    let report1 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("backup run 1");
    assert_eq!(report1.state, SyncRunState::Completed);
    assert_eq!(report1.summary.pushed, 2);
    assert_eq!(env.get_remote("docs/notes.txt").await, b"hello backup");
    assert_eq!(env.get_remote("docs/keep.txt").await, b"stay safe");

    // Delete locally under Preserve policy: remote backup must remain intact!
    env.local
        .delete_file(&ProviderPath::parse("docs/notes.txt").expect("path"))
        .await
        .expect("delete local");
    let report2 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t2"),
            &cancel,
        )
        .await
        .expect("backup run 2");
    assert_eq!(report2.state, SyncRunState::Completed);
    assert_eq!(report2.summary.deleted_remote, 0);
    assert!(env.remote_exists("docs/notes.txt").await);

    // Switch to TrashOrArchive: deleted file moves into .drivequilt-archive/t3/...
    cfg.delete_policy = DeletePolicy::TrashOrArchive;
    cfg.delete_guard_min_files = 10; // avoid guard for this 2-file test
    let report3 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t3"),
            &cancel,
        )
        .await
        .expect("backup run 3");
    assert_eq!(report3.state, SyncRunState::Completed);
    assert_eq!(report3.summary.deleted_remote, 1);
    assert!(!env.remote_exists("docs/notes.txt").await);
    assert_eq!(
        env.get_remote(".drivequilt-archive/t3/docs/notes.txt")
            .await,
        b"hello backup"
    );
}

#[tokio::test]
async fn bidirectional_sync_pushes_pulls_and_renames_cleanly() {
    let env = TestEnv::new("acc-bi").await;
    let cancel = CancellationToken::new();

    let cfg = SyncPairConfig::new(
        "bi-pair",
        "Bidirectional Pair",
        SyncMode::Bidirectional,
        "",
        "acc-bi",
        "",
    );
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    // Seed initial state on both sides.
    env.put_local("shared.txt", b"initial content").await;
    env.put_remote("remote_only.txt", b"from remote").await;

    let r1 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("bi run 1");
    assert_eq!(r1.state, SyncRunState::Completed);
    assert_eq!(r1.summary.pushed, 1);
    assert_eq!(r1.summary.pulled, 1);
    assert_eq!(env.get_remote("shared.txt").await, b"initial content");
    assert_eq!(env.get_local("remote_only.txt").await, b"from remote");

    // Modify shared.txt on remote, rename remote_only.txt locally.
    env.put_remote("shared.txt", b"updated on remote").await;
    env.local
        .rename(
            &ProviderPath::parse("remote_only.txt").expect("old"),
            &ProviderPath::parse("renamed_local.txt").expect("new"),
            OverwritePolicy::Fail,
        )
        .await
        .expect("rename local");

    let r2 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t2"),
            &cancel,
        )
        .await
        .expect("bi run 2");
    assert_eq!(r2.state, SyncRunState::Completed);
    assert_eq!(r2.summary.pulled, 1);
    assert_eq!(r2.summary.renamed_remote, 1);
    assert_eq!(r2.summary.pushed, 0);
    assert_eq!(r2.summary.deleted_remote, 0);
    assert_eq!(env.get_local("shared.txt").await, b"updated on remote");
    assert!(!env.remote_exists("remote_only.txt").await);
    assert_eq!(env.get_remote("renamed_local.txt").await, b"from remote");
}

#[tokio::test]
async fn modified_modified_conflict_preserves_both_sides_and_resolves() {
    let env = TestEnv::new("acc-mm").await;
    let cancel = CancellationToken::new();

    let mut cfg = SyncPairConfig::new(
        "mm-pair",
        "MM Conflict Pair",
        SyncMode::Bidirectional,
        "",
        "acc-mm",
        "",
    );
    cfg.device_label = "laptop".to_owned();
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    // Establish baseline.
    env.put_local("report.txt", b"v1 baseline").await;
    env.engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t0"),
            &cancel,
        )
        .await
        .expect("baseline sync");

    // Diverge on both sides.
    env.put_local("report.txt", b"v2 local edit").await;
    env.put_remote("report.txt", b"v2 remote edit").await;

    let report = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("20261230T174500Z"),
            &cancel,
        )
        .await
        .expect("conflict sync");

    assert_eq!(report.state, SyncRunState::Completed);
    assert_eq!(report.summary.conflicts, 1);
    assert_eq!(report.conflicts_created.len(), 1);
    let conflict = &report.conflicts_created[0];
    assert_eq!(conflict.conflict_kind, SyncConflictKind::ModifiedModified);
    let preserved = conflict
        .preserved_path
        .as_deref()
        .expect("preserved conflict path");
    assert_eq!(preserved, "report.conflict-laptop-20261230T174500Z.txt");

    // Neither side lost!
    assert_eq!(env.get_local("report.txt").await, b"v2 local edit");
    assert_eq!(env.get_remote("report.txt").await, b"v2 remote edit");
    assert_eq!(env.get_local(preserved).await, b"v2 remote edit");

    // Stored unresolved conflict visible via helper.
    let open = env
        .engine
        .list_conflicts(&cfg.id, true)
        .await
        .expect("list conflicts");
    assert_eq!(open.len(), 1);

    // Explicitly resolve with KeepLocal -> remote updated to local content, baseline synced.
    let resolved = env
        .engine
        .resolve_conflict(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &conflict.id,
            ConflictResolution::KeepLocal,
            &default_opts("t-res"),
            &cancel,
        )
        .await
        .expect("resolve keep local");
    assert_eq!(resolved.resolution, Some(ConflictResolution::KeepLocal));
    assert_eq!(env.get_remote("report.txt").await, b"v2 local edit");
    assert_eq!(
        env.engine
            .list_conflicts(&cfg.id, true)
            .await
            .expect("list open")
            .len(),
        0
    );
}

#[tokio::test]
async fn modified_deleted_conflict_preserves_modified_copy_and_resolves() {
    let env = TestEnv::new("acc-md").await;
    let cancel = CancellationToken::new();

    let cfg = SyncPairConfig::new(
        "md-pair",
        "MD Conflict Pair",
        SyncMode::Bidirectional,
        "",
        "acc-md",
        "",
    );
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    env.put_local("budget.csv", b"row1,100").await;
    env.engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t0"),
            &cancel,
        )
        .await
        .expect("baseline sync");

    // Modify locally, delete remotely.
    env.put_local("budget.csv", b"row1,250").await;
    env.remote
        .delete_file(&ProviderPath::parse("budget.csv").expect("path"))
        .await
        .expect("delete remote");

    let report = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("md conflict sync");
    assert_eq!(report.summary.conflicts, 1);
    assert_eq!(report.summary.deleted_local, 0);
    assert_eq!(env.get_local("budget.csv").await, b"row1,250");
    assert!(!env.remote_exists("budget.csv").await);
    let conflict = &report.conflicts_created[0];
    assert_eq!(conflict.conflict_kind, SyncConflictKind::ModifiedDeleted);

    // Resolve with KeepBoth leaves local preserved and marks conflict resolved.
    let resolved = env
        .engine
        .resolve_conflict(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &conflict.id,
            ConflictResolution::KeepBoth,
            &default_opts("t2"),
            &cancel,
        )
        .await
        .expect("resolve keep both");
    assert_eq!(resolved.resolution, Some(ConflictResolution::KeepBoth));
    assert_eq!(env.get_local("budget.csv").await, b"row1,250");
}

#[tokio::test]
async fn ignore_rules_exclude_defaults_and_custom_globs() {
    let env = TestEnv::new("acc-ig").await;
    let cancel = CancellationToken::new();

    let mut cfg = SyncPairConfig::new(
        "ig-pair",
        "Ignore Pair",
        SyncMode::OneWayBackup,
        "",
        "acc-ig",
        "",
    );
    cfg.ignore_patterns = vec![
        "node_modules/".to_owned(),
        "*.log".to_owned(),
        "!important.log".to_owned(),
    ];
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    env.put_local("keep.txt", b"sync me").await;
    env.put_local("important.log", b"keep this log").await;
    env.put_local("temp.tmp", b"ignore").await;
    env.put_local("upload.part", b"ignore").await;
    env.put_local("sub/Thumbs.db", b"ignore").await;
    env.put_local(".DS_Store", b"ignore").await;
    env.put_local("desktop.ini", b"ignore").await;
    env.put_local(".drivequilt-stage/partial.bin", b"ignore")
        .await;
    env.put_local("app/node_modules/pkg/index.js", b"ignore")
        .await;
    env.put_local("debug.log", b"ignore").await;

    let report = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("ignore run");
    assert_eq!(report.summary.pushed, 2);
    assert!(env.remote_exists("keep.txt").await);
    assert!(env.remote_exists("important.log").await);
    for ignored in [
        "temp.tmp",
        "upload.part",
        "sub/Thumbs.db",
        ".DS_Store",
        "desktop.ini",
        ".drivequilt-stage/partial.bin",
        "app/node_modules/pkg/index.js",
        "debug.log",
    ] {
        assert!(
            !env.remote_exists(ignored).await,
            "expected '{ignored}' to be ignored"
        );
    }
}

#[tokio::test]
async fn deletion_guard_pauses_mass_deletes_until_overridden() {
    let env = TestEnv::new("acc-gd").await;
    let cancel = CancellationToken::new();

    let mut cfg = SyncPairConfig::new(
        "gd-pair",
        "Guard Pair",
        SyncMode::Bidirectional,
        "",
        "acc-gd",
        "",
    );
    cfg.delete_policy = DeletePolicy::Mirror;
    cfg.delete_guard_pct = 20;
    cfg.delete_guard_min_files = 5;
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    for i in 0..5 {
        env.put_local(&format!("file_{i}.txt"), format!("data-{i}").as_bytes())
            .await;
    }

    let r1 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("initial sync");
    assert_eq!(r1.summary.pushed, 5);

    // Delete 2 of 5 files (40% > 20% limit).
    env.local
        .delete_file(&ProviderPath::parse("file_0.txt").expect("p"))
        .await
        .expect("del 0");
    env.local
        .delete_file(&ProviderPath::parse("file_1.txt").expect("p"))
        .await
        .expect("del 1");

    let paused = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t2"),
            &cancel,
        )
        .await
        .expect("guard run");
    assert_eq!(paused.state, SyncRunState::PausedGuard);
    assert!(paused.summary.guard_triggered.is_some());
    // Remote files MUST remain untouched!
    assert!(env.remote_exists("file_0.txt").await);
    assert!(env.remote_exists("file_1.txt").await);

    // Explicit override allows deletes to execute.
    let override_opts = SyncExecuteOptions {
        allow_large_delete: true,
        timestamp_label: Some("t3".to_owned()),
        ..SyncExecuteOptions::default()
    };
    let resumed = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &override_opts,
            &cancel,
        )
        .await
        .expect("override run");
    assert_eq!(resumed.state, SyncRunState::Completed);
    assert_eq!(resumed.summary.deleted_remote, 2);
    assert!(!env.remote_exists("file_0.txt").await);
    assert!(!env.remote_exists("file_1.txt").await);
    assert!(env.remote_exists("file_2.txt").await);

    // Guard run was persisted in sync_runs.
    let runs = env
        .engine
        .store()
        .list_runs(&cfg.id, 10)
        .await
        .expect("runs");
    assert!(
        runs.iter()
            .any(|r| r.state == SyncRunState::PausedGuard && r.guard_triggered)
    );
}

#[tokio::test]
async fn dry_run_performs_zero_mutations() {
    let env = TestEnv::new("acc-dr").await;
    let cancel = CancellationToken::new();

    let cfg = SyncPairConfig::new(
        "dr-pair",
        "Dry Run Pair",
        SyncMode::Bidirectional,
        "",
        "acc-dr",
        "",
    );
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    env.put_local("a.txt", b"local only").await;
    env.put_remote("b.txt", b"remote only").await;

    let dry_opts = SyncExecuteOptions {
        dry_run: true,
        ..SyncExecuteOptions::default()
    };
    let report = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &dry_opts,
            &cancel,
        )
        .await
        .expect("dry run");

    assert_eq!(report.state, SyncRunState::Completed);
    assert!(report.summary.dry_run);
    assert_eq!(report.summary.pushed, 1);
    assert_eq!(report.summary.pulled, 1);
    assert_eq!(report.summary.bytes_transferred, 0);

    // Verify ZERO mutations on storage and SQLite.
    assert!(!env.remote_exists("a.txt").await);
    assert!(!env.local_exists("b.txt").await);
    assert!(
        env.engine
            .store()
            .load_baselines(&cfg.id)
            .await
            .expect("baselines")
            .is_empty()
    );
    assert_eq!(
        env.engine
            .store()
            .list_runs(&cfg.id, 10)
            .await
            .expect("runs")
            .len(),
        0
    );
}

#[tokio::test]
async fn baseline_persists_across_reopen_and_rerun_is_idempotent() {
    let env = TestEnv::new("acc-id").await;
    let cancel = CancellationToken::new();

    let cfg = SyncPairConfig::new(
        "id-pair",
        "Idempotent Pair",
        SyncMode::Bidirectional,
        "",
        "acc-id",
        "",
    );
    env.engine
        .store()
        .upsert_pair(&cfg)
        .await
        .expect("upsert pair");

    env.put_local("alpha.txt", b"alpha").await;
    env.put_local("sub/beta.txt", b"beta").await;

    let r1 = env
        .engine
        .execute(
            &cfg,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t1"),
            &cancel,
        )
        .await
        .expect("first sync");
    assert_eq!(r1.summary.pushed, 2);

    // Reopen fresh SyncStore handle against the same DB path.
    let reopened_store = SyncStore::new(&env.db_path);
    let loaded_pair = reopened_store
        .get_pair(&cfg.id)
        .await
        .expect("get pair")
        .expect("pair exists");
    assert!(loaded_pair.last_run_at.is_some());
    assert_eq!(
        reopened_store
            .load_baselines(&cfg.id)
            .await
            .expect("baselines")
            .len(),
        2
    );

    let reopened_engine = SyncEngine::new(reopened_store);
    let r2 = reopened_engine
        .execute(
            &loaded_pair,
            env.local.as_ref(),
            env.remote.as_ref(),
            &default_opts("t2"),
            &cancel,
        )
        .await
        .expect("second sync");
    assert_eq!(r2.state, SyncRunState::Completed);
    assert_eq!(r2.summary.pushed, 0);
    assert_eq!(r2.summary.pulled, 0);
    assert_eq!(r2.summary.deleted_local, 0);
    assert_eq!(r2.summary.deleted_remote, 0);
    assert_eq!(r2.summary.conflicts, 0);
    assert_eq!(r2.summary.unchanged, 2);
    assert_eq!(r2.summary.bytes_transferred, 0);

    // Keep db alive until end.
    env.db.checkpoint_truncate().await.expect("checkpoint");
}
