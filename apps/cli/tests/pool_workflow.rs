//! End-to-end 3-provider intelligent storage pool CLI workflow test.
//!
//! Covers: pool creation, member priority/reserve configuration, automatic placement
//! (`ff`/`mfs`), merged listing, provider location, download verification, safe member
//! removal without deleting user files, and offline provider cache fallback.

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

fn cli_cmd(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("drivequilt").expect("compiled binary");
    cmd.arg("--config").arg(cfg).arg("--db").arg(db);
    cmd
}

#[test]
#[allow(clippy::too_many_lines)]
fn cli_three_provider_pool_lifecycle_and_failover() {
    let tmp = TempDir::new().expect("temp");
    let d1 = tmp.path().join("p1");
    let d2 = tmp.path().join("p2");
    let d3 = tmp.path().join("p3");
    for d in [&d1, &d2, &d3] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    let src_file = tmp.path().join("report.txt");
    let payload = b"DriveQuilt three-provider intelligent storage pool payload!";
    std::fs::write(&src_file, payload).expect("write src");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");

    for (id, dir) in [("p1", &d1), ("p2", &d2), ("p3", &d3)] {
        cli_cmd(&cfg, &db)
            .args(["provider", "add-local", id, dir.to_str().expect("utf8")])
            .assert()
            .success();
    }

    // Create pool with First-Found policy so priority deterministically routes to p2.
    cli_cmd(&cfg, &db)
        .args([
            "--json",
            "pool",
            "create",
            "main",
            "--name",
            "Main Pool",
            "--policy",
            "ff",
            "--members",
            "p1,p2,p3",
            "--reserve-bytes",
            "0",
        ])
        .assert()
        .success();

    // Prioritize p2 above p1 and p3.
    cli_cmd(&cfg, &db)
        .args([
            "--json",
            "pool",
            "add-member",
            "main",
            "p2",
            "--priority",
            "100",
            "--reserve-bytes",
            "0",
        ])
        .assert()
        .success();

    // Upload directly into pool; router must place it on p2.
    let put_out = cli_cmd(&cfg, &db)
        .args([
            "--json",
            "pool",
            "put",
            "main",
            src_file.to_str().expect("utf8"),
            "/report.txt",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let put_json: serde_json::Value = serde_json::from_slice(&put_out).expect("json put");
    assert_eq!(put_json["chosen_account"], "p2");
    assert!(d2.join("report.txt").exists());
    assert!(!d1.join("report.txt").exists());

    // Merged listing sees report.txt on p2.
    let ls_out = cli_cmd(&cfg, &db)
        .args(["--json", "pool", "ls", "main"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let ls_json: serde_json::Value = serde_json::from_slice(&ls_out).expect("json ls");
    assert!(
        ls_json
            .as_array()
            .expect("array")
            .iter()
            .any(|e| e["pool_path"] == "/report.txt" && e["providers"][0] == "p2")
    );

    // Locate reports live location p2.
    let loc_out = cli_cmd(&cfg, &db)
        .args(["--json", "pool", "locate", "main", "/report.txt"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let loc_json: serde_json::Value = serde_json::from_slice(&loc_out).expect("json locate");
    assert_eq!(loc_json["live_locations"][0], "p2");

    // Download verifies bytes end-to-end.
    let dl_out = tmp.path().join("downloaded.txt");
    cli_cmd(&cfg, &db)
        .args([
            "--json",
            "pool",
            "get",
            "main",
            "/report.txt",
            dl_out.to_str().expect("utf8"),
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&dl_out).expect("read dl"), payload);

    // Simulate p2 going unavailable (rename folder away) -> locate & ls fall back to offline cache!
    let d2_offline = tmp.path().join("p2_offline");
    std::fs::rename(&d2, &d2_offline).expect("simulate offline");

    let health_out = cli_cmd(&cfg, &db)
        .args(["--json", "pool", "health", "main"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let health_json: serde_json::Value = serde_json::from_slice(&health_out).expect("json health");
    assert_eq!(health_json["online_members"], 2);
    assert_eq!(health_json["total_members"], 3);

    let offline_loc = cli_cmd(&cfg, &db)
        .args(["--json", "pool", "locate", "main", "/report.txt"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let offline_loc_json: serde_json::Value =
        serde_json::from_slice(&offline_loc).expect("offline locate json");
    assert!(
        offline_loc_json["offline_cached_locations"]
            .as_array()
            .expect("arr")
            .iter()
            .any(|v| v == "p2"),
        "expected p2 in offline cache locations: {offline_loc_json}"
    );

    // Restore p2 and place a replica on p3, then take p2 offline again -> pool get recovers from p3!
    std::fs::rename(&d2_offline, &d2).expect("restore p2");
    std::fs::write(d3.join("report.txt"), payload).expect("seed replica on p3");
    std::fs::rename(&d2, &d2_offline).expect("offline p2 again");
    let recovered = tmp.path().join("recovered.txt");
    cli_cmd(&cfg, &db)
        .args([
            "--json",
            "pool",
            "get",
            "main",
            "/report.txt",
            recovered.to_str().expect("utf8"),
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&recovered).expect("read recovered"), payload);

    // Safe member removal never deletes user files.
    cli_cmd(&cfg, &db)
        .args(["--json", "pool", "remove-member", "main", "p3"])
        .assert()
        .success();
    assert!(d3.join("report.txt").exists());
}
