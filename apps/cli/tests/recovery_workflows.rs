//! End-to-end failure-recovery and edge-case CLI integration tests (Stage 10).
//!
//! Covers: invalid configuration preservation, destination conflict safety,
//! bidirectional sync conflict preservation + explicit resolution, and
//! configuration/metadata persistence across process restarts.

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

fn cli_cmd(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("drivequilt").expect("compiled binary");
    cmd.arg("--config").arg(cfg).arg("--db").arg(db);
    cmd
}

#[test]
fn invalid_config_fails_cleanly_without_overwriting_file() {
    let tmp = TempDir::new().expect("temp");
    let cfg = tmp.path().join("broken.toml");
    let db = tmp.path().join("metadata.db");
    let bad = "this is not = [valid toml";
    std::fs::write(&cfg, bad).expect("write bad cfg");

    cli_cmd(&cfg, &db)
        .args(["provider", "list"])
        .assert()
        .failure();
    assert_eq!(
        std::fs::read_to_string(&cfg).expect("read cfg"),
        bad,
        "corrupt config file must never be overwritten"
    );
}

#[test]
fn destination_conflicts_preserve_existing_files_on_upload_and_pool_put() {
    let tmp = TempDir::new().expect("temp");
    let store_dir = tmp.path().join("store");
    std::fs::create_dir_all(&store_dir).expect("mkdir");
    std::fs::write(store_dir.join("target.txt"), b"original-data").expect("seed target");
    let new_src = tmp.path().join("new.txt");
    std::fs::write(&new_src, b"replacement-attempt").expect("write src");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");

    cli_cmd(&cfg, &db)
        .args([
            "provider",
            "add-local",
            "s1",
            store_dir.to_str().expect("utf8"),
        ])
        .assert()
        .success();

    // Direct upload without --overwrite must fail and preserve original.
    cli_cmd(&cfg, &db)
        .args(["upload", new_src.to_str().expect("utf8"), "/target.txt"])
        .assert()
        .failure();
    assert_eq!(
        std::fs::read(store_dir.join("target.txt")).expect("read target"),
        b"original-data"
    );

    // Pool upload without --overwrite must fail and preserve original.
    cli_cmd(&cfg, &db)
        .args(["pool", "create", "p", "--members", "s1", "--policy", "mfs"])
        .assert()
        .success();
    cli_cmd(&cfg, &db)
        .args([
            "pool",
            "put",
            "p",
            new_src.to_str().expect("utf8"),
            "/target.txt",
        ])
        .assert()
        .failure();
    assert_eq!(
        std::fs::read(store_dir.join("target.txt")).expect("read target2"),
        b"original-data"
    );
}

#[test]
fn bidirectional_sync_detects_preserves_and_resolves_conflict_across_restarts() {
    let tmp = TempDir::new().expect("temp");
    let local_dir = tmp.path().join("local");
    let remote_dir = tmp.path().join("remote");
    std::fs::create_dir_all(&local_dir).expect("mkdir local");
    std::fs::create_dir_all(&remote_dir).expect("mkdir remote");
    std::fs::write(local_dir.join("doc.txt"), b"v1-baseline").expect("seed v1");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");

    cli_cmd(&cfg, &db)
        .args([
            "provider",
            "add-local",
            "rem",
            remote_dir.to_str().expect("utf8"),
        ])
        .assert()
        .success();
    cli_cmd(&cfg, &db)
        .args([
            "sync",
            "create",
            "bi",
            local_dir.to_str().expect("utf8"),
            "rem",
            "--mode",
            "bidirectional",
        ])
        .assert()
        .success();

    // Initial sync establishes baseline on both sides.
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "run", "bi"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read(remote_dir.join("doc.txt")).expect("rem v1"),
        b"v1-baseline"
    );

    // Edit BOTH sides independently to induce a genuine conflict.
    std::fs::write(local_dir.join("doc.txt"), b"v2-local-edit").expect("local v2");
    std::fs::write(remote_dir.join("doc.txt"), b"v2-remote-edit").expect("remote v2");

    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "run", "bi"])
        .assert()
        .success();

    let conf_out = cli_cmd(&cfg, &db)
        .args(["--json", "sync", "conflicts", "bi"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let conflicts: serde_json::Value = serde_json::from_slice(&conf_out).expect("conflicts json");
    let arr = conflicts.as_array().expect("conflicts array");
    assert_eq!(arr.len(), 1, "expected 1 conflict: {conflicts}");
    let cid = arr[0]["id"].as_str().expect("conflict id");

    // Resolve explicitly in favor of local.
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "resolve", "bi", cid, "keep-local"])
        .assert()
        .success();

    let unresolved = cli_cmd(&cfg, &db)
        .args(["--json", "sync", "conflicts", "bi"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let remaining: serde_json::Value = serde_json::from_slice(&unresolved).expect("remaining json");
    assert!(
        remaining.as_array().expect("arr").is_empty(),
        "conflict should be resolved"
    );
    assert_eq!(
        std::fs::read(local_dir.join("doc.txt")).expect("final local"),
        b"v2-local-edit"
    );
    assert_eq!(
        std::fs::read(remote_dir.join("doc.txt")).expect("final remote"),
        b"v2-local-edit"
    );
}

#[test]
fn pool_duplicates_and_vault_passphrase_rotation_work_end_to_end() {
    let tmp = TempDir::new().expect("temp");
    let d1 = tmp.path().join("p1");
    let d2 = tmp.path().join("p2");
    std::fs::create_dir_all(&d1).expect("mkdir p1");
    std::fs::create_dir_all(&d2).expect("mkdir p2");
    let dup_bytes = b"identical-duplicate-content-for-three-stage-blake3-verification";
    std::fs::write(d1.join("a.bin"), dup_bytes).expect("write a");
    std::fs::write(d2.join("b.bin"), dup_bytes).expect("write b");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");
    cli_cmd(&cfg, &db)
        .args(["provider", "add-local", "p1", d1.to_str().expect("utf8")])
        .assert()
        .success();
    cli_cmd(&cfg, &db)
        .args(["provider", "add-local", "p2", d2.to_str().expect("utf8")])
        .assert()
        .success();
    cli_cmd(&cfg, &db).args(["index"]).assert().success();

    let dup_out = cli_cmd(&cfg, &db)
        .args(["--json", "pool", "duplicates"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let dup_json: serde_json::Value = serde_json::from_slice(&dup_out).expect("dup json");
    assert_eq!(
        dup_json["confirmed_groups"].as_array().expect("arr").len(),
        1
    );
    // Read-only invariant: both files untouched.
    assert!(d1.join("a.bin").exists());
    assert!(d2.join("b.bin").exists());

    // Vault passphrase rotation keeps existing encrypted files decryptable without re-encryption.
    let vdir = tmp.path().join("vault");
    let src = tmp.path().join("note.txt");
    std::fs::write(&src, b"rotate-passphrase-secret").expect("write note");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("PW_OLD", "old-passphrase-123")
        .args([
            "vault",
            "init",
            vdir.to_str().expect("utf8"),
            "--passphrase-env",
            "PW_OLD",
        ])
        .assert()
        .success();
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("PW_OLD", "old-passphrase-123")
        .args([
            "vault",
            "encrypt",
            vdir.to_str().expect("utf8"),
            src.to_str().expect("utf8"),
            "--passphrase-env",
            "PW_OLD",
        ])
        .assert()
        .success();
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("PW_OLD", "old-passphrase-123")
        .env("PW_NEW", "new-passphrase-456")
        .args([
            "vault",
            "rotate-passphrase",
            vdir.to_str().expect("utf8"),
            "--old-passphrase-env",
            "PW_OLD",
            "--new-passphrase-env",
            "PW_NEW",
        ])
        .assert()
        .success();

    let dec_old = tmp.path().join("dec_old.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("PW_OLD", "old-passphrase-123")
        .args([
            "vault",
            "decrypt",
            vdir.to_str().expect("utf8"),
            "note.txt.dqenc",
            dec_old.to_str().expect("utf8"),
            "--passphrase-env",
            "PW_OLD",
        ])
        .assert()
        .failure();
    assert!(!dec_old.exists());

    let dec_new = tmp.path().join("dec_new.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("PW_NEW", "new-passphrase-456")
        .args([
            "vault",
            "decrypt",
            vdir.to_str().expect("utf8"),
            "note.txt.dqenc",
            dec_new.to_str().expect("utf8"),
            "--passphrase-env",
            "PW_NEW",
        ])
        .assert()
        .success();
    assert_eq!(
        std::fs::read(&dec_new).expect("read dec"),
        b"rotate-passphrase-secret"
    );
}
