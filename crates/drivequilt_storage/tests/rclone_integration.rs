//! Live integration tests against a real `rclone rcd` binary (`v1.75.2+`).
//!
//! Automatically locates `rclone` via `DRIVEQUILT_RCLONE_BIN`, sidecar, or `PATH`.
//! If no `rclone` binary is installed in the environment, tests return early cleanly.

use std::collections::BTreeMap;

use bytes::Bytes;
use drivequilt_core::{
    DriveQuiltError, EntryKind, OverwritePolicy, ProviderId, ProviderKind, ProviderPath,
};
use drivequilt_storage::{
    RcloneAvailability, RcloneCheckOptions, RcloneDaemon, RcloneProviderConfigRuntime,
    RcloneStorageProvider, RcloneSyncOptions, StorageProvider, detect_rclone,
};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;

async fn require_rclone() -> Option<std::path::PathBuf> {
    match detect_rclone(None).await {
        RcloneAvailability::Available(info) => Some(info.binary_path),
        _ => {
            eprintln!(
                "skipping live rclone test: rclone binary not found (set DRIVEQUILT_RCLONE_BIN)"
            );
            None
        }
    }
}

#[tokio::test]
async fn rclone_daemon_enforces_auth_and_discovers_backends() {
    let Some(bin) = require_rclone().await else {
        return;
    };
    let daemon = RcloneDaemon::start(Some(&bin))
        .await
        .expect("start rclone rcd");

    let ver = daemon.version().await.expect("version");
    assert!(ver.starts_with('v'), "unexpected rclone version: {ver}");

    // Verify unauthenticated loopback request is strictly rejected.
    let unauth_client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client");
    let resp = unauth_client
        .post(format!("{}/config/listremotes", daemon.base_url()))
        .json(&serde_json::json!({}))
        .send()
        .await
        .expect("send unauth");
    assert_eq!(
        resp.status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "rclone rcd must reject unauthenticated RC calls"
    );

    let backends = daemon.list_backends().await.expect("list backends");
    assert!(
        backends.len() >= 40,
        "expected >= 40 rclone backends, got {}",
        backends.len()
    );
    let names: std::collections::BTreeSet<&str> =
        backends.iter().map(|b| b.name.as_str()).collect();
    for expected in [
        "local", "s3", "drive", "dropbox", "onedrive", "sftp", "webdav",
    ] {
        assert!(names.contains(expected), "missing backend '{expected}'");
    }

    daemon.shutdown().await;
}

#[tokio::test]
async fn rclone_storage_provider_full_contract_and_sync_check() {
    let Some(bin) = require_rclone().await else {
        return;
    };
    let root = tempfile::TempDir::new().expect("tempdir");
    let src_dir = tempfile::TempDir::new().expect("src tempdir");
    let dst_dir = tempfile::TempDir::new().expect("dst tempdir");

    let daemon = RcloneDaemon::start(Some(&bin))
        .await
        .expect("start rclone rcd");

    let cfg = RcloneProviderConfigRuntime {
        id: ProviderId::new("rc-local").expect("id"),
        display_name: "Rclone Local Test".to_owned(),
        backend: "local".to_owned(),
        root: root.path().display().to_string(),
        public_options: BTreeMap::new(),
        secret_options: BTreeMap::new(),
        obscure_passwords: true,
    };
    let provider = RcloneStorageProvider::new(cfg, daemon.clone());

    assert_eq!(provider.descriptor().kind, ProviderKind::Rclone);
    assert_eq!(
        provider.health().await,
        drivequilt_core::ProviderHealth::Online
    );

    let dir_path = ProviderPath::parse("nested/docs").expect("path");
    provider.create_dir(&dir_path).await.expect("mkdir");

    let file_path = ProviderPath::parse("nested/docs/résumé-日本語.txt").expect("unicode path");
    let payload = b"Hello from DriveQuilt + rclone loopback RC engine!";
    let mut writer = provider
        .open_writer(&file_path, OverwritePolicy::Fail)
        .await
        .expect("open writer");
    writer
        .write_chunk(Bytes::from_static(&payload[..20]))
        .await
        .expect("chunk 1");
    writer
        .write_chunk(Bytes::from_static(&payload[20..]))
        .await
        .expect("chunk 2");
    let meta = writer.finish().await.expect("finish");
    assert_eq!(meta.kind, EntryKind::File);
    assert_eq!(meta.size_bytes, Some(payload.len() as u64));

    assert!(provider.exists(&file_path).await.expect("exists"));
    let dup = provider
        .open_writer(&file_path, OverwritePolicy::Fail)
        .await;
    assert!(matches!(dup, Err(DriveQuiltError::AlreadyExists { .. })));

    let listed = provider.list(&dir_path).await.expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "résumé-日本語.txt");

    // Full streaming read
    let mut stream = provider
        .read_stream(&file_path, None)
        .await
        .expect("read stream");
    let mut received = Vec::new();
    while let Some(chunk) = stream.next().await {
        received.extend_from_slice(&chunk.expect("chunk"));
    }
    assert_eq!(received.as_slice(), payload);

    // Byte-range read
    let slice = provider
        .read_range(&file_path, 6..15)
        .await
        .expect("read range");
    assert_eq!(slice.as_ref(), &payload[6..15]);

    // Copy & rename
    let copied = ProviderPath::parse("nested/docs/copy.txt").expect("copy path");
    let copy_meta = provider
        .copy(&file_path, &copied, OverwritePolicy::Fail)
        .await
        .expect("copy");
    assert_eq!(copy_meta.size_bytes, Some(payload.len() as u64));

    let moved = ProviderPath::parse("nested/docs/moved.txt").expect("moved path");
    provider
        .rename(&copied, &moved, OverwritePolicy::Fail)
        .await
        .expect("rename");
    assert!(!provider.exists(&copied).await.expect("copied gone"));
    assert!(provider.exists(&moved).await.expect("moved present"));

    // Non-empty dir deletion must fail honestly
    let non_empty = provider.delete_empty_dir(&dir_path).await;
    assert!(matches!(
        non_empty,
        Err(DriveQuiltError::DirectoryNotEmpty { .. })
    ));

    // Clean up files & dir
    provider.delete_file(&file_path).await.expect("delete file");
    provider.delete_file(&moved).await.expect("delete moved");
    provider.delete_empty_dir(&dir_path).await.expect("rmdir");

    // Real rclone sync/copy + operations/check
    std::fs::write(src_dir.path().join("alpha.txt"), b"alpha-data").expect("write alpha");
    std::fs::write(src_dir.path().join("ignore.tmp"), b"skip-me").expect("write tmp");
    let cancel = CancellationToken::new();
    let stats = daemon
        .run_sync_operation(
            "copy",
            &RcloneSyncOptions {
                src_fs: src_dir.path().display().to_string(),
                dst_fs: dst_dir.path().display().to_string(),
                filter_rules: vec!["- *.tmp".to_owned()],
                checksum: true,
                ..RcloneSyncOptions::default()
            },
            &cancel,
        )
        .await
        .expect("rclone sync/copy");
    assert_eq!(stats.errors, 0);
    assert!(dst_dir.path().join("alpha.txt").exists());
    assert!(!dst_dir.path().join("ignore.tmp").exists());

    let check = daemon
        .run_check(
            &RcloneCheckOptions {
                src_fs: dst_dir.path().display().to_string(),
                dst_fs: src_dir.path().display().to_string(),
                one_way: true,
                download: true,
            },
            &cancel,
        )
        .await
        .expect("rclone check");
    assert!(check.success, "expected clean check report: {check:?}");

    daemon.shutdown().await;
}
