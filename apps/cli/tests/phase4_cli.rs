//! End-to-end CLI integration test for Phase 4 (`move`, `transfer enqueue/list/pause/resume/run/clear`).

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

fn cli_cmd(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("drivequilt").expect("compiled binary");
    cmd.arg("--config").arg(cfg).arg("--db").arg(db);
    cmd
}

#[test]
fn cli_durable_move_and_transfer_queue_workflow() {
    let tmp = TempDir::new().expect("temp");
    let src_dir = tmp.path().join("src_root");
    let dst_dir = tmp.path().join("dst_root");
    std::fs::create_dir_all(&src_dir).expect("mkdir src");
    std::fs::create_dir_all(&dst_dir).expect("mkdir dst");
    std::fs::write(src_dir.join("alpha.bin"), b"durable-move-payload").expect("write alpha");
    std::fs::write(src_dir.join("beta.bin"), b"queued-copy-payload").expect("write beta");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");

    cli_cmd(&cfg, &db)
        .args([
            "provider",
            "add-local",
            "src",
            src_dir.to_str().expect("utf8"),
        ])
        .assert()
        .success();
    cli_cmd(&cfg, &db)
        .args([
            "provider",
            "add-local",
            "dst",
            dst_dir.to_str().expect("utf8"),
        ])
        .assert()
        .success();

    // 1. Direct durable cross-provider move (verifies BLAKE3 before source delete).
    cli_cmd(&cfg, &db)
        .args(["--json", "move", "/src/alpha.bin", "/dst/alpha.bin"])
        .assert()
        .success();
    assert!(!src_dir.join("alpha.bin").exists());
    assert_eq!(
        std::fs::read(dst_dir.join("alpha.bin")).expect("read dst"),
        b"durable-move-payload"
    );

    // 2. Enqueue -> pause -> list -> resume -> run -> verify -> clear.
    let enq_out = cli_cmd(&cfg, &db)
        .args([
            "--json",
            "transfer",
            "enqueue",
            "copy",
            "/src/beta.bin",
            "/dst/beta.bin",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let enq_json: serde_json::Value = serde_json::from_slice(&enq_out).expect("enq json");
    let job_id = enq_json["id"].as_str().expect("job id").to_owned();

    cli_cmd(&cfg, &db)
        .args(["transfer", "pause", &job_id])
        .assert()
        .success();

    let paused_run = cli_cmd(&cfg, &db)
        .args(["--json", "transfer", "run"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let pr_json: serde_json::Value = serde_json::from_slice(&paused_run).expect("run json");
    assert_eq!(pr_json["completed"], 0);
    assert!(!dst_dir.join("beta.bin").exists());

    cli_cmd(&cfg, &db)
        .args(["transfer", "resume", &job_id])
        .assert()
        .success();

    let resumed_run = cli_cmd(&cfg, &db)
        .args(["--json", "transfer", "run", "--concurrency", "2"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let rr_json: serde_json::Value = serde_json::from_slice(&resumed_run).expect("run json");
    assert_eq!(rr_json["completed"], 1);
    assert_eq!(
        std::fs::read(dst_dir.join("beta.bin")).expect("read beta"),
        b"queued-copy-payload"
    );

    let cleared_out = cli_cmd(&cfg, &db)
        .args(["--json", "transfer", "clear"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let cl_json: serde_json::Value = serde_json::from_slice(&cleared_out).expect("clear json");
    assert_eq!(cl_json["cleared"], 2);
}
