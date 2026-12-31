//! Safety and correctness integration tests for `drivequilt_native_ops`.

#[cfg(windows)]
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use drivequilt_native_ops::{
    ConflictPolicy, CopyOptions, OpControl, VerifyMode, blake3_file, copy_batch, copy_file,
    delete_permanent, list_dir_all, move_path, stat_entry,
};

#[test]
fn copy_and_conflict_policies_preserve_data() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("source-தமிழ்-report.txt");
    let dst = dir.path().join("dest.txt");
    std::fs::write(&src, b"original payload 12345").expect("write src");

    let ctrl = OpControl::new();
    let opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        verify: VerifyMode::FullBlake3,
        threads: 2,
        expected_blake3: None,
    };

    let res = copy_file(&src, &dst, &opts, &ctrl, None).expect("copy");
    assert!(!res.skipped);
    assert_eq!(res.bytes, 22);
    assert!(res.blake3_hex.is_some());
    assert_eq!(
        std::fs::read(&dst).expect("read dst"),
        b"original payload 12345"
    );

    // Fail preserves existing destination.
    std::fs::write(&src, b"updated payload").expect("update src");
    let err = copy_file(&src, &dst, &opts, &ctrl, None).expect_err("must fail");
    assert!(err.is_already_exists());
    assert_eq!(
        std::fs::read(&dst).expect("read dst"),
        b"original payload 12345"
    );

    // Skip preserves existing destination.
    let skip_opts = CopyOptions {
        conflict: ConflictPolicy::Skip,
        ..opts
    };
    let skipped = copy_file(&src, &dst, &skip_opts, &ctrl, None).expect("skip");
    assert!(skipped.skipped);
    assert_eq!(
        std::fs::read(&dst).expect("read dst"),
        b"original payload 12345"
    );

    // KeepBoth writes alongside without overwriting.
    let both_opts = CopyOptions {
        conflict: ConflictPolicy::KeepBoth,
        ..opts
    };
    let both = copy_file(&src, &dst, &both_opts, &ctrl, None).expect("keep both");
    assert_ne!(both.dst, dst);
    assert_eq!(
        std::fs::read(&dst).expect("orig"),
        b"original payload 12345"
    );
    assert_eq!(std::fs::read(&both.dst).expect("copy"), b"updated payload");

    // Replace atomically swaps in new content.
    let rep_opts = CopyOptions {
        conflict: ConflictPolicy::Replace,
        ..opts
    };
    let rep = copy_file(&src, &dst, &rep_opts, &ctrl, None).expect("replace");
    assert_eq!(rep.dst, dst);
    assert_eq!(std::fs::read(&dst).expect("replaced"), b"updated payload");
}

#[test]
fn expected_blake3_rejects_mismatched_source() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("data.bin");
    let dst = dir.path().join("out.bin");
    std::fs::write(&src, b"abc").expect("write");

    let ctrl = OpControl::new();
    let opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        verify: VerifyMode::FullBlake3,
        threads: 1,
        expected_blake3: Some([0xFF; 32]),
    };
    let err = copy_file(&src, &dst, &opts, &ctrl, None).expect_err("hash mismatch");
    assert!(err.to_string().contains("BLAKE3"));
    assert!(
        !dst.exists(),
        "destination must not exist after failed digest check"
    );
}

#[test]
fn batch_copy_and_parallel_delete_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src_root = dir.path().join("src");
    let dst_root = dir.path().join("dst");
    for d in 0..8 {
        let sub = src_root.join(format!("dir_{d}"));
        std::fs::create_dir_all(&sub).expect("mkdir");
        for f in 0..50 {
            std::fs::write(sub.join(format!("file_{f}.dat")), format!("d{d}-f{f}")).expect("write");
        }
    }

    let ctrl = OpControl::new();
    let opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        verify: VerifyMode::Quick,
        threads: 4,
        expected_blake3: None,
    };
    let report = copy_batch(&[(src_root.clone(), dst_root.clone())], &opts, &ctrl, None);
    assert!(!report.cancelled);
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    assert_eq!(report.succeeded.len(), 400);

    let listed = list_dir_all(&dst_root.join("dir_3")).expect("list");
    assert_eq!(listed.len(), 50);

    let info = stat_entry(&dst_root.join("dir_3").join("file_7.dat"))
        .expect("stat")
        .expect("exists");
    assert_eq!(info.name, "file_7.dat");
    assert_eq!(info.size_bytes, 5);

    let del = delete_permanent(std::slice::from_ref(&dst_root), &ctrl, 4, None);
    assert!(!del.cancelled);
    assert!(del.failures.is_empty(), "{:?}", del.failures);
    assert_eq!(del.files_deleted, 400);
    assert!(!dst_root.exists());
}

#[test]
fn same_volume_move_is_rename_and_preserves_content() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("before.txt");
    let dst = dir.path().join("after.txt");
    std::fs::write(&src, b"move me safely").expect("write");
    let ctrl = OpControl::new();
    let (_, before_hash) = blake3_file(&src, &ctrl).expect("hash");

    let res = move_path(&src, &dst, &CopyOptions::default(), &ctrl, None).expect("move");
    assert!(res.renamed);
    assert!(!src.exists());
    let (_, after_hash) = blake3_file(&dst, &ctrl).expect("hash after");
    assert_eq!(before_hash, after_hash);
}

#[test]
fn cancellation_stops_operation_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("a.txt");
    let dst = dir.path().join("b.txt");
    std::fs::write(&src, b"data").expect("write");

    let ctrl = OpControl::new();
    ctrl.cancel.store(true, Ordering::Release);
    let err = copy_file(&src, &dst, &CopyOptions::default(), &ctrl, None).expect_err("cancelled");
    assert!(err.is_cancelled());
    assert!(!dst.exists());
}

#[cfg(windows)]
#[test]
fn long_path_copy_list_and_delete_work() {
    let base = tempfile::tempdir().expect("tempdir");
    let mut deep = base.path().to_path_buf();
    for i in 0..10 {
        deep.push(format!("segment_{i}_abcdefghijklmnopqrstuvwxyz"));
    }
    let long_src = deep.join("deep_unicode_日本語.txt");
    let long_dst = deep.join("deep_copy_தமிழ்.txt");
    let long_src_prefixed = PathBuf::from(format!(r"\\?\{}", long_src.display()));
    std::fs::create_dir_all(long_src_prefixed.parent().expect("parent")).expect("mkdir deep");
    std::fs::write(&long_src_prefixed, b"long path payload").expect("write long");

    let ctrl = OpControl::new();
    let res = copy_file(&long_src, &long_dst, &CopyOptions::default(), &ctrl, None)
        .expect("copy long path");
    assert_eq!(res.bytes, 17);

    let entries = list_dir_all(&deep).expect("list deep");
    assert_eq!(entries.len(), 2);

    let del = delete_permanent(
        &[base.path().join("segment_0_abcdefghijklmnopqrstuvwxyz")],
        &ctrl,
        2,
        None,
    );
    assert!(del.failures.is_empty(), "{:?}", del.failures);
    assert_eq!(del.files_deleted, 2);
}

#[test]
fn bulk_rename_swap_and_undo_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.txt"), b"alpha").expect("write a");
    std::fs::write(dir.path().join("b.txt"), b"beta").expect("write b");

    let pairs = vec![
        ("a.txt".to_owned(), "b.txt".to_owned()),
        ("b.txt".to_owned(), "a.txt".to_owned()),
    ];
    let undo = drivequilt_native_ops::apply_bulk_rename(dir.path(), &pairs).expect("swap rename");
    assert_eq!(
        std::fs::read(dir.path().join("a.txt")).expect("read a"),
        b"beta"
    );
    assert_eq!(
        std::fs::read(dir.path().join("b.txt")).expect("read b"),
        b"alpha"
    );

    let restored = drivequilt_native_ops::undo_bulk_rename(&undo).expect("undo swap");
    assert_eq!(restored, 2);
    assert_eq!(
        std::fs::read(dir.path().join("a.txt")).expect("read a"),
        b"alpha"
    );
    assert_eq!(
        std::fs::read(dir.path().join("b.txt")).expect("read b"),
        b"beta"
    );
}

#[test]
fn move_conflict_policies_never_destroy_source_or_existing_dst() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("src.txt");
    let dst = dir.path().join("dst.txt");
    std::fs::write(&src, b"source-bytes").expect("write src");
    std::fs::write(&dst, b"existing-dst").expect("write dst");

    let ctrl = OpControl::new();
    let fail_opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        ..CopyOptions::default()
    };
    let err = move_path(&src, &dst, &fail_opts, &ctrl, None).expect_err("must fail");
    assert!(err.is_already_exists());
    assert_eq!(std::fs::read(&src).expect("src intact"), b"source-bytes");
    assert_eq!(std::fs::read(&dst).expect("dst intact"), b"existing-dst");

    let skip_opts = CopyOptions {
        conflict: ConflictPolicy::Skip,
        ..CopyOptions::default()
    };
    let skipped = move_path(&src, &dst, &skip_opts, &ctrl, None).expect("skip");
    assert!(skipped.skipped);
    assert_eq!(std::fs::read(&src).expect("src intact"), b"source-bytes");
    assert_eq!(std::fs::read(&dst).expect("dst intact"), b"existing-dst");

    let both_opts = CopyOptions {
        conflict: ConflictPolicy::KeepBoth,
        ..CopyOptions::default()
    };
    let both = move_path(&src, &dst, &both_opts, &ctrl, None).expect("keep both");
    assert!(!src.exists());
    assert_ne!(both.dst, dst);
    assert_eq!(std::fs::read(&dst).expect("dst intact"), b"existing-dst");
    assert_eq!(std::fs::read(&both.dst).expect("moved"), b"source-bytes");
}

#[cfg(windows)]
#[test]
fn junction_delete_never_removes_target_contents() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("real_target");
    let link_parent = dir.path().join("container");
    let junction = link_parent.join("junc");
    std::fs::create_dir_all(&target).expect("mkdir target");
    std::fs::create_dir_all(&link_parent).expect("mkdir container");
    std::fs::write(target.join("precious.txt"), b"do not delete").expect("write precious");

    let status = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction.display().to_string(),
            &target.display().to_string(),
        ])
        .status()
        .expect("mklink /J");
    assert!(status.success(), "mklink /J failed");

    let ctrl = OpControl::new();
    let rep = delete_permanent(&[link_parent], &ctrl, 2, None);
    assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    assert!(!junction.exists());
    assert_eq!(
        std::fs::read(target.join("precious.txt")).expect("target preserved"),
        b"do not delete"
    );
}

#[cfg(windows)]
#[test]
fn recycle_bin_move_list_restore_and_conflict_guard() {
    use drivequilt_native_ops::{list_recycle_bin, move_to_recycle_bin, restore_recycle_item};

    let dir = tempfile::tempdir().expect("tempdir");
    let unique = format!(
        "dq_recycle_verify_{}.txt",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    );
    let file = dir.path().join(&unique);
    std::fs::write(&file, b"recoverable payload").expect("write");

    let rep = move_to_recycle_bin(std::slice::from_ref(&file)).expect("recycle");
    assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    assert!(!file.exists());

    let drive = PathBuf::from(format!(
        "{}\\",
        dir.path().display().to_string().get(..2).expect("drive")
    ));
    let items = list_recycle_bin(&drive).expect("list recycle bin");
    let found = items
        .into_iter()
        .find(|i| i.original_path == file)
        .expect("recycled test item must appear in Recycle Bin");

    // Conflict guard: restore must refuse to overwrite a file recreated at the original path.
    std::fs::write(&file, b"new blocker").expect("write blocker");
    let err = restore_recycle_item(&found).expect_err("must refuse overwrite");
    assert!(err.is_already_exists());
    assert_eq!(
        std::fs::read(&file).expect("blocker intact"),
        b"new blocker"
    );

    // Remove blocker and restore cleanly (leaves Recycle Bin clean).
    std::fs::remove_file(&file).expect("remove blocker");
    let restored = restore_recycle_item(&found).expect("restore");
    assert_eq!(restored, file);
    assert_eq!(
        std::fs::read(&file).expect("restored bytes"),
        b"recoverable payload"
    );
}

#[cfg(windows)]
#[test]
fn locked_file_move_returns_error_without_losing_source() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("locked.bin");
    let dst = dir.path().join("locked_moved.bin");
    std::fs::write(&src, b"held open").expect("write");

    // Hold exclusive handle (share_mode = 0).
    let lock_guard = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&src)
        .expect("open exclusive");

    let ctrl = OpControl::new();
    let err = move_path(&src, &dst, &CopyOptions::default(), &ctrl, None)
        .expect_err("locked file move must fail cleanly");
    assert!(
        !dst.exists(),
        "destination must not be created when locked move fails: {err}"
    );
    drop(lock_guard);
    assert_eq!(std::fs::read(&src).expect("source intact"), b"held open");
}

#[test]
fn concurrent_copies_and_unicode_conflicts_preserve_all_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src_dir = dir.path().join("src");
    let dst_dir = dir.path().join("dst");
    std::fs::create_dir_all(&src_dir).expect("mkdir src");
    std::fs::create_dir_all(&dst_dir).expect("mkdir dst");

    let names = [
        "report-தமிழ்.txt",
        "report-日本語.txt",
        "report-émoji-📁.txt",
        "Report.txt",
    ];
    for (idx, name) in names.iter().enumerate() {
        std::fs::write(src_dir.join(name), format!("payload-{idx}")).expect("write src");
    }
    // Pre-create a conflicting file so KeepBoth must preserve both versions.
    std::fs::write(dst_dir.join("Report.txt"), b"existing-original").expect("write existing");

    let src_arc = std::sync::Arc::new(src_dir);
    let dst_arc = std::sync::Arc::new(dst_dir);
    std::thread::scope(|s| {
        for name in names {
            let sr = std::sync::Arc::clone(&src_arc);
            let dr = std::sync::Arc::clone(&dst_arc);
            s.spawn(move || {
                let ctrl = OpControl::new();
                let opts = CopyOptions {
                    conflict: ConflictPolicy::KeepBoth,
                    verify: VerifyMode::FullBlake3,
                    threads: 1,
                    expected_blake3: None,
                };
                copy_file(&sr.join(name), &dr.join(name), &opts, &ctrl, None)
                    .expect("concurrent keep-both copy");
            });
        }
    });

    // Existing destination file & every source file remain intact.
    assert_eq!(
        std::fs::read(dst_arc.join("Report.txt")).expect("orig"),
        b"existing-original"
    );
    for (idx, name) in names.iter().enumerate() {
        assert_eq!(
            std::fs::read(src_arc.join(name)).expect("source intact"),
            format!("payload-{idx}").as_bytes()
        );
    }
    let count = list_dir_all(&dst_arc).expect("list dst").len();
    assert_eq!(count, names.len() + 1);
}

#[test]
fn failed_move_to_missing_source_or_cancelled_leaves_no_partial_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("does_not_exist.bin");
    let dst = dir.path().join("out.bin");
    let ctrl = OpControl::new();
    let err = move_path(&missing, &dst, &CopyOptions::default(), &ctrl, None)
        .expect_err("missing source must fail");
    assert!(matches!(
        err,
        drivequilt_native_ops::NativeOpError::NotFound { .. }
    ));
    assert!(!dst.exists());

    // Simulate pre-cancelled copy with FullBlake3 staging: zero temp files left behind.
    let src = dir.path().join("real.bin");
    std::fs::write(&src, b"preserve me").expect("write real");
    ctrl.cancel.store(true, Ordering::Release);
    let opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        verify: VerifyMode::FullBlake3,
        threads: 1,
        expected_blake3: None,
    };
    let err = copy_file(&src, &dst, &opts, &ctrl, None).expect_err("cancelled");
    assert!(err.is_cancelled());
    assert!(!dst.exists());
    assert_eq!(std::fs::read(&src).expect("src intact"), b"preserve me");
    let leftovers: Vec<_> = list_dir_all(dir.path())
        .expect("list")
        .into_iter()
        .filter(|e| e.name.contains("dq-part") || e.name.contains(".tmp"))
        .collect();
    assert_eq!(leftovers.len(), 0);
}
