//! End-to-end CLI integration tests for Phase 3 (`index`, `search`, `stats`, offline search).

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

fn cli_cmd(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("alpha-nexus").expect("compiled binary");
    cmd.arg("--config").arg(cfg).arg("--db").arg(db);
    cmd
}

#[test]
fn cli_index_search_stats_and_offline_persistence() {
    let tmp = TempDir::new().expect("temp");
    let root = tmp.path().join("vault");
    std::fs::create_dir_all(root.join("finance")).expect("mkdir");
    std::fs::write(
        root.join("finance/annual_report_2026.pdf"),
        b"pdf-bytes-12345",
    )
    .expect("write");
    std::fs::write(root.join("finance/duplicate_a.txt"), b"same-size!").expect("write");
    std::fs::write(root.join("finance/duplicate_b.txt"), b"same-size!").expect("write");

    let cfg = tmp.path().join("config.toml");
    let db = tmp.path().join("metadata.db");

    cli_cmd(&cfg, &db)
        .args([
            "provider",
            "add-local",
            "docs",
            root.to_str().expect("utf8"),
        ])
        .assert()
        .success();

    cli_cmd(&cfg, &db)
        .args(["index", "--mode", "content", "--json"])
        .assert()
        .success();

    let stats_out = cli_cmd(&cfg, &db)
        .args(["--json", "stats"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stats_json: serde_json::Value = serde_json::from_slice(&stats_out).expect("stats json");
    assert_eq!(stats_json["stats"]["file_count"], 3);
    assert_eq!(stats_json["stats"]["duplicate_size_groups"], 1);

    let search_out = cli_cmd(&cfg, &db)
        .args(["--json", "search", "annual ext:pdf account:docs size:>5"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let page: serde_json::Value = serde_json::from_slice(&search_out).expect("search json");
    let hits = page["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]["virtual_path"],
        "/docs/finance/annual_report_2026.pdf"
    );
    assert_eq!(hits[0]["checksum_kind"], "blake3");

    // Remove provider and delete folder -> offline search still returns indexed metadata!
    cli_cmd(&cfg, &db)
        .args(["provider", "remove", "docs"])
        .assert()
        .success();
    std::fs::remove_dir_all(&root).expect("rm root");

    let offline_out = cli_cmd(&cfg, &db)
        .args(["--json", "search", "annual_report_2026"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let offline_page: serde_json::Value = serde_json::from_slice(&offline_out).expect("json");
    assert_eq!(offline_page["hits"].as_array().expect("arr").len(), 1);
}
