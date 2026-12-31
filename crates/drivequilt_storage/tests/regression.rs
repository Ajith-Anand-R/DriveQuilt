//! Expanded Phase 1 regression tests for config, registry concurrency,
//! local filesystem edge cases, and download staging cleanup.

// Integration test harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, OverwritePolicy, ProviderId, ProviderPath, TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    DriveQuiltConfig, LocalFsProvider, LocalProviderConfig, MemoryProvider, ProgressCallback,
    StorageProvider, StorageRegistry, TransferEndpoint, download_to_local_file, upload_local_file,
};
use drivequilt_testkit::{FaultInjectingProvider, temp_workspace};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn local_writer_never_replaces_a_destination_created_before_finish() {
    let temp = temp_workspace().expect("temp");
    let provider =
        LocalFsProvider::new(ProviderId::new("local").expect("id"), "Local", temp.path())
            .expect("provider");
    assert!(provider.capabilities().create_no_replace);
    for (index, policy) in [OverwritePolicy::Fail, OverwritePolicy::Skip]
        .into_iter()
        .enumerate()
    {
        let path = ProviderPath::parse(format!("race-{index}.txt")).expect("path");
        let mut writer = provider
            .open_writer(&path, policy)
            .await
            .expect("open absent destination");
        writer
            .write_chunk(Bytes::from_static(b"new content"))
            .await
            .expect("stage");
        std::fs::write(temp.path().join(path.as_str()), b"racing existing target")
            .expect("concurrent creation");
        assert!(matches!(
            writer.finish().await,
            Err(DriveQuiltError::AlreadyExists { .. })
        ));
        assert_eq!(
            std::fs::read(temp.path().join(path.as_str())).expect("preserved"),
            b"racing existing target"
        );
    }
    assert_eq!(
        std::fs::read_dir(temp.path().join(".drivequilt-stage"))
            .expect("staging")
            .count(),
        0
    );
}

#[test]
fn old_capability_snapshots_default_to_no_atomic_create_guarantee() {
    let mut snapshot =
        serde_json::to_value(drivequilt_core::ProviderCapabilities::default()).expect("snapshot");
    snapshot
        .as_object_mut()
        .expect("object")
        .remove("create_no_replace");
    let capabilities: drivequilt_core::ProviderCapabilities =
        serde_json::from_value(snapshot).expect("legacy snapshot");
    assert!(!capabilities.create_no_replace);
}

#[test]
fn config_round_trip_and_validation_errors() {
    let tmp = temp_workspace().expect("tmp");
    let cfg_path = tmp.path().join("config.toml");

    // Missing config returns default empty config.
    let empty = DriveQuiltConfig::load_from(&cfg_path).expect("load default");
    assert_eq!(empty.local_providers.len(), 0);

    let mut cfg = DriveQuiltConfig::default();
    let docs_id = ProviderId::new("docs").expect("id");
    cfg.add_local(LocalProviderConfig {
        id: docs_id.clone(),
        name: "My Docs".to_owned(),
        root_path: tmp.path().to_path_buf(),
    })
    .expect("add");
    assert!(matches!(
        cfg.add_local(LocalProviderConfig {
            id: docs_id,
            name: "Dup".to_owned(),
            root_path: tmp.path().to_path_buf(),
        }),
        Err(DriveQuiltError::DuplicateProvider { .. })
    ));

    cfg.save_to(&cfg_path).expect("save");
    let reloaded = DriveQuiltConfig::load_from(&cfg_path).expect("reload");
    assert_eq!(reloaded.local_providers.len(), 1);
    assert_eq!(reloaded.local_providers[0].name, "My Docs");

    // Corrupt TOML fails clearly.
    std::fs::write(&cfg_path, "schema_version = [broken").expect("corrupt");
    assert!(matches!(
        DriveQuiltConfig::load_from(&cfg_path),
        Err(DriveQuiltError::InvalidConfig { .. })
    ));

    // Unsupported schema version fails clearly.
    std::fs::write(&cfg_path, "schema_version = 999\n").expect("bad ver");
    assert!(matches!(
        DriveQuiltConfig::load_from(&cfg_path),
        Err(DriveQuiltError::InvalidConfig { .. })
    ));
}

#[tokio::test]
async fn registry_supports_concurrent_registration_and_resolution() {
    let registry = Arc::new(StorageRegistry::new());
    let mut handles = Vec::new();
    for i in 0..16u32 {
        let reg = Arc::clone(&registry);
        handles.push(tokio::spawn(async move {
            let pid = ProviderId::new(format!("mem-{i}")).expect("id");
            let provider: Arc<dyn StorageProvider> =
                Arc::new(MemoryProvider::new(pid.clone(), format!("Mem {i}")).expect("mem"));
            reg.register(provider).expect("register");
            let vp = VirtualPath::parse(format!("/{pid}/file.txt")).expect("vp");
            let (resolved, rel) = reg.resolve(&vp).expect("resolve");
            assert_eq!(resolved.descriptor().id, pid);
            assert_eq!(rel.as_str(), "file.txt");
        }));
    }
    for h in handles {
        h.await.expect("join");
    }
    assert_eq!(registry.len().expect("len"), 16);
}

#[tokio::test]
async fn download_cleans_up_staging_file_on_fault_and_preserves_existing() {
    let tmp = temp_workspace().expect("tmp");
    let root = tmp.path().join("src_root");
    std::fs::create_dir_all(&root).expect("mkdir");
    let local = Arc::new(
        LocalFsProvider::new(ProviderId::new("src").expect("id"), "Src", &root).expect("local"),
    );

    let rel = ProviderPath::parse("doc.bin").expect("rel");
    let vp = VirtualPath::from_parts(&local.descriptor().id, &rel);
    let mut w = local
        .open_writer(&rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    w.write_chunk(Bytes::from_static(b"original remote data"))
        .await
        .expect("write");
    let _ = w.finish().await.expect("finish");

    let faulty = Arc::new(FaultInjectingProvider::new(local));
    faulty.set_fail_reads(true);

    let dst_file = tmp.path().join("target.bin");
    let opts = TransferOptions::default();
    let cancel = CancellationToken::new();
    let res = download_to_local_file(
        TransferEndpoint {
            provider: faulty.as_ref(),
            path: &rel,
            label: &vp,
        },
        &dst_file,
        &opts,
        &cancel,
        None,
    )
    .await;
    assert!(matches!(
        res,
        Err(DriveQuiltError::TransferInterrupted { .. })
    ));
    assert!(!dst_file.exists());
    // Ensure no leftover .drivequilt-part-* files remain.
    let leftover = std::fs::read_dir(tmp.path())
        .expect("readdir")
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .contains(".drivequilt-part-")
        });
    assert!(!leftover, "staging file was not cleaned up");
}

#[tokio::test]
async fn failed_download_commit_preserves_target_and_cleans_stage() {
    let tmp = temp_workspace().expect("tmp");
    let remote = MemoryProvider::new(ProviderId::new("remote").expect("id"), "Remote")
        .expect("memory provider");
    let rel = ProviderPath::parse("new.bin").expect("path");
    let vp = VirtualPath::from_parts(&remote.descriptor().id, &rel);
    let mut writer = remote
        .open_writer(&rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    writer
        .write_chunk(Bytes::from_static(b"replacement"))
        .await
        .expect("write");
    writer.finish().await.expect("finish");

    let target = tmp.path().join("existing");
    std::fs::create_dir(&target).expect("create destination directory");
    std::fs::write(target.join("keep.txt"), b"keep").expect("write existing content");
    let result = download_to_local_file(
        TransferEndpoint {
            provider: &remote,
            path: &rel,
            label: &vp,
        },
        &target,
        &TransferOptions {
            overwrite: OverwritePolicy::Overwrite,
            ..TransferOptions::default()
        },
        &CancellationToken::new(),
        None,
    )
    .await;
    assert!(matches!(result, Err(DriveQuiltError::Io { .. })));
    assert_eq!(
        std::fs::read(target.join("keep.txt")).expect("read preserved content"),
        b"keep"
    );
    assert!(
        std::fs::read_dir(tmp.path())
            .expect("read directory")
            .filter_map(Result::ok)
            .all(|entry| !entry
                .file_name()
                .to_string_lossy()
                .contains(".drivequilt-part-")),
        "staging file must be removed after a failed commit"
    );
}

#[tokio::test]
async fn download_overwrite_replaces_existing_file() {
    let tmp = temp_workspace().expect("tmp");
    let remote = MemoryProvider::new(ProviderId::new("remote").expect("id"), "Remote")
        .expect("memory provider");
    let rel = ProviderPath::parse("new.bin").expect("path");
    let vp = VirtualPath::from_parts(&remote.descriptor().id, &rel);
    let mut writer = remote
        .open_writer(&rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    writer
        .write_chunk(Bytes::from_static(b"replacement"))
        .await
        .expect("write");
    writer.finish().await.expect("finish");

    let target = tmp.path().join("existing.bin");
    std::fs::write(&target, b"old").expect("old destination");
    download_to_local_file(
        TransferEndpoint {
            provider: &remote,
            path: &rel,
            label: &vp,
        },
        &target,
        &TransferOptions {
            overwrite: OverwritePolicy::Overwrite,
            ..TransferOptions::default()
        },
        &CancellationToken::new(),
        None,
    )
    .await
    .expect("replace destination");
    assert_eq!(
        std::fs::read(target).expect("read destination"),
        b"replacement"
    );
}

#[tokio::test]
async fn download_fail_and_skip_do_not_replace_target_created_during_transfer() {
    let tmp = temp_workspace().expect("tmp");
    let remote = MemoryProvider::new(ProviderId::new("remote").expect("id"), "Remote")
        .expect("memory provider");
    let rel = ProviderPath::parse("new.bin").expect("path");
    let vp = VirtualPath::from_parts(&remote.descriptor().id, &rel);
    let mut writer = remote
        .open_writer(&rel, OverwritePolicy::Fail)
        .await
        .expect("writer");
    writer
        .write_chunk(Bytes::from_static(b"downloaded"))
        .await
        .expect("write");
    writer.finish().await.expect("finish");

    for policy in [OverwritePolicy::Fail, OverwritePolicy::Skip] {
        let target = tmp.path().join(format!("race-{policy:?}.bin"));
        let created = Arc::new(AtomicBool::new(false));
        let callback: ProgressCallback = {
            let target = target.clone();
            let created = Arc::clone(&created);
            Arc::new(move |_| {
                if !created.swap(true, Ordering::SeqCst) {
                    std::fs::write(&target, b"other process").expect("create racing target");
                }
            })
        };
        let result = download_to_local_file(
            TransferEndpoint {
                provider: &remote,
                path: &rel,
                label: &vp,
            },
            &target,
            &TransferOptions {
                overwrite: policy,
                ..TransferOptions::default()
            },
            &CancellationToken::new(),
            Some(&callback),
        )
        .await;
        assert!(created.load(Ordering::SeqCst));
        match policy {
            OverwritePolicy::Fail => {
                assert!(matches!(result, Err(DriveQuiltError::AlreadyExists { .. })));
            }
            OverwritePolicy::Skip => assert!(result.expect("skipped result").skipped),
            OverwritePolicy::Overwrite => unreachable!("not part of this test"),
        }
        assert_eq!(
            std::fs::read(&target).expect("racing target"),
            b"other process"
        );
    }
}

#[tokio::test]
async fn memory_rename_fallback_verifies_copy_before_source_delete() {
    let provider =
        MemoryProvider::new(ProviderId::new("mem").expect("id"), "Memory").expect("provider");
    let source = ProviderPath::parse("source.txt").expect("source");
    let target = ProviderPath::parse("renamed.txt").expect("target");
    let mut writer = provider
        .open_writer(&source, OverwritePolicy::Fail)
        .await
        .expect("open source");
    writer
        .write_chunk(Bytes::from_static(b"precious"))
        .await
        .expect("write source");
    writer.finish().await.expect("finish source");

    provider
        .rename(&source, &target, OverwritePolicy::Fail)
        .await
        .expect("rename");
    assert!(!provider.exists(&source).await.expect("source existence"));
    assert_eq!(
        provider
            .stat(&target)
            .await
            .expect("target metadata")
            .size_bytes,
        Some(8)
    );
    let mut existing = provider
        .open_writer(&source, OverwritePolicy::Fail)
        .await
        .expect("open existing destination");
    existing
        .write_chunk(Bytes::from_static(b"other"))
        .await
        .expect("write existing destination");
    existing
        .finish()
        .await
        .expect("finish existing destination");
    provider
        .rename(&target, &source, OverwritePolicy::Skip)
        .await
        .expect("skip rename");
    assert!(provider.exists(&target).await.expect("source retained"));
    assert_eq!(
        provider
            .stat(&source)
            .await
            .expect("existing metadata")
            .size_bytes,
        Some(5)
    );

    let racing = ProviderPath::parse("racing.txt").expect("racing path");
    let mut pending = provider
        .open_writer(&racing, OverwritePolicy::Fail)
        .await
        .expect("open racing destination");
    pending
        .write_chunk(Bytes::from_static(b"racing destination"))
        .await
        .expect("write racing destination");
    let rename_provider = provider.clone();
    let rename_source = target.clone();
    let rename_target = racing.clone();
    let rename_task = tokio::spawn(async move {
        rename_provider
            .rename(&rename_source, &rename_target, OverwritePolicy::Skip)
            .await
    });
    pending.finish().await.expect("commit racing destination");
    rename_task.await.expect("rename task").expect("skip race");
    assert!(provider.exists(&target).await.expect("source retained"));
    assert_eq!(
        provider
            .stat(&racing)
            .await
            .expect("racing metadata")
            .size_bytes,
        Some(18)
    );
}

#[tokio::test]
async fn upload_zero_byte_and_overwrite_skip_preserve_existing() {
    let tmp = temp_workspace().expect("tmp");
    let src_empty = tmp.path().join("empty.bin");
    let src_new = tmp.path().join("new.bin");
    std::fs::write(&src_empty, b"").expect("write empty");
    std::fs::write(&src_new, b"new content").expect("write new");

    let mem = MemoryProvider::new(ProviderId::new("mem").expect("id"), "Mem").expect("mem");
    let rel = ProviderPath::parse("item.bin").expect("rel");
    let vp = VirtualPath::from_parts(&mem.descriptor().id, &rel);
    let cancel = CancellationToken::new();

    let up = upload_local_file(
        &src_empty,
        TransferEndpoint {
            provider: &mem,
            path: &rel,
            label: &vp,
        },
        &TransferOptions::default(),
        &cancel,
        None,
    )
    .await
    .expect("upload empty");
    assert_eq!(up.bytes_transferred, 0);
    assert!(up.checksum.is_some());

    let skipped = upload_local_file(
        &src_new,
        TransferEndpoint {
            provider: &mem,
            path: &rel,
            label: &vp,
        },
        &TransferOptions {
            overwrite: OverwritePolicy::Skip,
            ..TransferOptions::default()
        },
        &cancel,
        None,
    )
    .await
    .expect("skip");
    assert!(skipped.skipped);
    assert_eq!(mem.stat(&rel).await.expect("stat").size_bytes, Some(0));
}

#[tokio::test]
async fn local_fs_directory_listing_is_sorted_and_rejects_file_as_dir() {
    let tmp = temp_workspace().expect("tmp");
    let local =
        LocalFsProvider::new(ProviderId::new("docs").expect("id"), "Docs", tmp.path()).expect("ok");
    for name in ["zeta.txt", "alpha.txt", "middle.txt"] {
        let p = ProviderPath::parse(name).expect("p");
        let mut w = local
            .open_writer(&p, OverwritePolicy::Fail)
            .await
            .expect("w");
        w.write_chunk(Bytes::from_static(b"x")).await.expect("wc");
        let _ = w.finish().await.expect("fin");
    }
    let names: Vec<String> = local
        .list(&ProviderPath::root())
        .await
        .expect("list")
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, vec!["alpha.txt", "middle.txt", "zeta.txt"]);

    let file_p = ProviderPath::parse("alpha.txt").expect("p");
    assert!(matches!(
        local.list(&file_p).await,
        Err(DriveQuiltError::NotADirectory { .. })
    ));
}

#[tokio::test]
async fn local_fs_reports_real_os_disk_quota_via_fs4() {
    let tmp = temp_workspace().expect("tmp");
    let local =
        LocalFsProvider::new(ProviderId::new("docs").expect("id"), "Docs", tmp.path()).expect("ok");
    assert!(local.capabilities().quota_reporting);
    let quota = local.quota().await.expect("quota");
    assert_eq!(quota.status, drivequilt_core::QuotaStatus::Available);
    assert!(!quota.is_shared);
    assert!(quota.retrieved_at.is_some());
    let total = quota.total_bytes.expect("total");
    let used = quota.used_bytes.expect("used");
    let avail = quota.available_bytes.expect("available");
    assert!(total > 0);
    assert_eq!(used.saturating_add(avail), total);
}
