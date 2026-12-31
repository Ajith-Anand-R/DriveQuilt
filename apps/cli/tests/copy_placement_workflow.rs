//! Real CLI review, explicit queue confirmation, and verified cross-provider copy.

use assert_cmd::Command;
use tempfile::TempDir;

fn command(
    cfg: &std::path::Path,
    db: &std::path::Path,
) -> Result<Command, Box<dyn std::error::Error>> {
    let mut command = Command::cargo_bin("drivequilt")?;
    command.arg("--config").arg(cfg).arg("--db").arg(db);
    Ok(command)
}

#[test]
fn preview_queue_run_and_conflict_preservation_workflow() {
    let tmp = TempDir::new().expect("temp");
    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");
    for label in ["source", "backup"] {
        let root = tmp.path().join(label);
        std::fs::create_dir(&root).expect("folder");
        command(&cfg, &db)
            .expect("command")
            .args(["provider", "add-local", label])
            .arg(root)
            .assert()
            .success();
    }
    std::fs::write(
        tmp.path().join("source/report.txt"),
        b"source content to preserve",
    )
    .expect("source");
    command(&cfg, &db)
        .expect("command")
        .arg("index")
        .assert()
        .success();
    command(&cfg, &db)
        .expect("command")
        .args(["copies", "/source/report.txt", "--verify"])
        .assert()
        .success();
    let output = command(&cfg, &db)
        .expect("command")
        .args([
            "--json",
            "manage-copies",
            "/source/report.txt",
            "--to",
            "/backup/renamed.txt",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output: serde_json::Value = serde_json::from_slice(&output).expect("json");
    assert_eq!(output["preview"]["destinations"][0]["state"], "ready");
    assert_eq!(output["queued_jobs"].as_array().expect("jobs").len(), 0);
    assert!(!tmp.path().join("backup/renamed.txt").exists());
    let output = command(&cfg, &db)
        .expect("command")
        .args([
            "--json",
            "manage-copies",
            "/source/report.txt",
            "--to",
            "/backup/renamed.txt",
            "--apply",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output: serde_json::Value = serde_json::from_slice(&output).expect("json");
    assert_eq!(output["queued_jobs"].as_array().expect("jobs").len(), 1);
    assert!(
        !tmp.path().join("backup/renamed.txt").exists(),
        "queueing does not execute transfers"
    );
    command(&cfg, &db)
        .expect("command")
        .args(["transfer", "run"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read(tmp.path().join("backup/renamed.txt")).expect("copy"),
        b"source content to preserve"
    );
    assert_eq!(
        std::fs::read(tmp.path().join("source/report.txt")).expect("source"),
        b"source content to preserve"
    );
    // Completed verified copies are immediately discoverable in cached duplicate lookup
    // with no manual re-index or re-verification.
    let copies_out = command(&cfg, &db)
        .expect("command")
        .args(["--json", "copies", "/source/report.txt"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let copies: serde_json::Value = serde_json::from_slice(&copies_out).expect("copies json");
    let known = copies["known_copies"].as_array().expect("known_copies");
    assert_eq!(known.len(), 1, "new copy must appear immediately: {copies}");
    assert_eq!(known[0]["account_label"], "backup");
    assert_eq!(known[0]["logical_path"], "/renamed.txt");
    command(&cfg, &db)
        .expect("command")
        .args([
            "manage-copies",
            "/source/report.txt",
            "--to",
            "/backup/renamed.txt",
            "--to",
            "/backup/not-created.txt",
            "--apply",
        ])
        .assert()
        .failure();
    assert!(!tmp.path().join("backup/not-created.txt").exists());
    assert_eq!(
        std::fs::read(tmp.path().join("backup/renamed.txt")).expect("preserved"),
        b"source content to preserve"
    );
}
