//! Reproducible cached-copy lookup benchmark, including a fresh reader per query.
//! Run: `cargo bench -p drivequilt_metadata --bench cached_copies`

use std::error::Error;
use std::io::Write;
use std::time::{Duration, Instant};

use criterion::{BenchmarkId, Criterion};
use drivequilt_core::{ProviderId, ProviderPath};
use drivequilt_metadata::{
    IndexOptions, MetadataDb, index_provider, lookup_file_copies_blocking, verify_indexed_file,
};
use drivequilt_storage::LocalFsProvider;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

struct Fixture {
    _temp: TempDir,
    db: MetadataDb,
    selected_id: i64,
}

async fn fixture(count: usize) -> Result<Fixture, Box<dyn Error>> {
    let temp = TempDir::new()?;
    let root = temp.path().join("files");
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("original"), b"identical fixture bytes")?;
    std::fs::write(root.join("renamed"), b"identical fixture bytes")?;
    let provider = LocalFsProvider::new(ProviderId::new("bench")?, "Benchmark", &root)?;
    let db = MetadataDb::open(temp.path().join("metadata.db"), false)?;
    let cancel = CancellationToken::new();
    index_provider(
        &db,
        &provider,
        &ProviderPath::root(),
        &IndexOptions::default(),
        &cancel,
    )
    .await?;
    let first = db
        .indexed_file_at("bench".to_owned(), "/original".to_owned())
        .await?;
    let second = db
        .indexed_file_at("bench".to_owned(), "/renamed".to_owned())
        .await?;
    verify_indexed_file(&db, &provider, first.entry.id, &cancel).await?;
    verify_indexed_file(&db, &provider, second.entry.id, &cancel).await?;
    let mut batch = Vec::with_capacity(1000);
    for index in 2..count {
        let mut record = first.entry.clone();
        record.id = 0;
        record.native_id = None;
        record.name = format!("synthetic-{index:08}.dat");
        record.name_folded.clone_from(&record.name);
        record.logical_path = format!("/{}", record.name);
        record.size_bytes = Some(1000 + u64::try_from(index % 5000)?);
        record.checksum_kind = None;
        record.checksum_value = None;
        batch.push(record);
        if batch.len() == 1000 {
            db.upsert_entries_batch(std::mem::take(&mut batch)).await?;
        }
    }
    db.upsert_entries_batch(batch).await?;
    db.checkpoint_truncate().await?;
    Ok(Fixture {
        _temp: temp,
        db,
        selected_id: first.entry.id,
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let runtime = Runtime::new()?;
    let mut criterion = Criterion::default().configure_from_args();
    let mut group = criterion.benchmark_group("cached_copies_warm_os_cache_fresh_reader");
    group
        .sample_size(50)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3));
    for count in [100_000usize, 1_000_000] {
        let fixture = runtime.block_on(fixture(count))?;
        let mut error = None;
        group.bench_function(BenchmarkId::from_parameter(count), |bench| {
            bench.iter_custom(|iterations| {
                let started = Instant::now();
                for _ in 0..iterations {
                    match lookup_file_copies_blocking(&fixture.db, fixture.selected_id, 50) {
                        Ok(report)
                            if report.known_copies.len() == 1 && report.candidates.is_empty() =>
                        {
                            std::hint::black_box(report);
                        }
                        Ok(_) => {
                            error = Some("benchmark lookup returned incorrect results".to_owned());
                            break;
                        }
                        Err(failure) => {
                            error = Some(failure.to_string());
                            break;
                        }
                    }
                }
                started.elapsed()
            });
        });
        let mut latency_ns = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let started = Instant::now();
            std::hint::black_box(lookup_file_copies_blocking(
                &fixture.db,
                fixture.selected_id,
                50,
            )?);
            latency_ns.push(started.elapsed().as_nanos());
        }
        latency_ns.sort_unstable();
        writeln!(
            std::io::stdout().lock(),
            "{count} entries, 1000 individual warm-cache lookups: p50={} ns p95={} ns p99={} ns",
            latency_ns[499],
            latency_ns[949],
            latency_ns[989]
        )?;
        runtime.block_on(fixture.db.close())?;
        if let Some(error) = error {
            return Err(error.into());
        }
    }
    group.finish();
    criterion.final_summary();
    Ok(())
}
