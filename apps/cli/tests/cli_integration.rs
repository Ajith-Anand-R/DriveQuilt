//! Compiled-binary integration tests for the `alpha-nexus` CLI.

// Integration test harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

fn cli_cmd(config_path: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("alpha-nexus").expect("alpha-nexus binary built");
    cmd.arg("--config").arg(config_path);
    cmd
}

fn setup_two_providers(cfg: &std::path::Path, docs: &std::path::Path, backup: &std::path::Path) {
    cli_cmd(cfg)
        .args([
            "provider",
            "add-local",
            "documents",
            docs.to_str().expect("utf8 path"),
            "--name",
            "Documents Drive",
        ])
        .assert()
        .success();

    // Duplicate ID must fail with conflict exit code 4.
    cli_cmd(cfg)
        .args([
            "provider",
            "add-local",
            "documents",
            docs.to_str().expect("utf8 path"),
        ])
        .assert()
        .failure()
        .code(4);

    cli_cmd(cfg)
        .args([
            "provider",
            "add-local",
            "backup",
            backup.to_str().expect("utf8 path"),
        ])
        .assert()
        .success();
}

#[test]
fn end_to_end_cli_workflow_with_two_local_roots() {
    let tmp = TempDir::new().expect("temp workspace");
    let cfg = tmp.path().join("config.toml");
    let root_docs = tmp.path().join("docs_root");
    let root_backup = tmp.path().join("backup_root");
    std::fs::create_dir_all(&root_docs).expect("create docs root");
    std::fs::create_dir_all(&root_backup).expect("create backup root");

    let local_upload = tmp.path().join("input.txt");
    let payload = b"Alpha Nexus Phase 1 CLI end-to-end verified payload!";
    std::fs::write(&local_upload, payload).expect("write local input");
    let local_download = tmp.path().join("downloaded.txt");

    cli_cmd(&cfg)
        .arg("version")
        .assert()
        .success()
        .stdout(predicate::str::contains("alpha-nexus"));

    cli_cmd(&cfg)
        .args(["doctor", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"provider_count\": 0"));

    setup_two_providers(&cfg, &root_docs, &root_backup);

    cli_cmd(&cfg)
        .args(["provider", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("documents"))
        .stdout(predicate::str::contains("backup"));
    cli_cmd(&cfg)
        .args(["provider", "info", "documents", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"local_fs\""));
    cli_cmd(&cfg)
        .args(["ls", "/"])
        .assert()
        .success()
        .stdout(predicate::str::contains("/documents/"))
        .stdout(predicate::str::contains("/backup/"));

    cli_cmd(&cfg)
        .args(["mkdir", "/documents/reports"])
        .assert()
        .success();
    cli_cmd(&cfg)
        .args([
            "upload",
            local_upload.to_str().expect("utf8 path"),
            "/documents/reports/note.txt",
        ])
        .assert()
        .success();
    cli_cmd(&cfg)
        .args([
            "upload",
            local_upload.to_str().expect("utf8 path"),
            "/documents/reports/note.txt",
        ])
        .assert()
        .failure()
        .code(4);
    cli_cmd(&cfg)
        .args(["stat", "/documents/reports/note.txt", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"size_bytes\": 52"));

    cli_cmd(&cfg)
        .args([
            "copy",
            "/documents/reports/note.txt",
            "/backup/note.txt",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"blake3\""));
    cli_cmd(&cfg)
        .args(["rename", "/documents/reports/note.txt", "/backup/moved.txt"])
        .assert()
        .failure();
    cli_cmd(&cfg)
        .args([
            "download",
            "/backup/note.txt",
            local_download.to_str().expect("utf8 path"),
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&local_download).expect("read dl"), payload);

    cli_cmd(&cfg)
        .args(["rename", "/backup/note.txt", "/backup/note-renamed.txt"])
        .assert()
        .success();
    cli_cmd(&cfg)
        .args(["delete", "/backup/note-renamed.txt"])
        .assert()
        .failure()
        .code(2);
    for args in [
        &["delete", "/backup/note-renamed.txt", "--yes"][..],
        &["delete", "/documents/reports/note.txt", "--yes"][..],
        &["delete", "/documents/reports", "--dir", "--yes"][..],
    ] {
        cli_cmd(&cfg).args(args).assert().success();
    }

    cli_cmd(&cfg)
        .args(["doctor", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"healthy_count\": 2"));
    cli_cmd(&cfg)
        .args(["provider", "remove", "backup"])
        .assert()
        .success();
    assert!(root_backup.exists());
}
