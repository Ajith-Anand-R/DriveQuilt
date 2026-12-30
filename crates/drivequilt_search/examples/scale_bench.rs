//! Standalone Phase 3 scale benchmark for 10,000, 100,000, and 1,000,000 metadata records.
//!
//! Run in separate processes for isolated RSS, startup time, and DB size measurements:
//! ```text
//! cargo run --release -p drivequilt_search --example scale_bench -- ingest <count> <db_path>
//! cargo run --release -p drivequilt_search --example scale_bench -- query <db_path>
//! ```

#![allow(clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;
use std::time::Instant;

use drivequilt_core::ProviderCapabilities;
use drivequilt_metadata::{AccountRecord, EntryRecord, MetadataDb};
use drivequilt_search::{DEFAULT_PAGE_SIZE, ParsedQuery, execute_search_on_conn};

const BATCH_SIZE: usize = 2_000;
const QUERIES: &[(&str, &str)] = &[
    ("fts_prefix_100k_hits", "annual"),
    ("fts_multi_100k_hits", "annual report"),
    ("fts_selective_1_hit", "annual_report_0999120"),
    ("fts_selective_10_hits", "annual_report_09991"),
    ("fts_plus_ext_100k", "budget ext:xlsx"),
    ("fts_acct_size_25k", "report account:personal size:>1MB"),
    ("structured_ext_size", "ext:mp4 size:>100MB"),
    ("offline_plus_fts", "offline:true backup"),
    ("fts_zero_hit", "nonexistent_zzqqxx"),
];

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert!(
        args.len() >= 3,
        "usage: scale_bench ingest <count> <db_path> | query <db_path>"
    );

    match args[1].as_str() {
        "ingest" => {
            let count: usize = args[2].parse().expect("valid count");
            let db_path = PathBuf::from(&args[3]);
            run_ingest(count, &db_path).await;
        }
        "query" => {
            let db_path = PathBuf::from(&args[2]);
            run_query_suite(&db_path).await;
        }
        other => {
            println!("unknown subcommand '{other}'");
            std::process::exit(2);
        }
    }
}

async fn run_ingest(count: usize, db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let open_start = Instant::now();
    let db = MetadataDb::open(db_path, false).expect("open db");
    let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;

    let accounts = [
        ("acc-personal", "google_drive", "personal", "online"),
        ("acc-college", "google_drive", "college", "online"),
        ("acc-work", "alpha_cloud", "work", "online"),
        ("acc-backup", "local_fs", "backup", "offline"),
    ];
    for (id, kind, label, health) in accounts {
        db.upsert_account(AccountRecord {
            id: id.to_owned(),
            provider_kind: kind.to_owned(),
            label: label.to_owned(),
            display_name: label.to_owned(),
            root_locator: format!("mock://{label}"),
            volume_uuid: None,
            capabilities: ProviderCapabilities::default(),
            quota_total: Some(15_000_000_000),
            quota_used: Some(2_000_000_000),
            quota_shared: kind == "google_drive",
            health_state: health.to_owned(),
            priority: 0,
            last_sync_at: Some(1_735_000_000_000),
            change_cursor: None,
            created_at: 1_735_000_000_000,
        })
        .await
        .expect("upsert account");
    }

    let prefixes = [
        "annual_report",
        "budget_q4",
        "vacation_photo",
        "project_backup",
        "meeting_notes",
        "lecture_video",
        "invoice_client",
        "research_paper",
        "music_track",
        "archive_snapshot",
    ];
    let exts = [
        "pdf", "xlsx", "jpg", "tar", "md", "mp4", "pdf", "docx", "flac", "zip",
    ];
    let folders = [
        "docs/2026/q1",
        "docs/2026/q2",
        "docs/2026/q3",
        "docs/2026/q4",
        "media/photos/2025",
        "media/videos/raw",
        "backups/weekly",
        "school/cs",
        "work/finance",
        "archives/cold",
    ];

    let ingest_start = Instant::now();
    let mut written: usize = 0;
    while written < count {
        let end = (written + BATCH_SIZE).min(count);
        let mut batch = Vec::with_capacity(end - written);
        for i in written..end {
            let (acct_id, _, _, _) = accounts[i % accounts.len()];
            let p_idx = i % prefixes.len();
            let f_idx = (i / 10) % folders.len();
            let name = format!("{}_{:07}.{}", prefixes[p_idx], i, exts[p_idx]);
            let parent_key = format!("/{}", folders[f_idx]);
            let logical_path = format!("{parent_key}/{name}");
            let size = match exts[p_idx] {
                "mp4" | "tar" | "zip" => 50_000_000u64 + ((i as u64 % 200) * 1_000_000),
                "pdf" | "flac" => 2_000_000u64 + ((i as u64 % 50) * 100_000),
                _ => 10_000u64 + ((i as u64 % 100) * 1_024),
            };
            let native_id = if acct_id == "acc-personal" || acct_id == "acc-college" {
                Some(format!("gid_{i:07}"))
            } else {
                None
            };
            batch.push(EntryRecord {
                id: 0,
                account_id: acct_id.to_owned(),
                native_id,
                parent_key,
                name_folded: name.to_lowercase(),
                name,
                logical_path,
                entry_kind: "file".to_owned(),
                size_bytes: Some(size),
                mime_type: None,
                extension: Some(exts[p_idx].to_owned()),
                modified_at: Some(1_735_000_000_000 + i64::try_from(i).unwrap_or(0)),
                checksum_kind: None,
                checksum_value: None,
                is_trashed: false,
                is_shared: i % 17 == 0,
                indexed_at: 1_735_000_000_000,
            });
        }
        db.upsert_entries_batch(batch).await.expect("batch upsert");
        written = end;
    }
    let ingest_secs = ingest_start.elapsed().as_secs_f64();

    let ckpt_start = Instant::now();
    db.checkpoint_truncate().await.expect("checkpoint");
    let ckpt_ms = ckpt_start.elapsed().as_secs_f64() * 1000.0;
    let usage = db.disk_usage();
    db.close().await.expect("close");

    #[allow(clippy::cast_precision_loss)]
    let rate = (count as f64) / ingest_secs;
    #[allow(clippy::cast_precision_loss)]
    let total_mb = (usage.total_bytes() as f64) / (1024.0 * 1024.0);
    println!(
        "INGEST count={count} open_ms={open_ms:.2} ingest_s={ingest_secs:.3} rate_per_s={rate:.0} ckpt_ms={ckpt_ms:.2} db_bytes={} wal_bytes={} shm_bytes={} total_mb={total_mb:.2}",
        usage.db_bytes, usage.wal_bytes, usage.shm_bytes
    );
}

async fn run_query_suite(db_path: &std::path::Path) {
    // 1. Cold open WITH PRAGMA quick_check(1).
    let qc_start = Instant::now();
    let db_qc = MetadataDb::open(db_path, true).expect("open quick_check");
    let open_qc_ms = qc_start.elapsed().as_secs_f64() * 1000.0;
    db_qc.close().await.expect("close qc");

    // 2. Open WITHOUT quick_check (normal warm startup).
    let fast_start = Instant::now();
    let db = MetadataDb::open(db_path, false).expect("open fast");
    let open_fast_ms = fast_start.elapsed().as_secs_f64() * 1000.0;
    let reader = db.open_reader().expect("open reader");
    println!("STARTUP open_with_quick_check_ms={open_qc_ms:.2} open_fast_ms={open_fast_ms:.2}");

    let iterations = 50usize;
    for (label, raw) in QUERIES {
        let parsed = ParsedQuery::parse(raw).expect("parse query");
        // Warmup
        for _ in 0..5 {
            let _ = execute_search_on_conn(&reader, &parsed, DEFAULT_PAGE_SIZE, 0).expect("warm");
        }
        let mut times_ms = Vec::with_capacity(iterations);
        let mut last_hits = 0usize;
        let mut last_has_more = false;
        for _ in 0..iterations {
            let page =
                execute_search_on_conn(&reader, &parsed, DEFAULT_PAGE_SIZE, 0).expect("search");
            #[allow(clippy::cast_precision_loss)]
            times_ms.push((page.elapsed_us as f64) / 1000.0);
            last_hits = page.hits.len();
            last_has_more = page.has_more;
        }
        times_ms.sort_by(f64::total_cmp);
        let p50 = percentile(&times_ms, 50.0);
        let p95 = percentile(&times_ms, 95.0);
        let p99 = percentile(&times_ms, 99.0);
        let max = times_ms.last().copied().unwrap_or(0.0);
        println!(
            "QUERY label={label} raw=\"{raw}\" hits={last_hits} has_more={last_has_more} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3} max_ms={max:.3}"
        );
    }

    // Diagnostic comparison: broad 100k-hit prefix query WITHOUT full-corpus bm25 sort
    let mut unranked_ms = Vec::with_capacity(iterations);
    let mut stmt = reader
        .prepare_cached(
            "SELECT e.id, e.name FROM entries_fts
             JOIN entries e ON e.id = entries_fts.rowid
             WHERE entries_fts MATCH '\"annual\"*' AND e.is_trashed = 0
             LIMIT 51",
        )
        .expect("prep unranked");
    for _ in 0..iterations {
        let t0 = Instant::now();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .expect("query unranked");
        let n = rows.count();
        assert_eq!(n, 51);
        unranked_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    unranked_ms.sort_by(f64::total_cmp);
    println!(
        "DIAG label=fts_prefix_100k_unranked p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3}",
        percentile(&unranked_ms, 50.0),
        percentile(&unranked_ms, 95.0),
        percentile(&unranked_ms, 99.0),
        unranked_ms.last().copied().unwrap_or(0.0)
    );

    db.close().await.expect("close");
}

fn percentile(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let idx = (((sorted.len() - 1) as f64) * (pct / 100.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}
