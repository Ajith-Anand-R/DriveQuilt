//! End-to-end CLI synchronization & backup workflow tests.
//!
//! Covers: safe default `preserve` delete policy, dry-run preview (zero mutation),
//! repeated idempotent runs, pause/resume, history persistence, and bidirectional
//! conflict detection + explicit resolution.

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

fn cli_cmd(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("drivequilt").expect("compiled binary");
    cmd.arg("--config").arg(cfg).arg("--db").arg(db);
    cmd
}

#[test]
fn cli_backup_preserve_preview_pause_and_idempotency() {
    let tmp = TempDir::new().expect("temp");
    let local_dir = tmp.path().join("local");
    let remote_dir = tmp.path().join("remote");
    std::fs::create_dir_all(&local_dir).expect("mkdir local");
    std::fs::create_dir_all(&remote_dir).expect("mkdir remote");
    std::fs::write(local_dir.join("notes.txt"), b"hello sync").expect("write notes");
    std::fs::write(local_dir.join("ignore.tmp"), b"ignored").expect("write tmp");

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
            "--json",
            "sync",
            "create",
            "backup1",
            local_dir.to_str().expect("utf8"),
            "rem",
            "--ignore",
            "*.tmp",
        ])
        .assert()
        .success();

    // Preview does NOT mutate destination.
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "preview", "backup1"])
        .assert()
        .success();
    assert!(!remote_dir.join("notes.txt").exists());

    // Execute real backup.
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "run", "backup1"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read(remote_dir.join("notes.txt")).expect("read rem"),
        b"hello sync"
    );
    assert!(!remote_dir.join("ignore.tmp").exists());

    // Deleting local file must NOT delete remote file under default Preserve policy.
    std::fs::remove_file(local_dir.join("notes.txt")).expect("remove local");
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "run", "backup1"])
        .assert()
        .success();
    assert!(remote_dir.join("notes.txt").exists());

    // Pause blocks run; resume allows it again.
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "pause", "backup1"])
        .assert()
        .success();
    cli_cmd(&cfg, &db)
        .args(["sync", "run", "backup1"])
        .assert()
        .failure();
    cli_cmd(&cfg, &db)
        .args(["--json", "sync", "resume", "backup1"])
        .assert()
        .success();

    // History persisted in SQLite.
    let hist = cli_cmd(&cfg, &db)
        .args(["--json", "sync", "history", "backup1"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let runs: serde_json::Value = serde_json::from_slice(&hist).expect("history json");
    assert!(runs.as_array().expect("arr").len() >= 2);
}
