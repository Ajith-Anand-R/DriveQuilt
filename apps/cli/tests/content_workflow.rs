//! Real CLI indexing, explicit verification, and cached offline copy lookup.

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
fn indexed_copies_require_explicit_verification_and_work_without_live_storage() {
    let tmp = TempDir::new().expect("temp");
    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");
    let first = tmp.path().join("first");
    let second = tmp.path().join("second");
    std::fs::create_dir(&first).expect("first");
    std::fs::create_dir(&second).expect("second");
    std::fs::write(first.join("source.txt"), b"same content").expect("source");
    std::fs::write(second.join("renamed.txt"), b"same content").expect("copy");
    std::fs::write(second.join("source.txt"), b"diff content").expect("different");
    for (label, root) in [("first", &first), ("second", &second)] {
        command(&cfg, &db)
            .expect("command")
            .args(["provider", "add-local", label])
            .arg(root)
            .assert()
            .success();
    }
    command(&cfg, &db)
        .expect("command")
        .arg("index")
        .assert()
        .success();
    let pending = command(&cfg, &db)
        .expect("command")
        .args(["--json", "copies", "/first/source.txt"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let pending: serde_json::Value = serde_json::from_slice(&pending).expect("json");
    assert_eq!(pending["known_copies"].as_array().expect("copies").len(), 0);
    assert_eq!(
        pending["candidates"].as_array().expect("candidates").len(),
        2
    );
    for path in [
        "/first/source.txt",
        "/second/renamed.txt",
        "/second/source.txt",
    ] {
        command(&cfg, &db)
            .expect("command")
            .args(["copies", path, "--verify"])
            .assert()
            .success();
    }
    // Moving the fixture roots makes the live providers unavailable. Lookup must
    // neither construct them nor require a readable configuration file.
    std::fs::rename(&first, tmp.path().join("first-offline")).expect("offline first");
    std::fs::rename(&second, tmp.path().join("second-offline")).expect("offline second");
    let cached = command(&tmp.path().join("missing-config.toml"), &db)
        .expect("command")
        .args(["--json", "copies", "/first/source.txt"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let cached: serde_json::Value = serde_json::from_slice(&cached).expect("json");
    assert_eq!(cached["known_copies"].as_array().expect("copies").len(), 1);
    assert_eq!(cached["known_copies"][0]["logical_path"], "/renamed.txt");
    assert!(cached["selected"]["verified_at"].is_i64());
    assert_eq!(
        cached["candidates"].as_array().expect("candidates").len(),
        0
    );
}
