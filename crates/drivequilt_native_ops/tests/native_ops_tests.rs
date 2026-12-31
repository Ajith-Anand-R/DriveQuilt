//! Safety and correctness integration tests for `drivequilt_native_ops`.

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
