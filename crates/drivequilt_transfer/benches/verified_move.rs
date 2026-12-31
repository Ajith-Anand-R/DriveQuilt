//! Full local move workflow, including fresh source verification and fixture reset.

use std::io::Write;
use std::sync::Arc;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use drivequilt_core::{OverwritePolicy, ProviderId, VirtualPath};
use drivequilt_metadata::{MetadataDb, TransferOpKind};
use drivequilt_storage::{LocalFsProvider, StorageRegistry};
use drivequilt_transfer::{TransferEngine, TransferEngineConfig};
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

fn benchmark_failure(error: &dyn std::error::Error) -> ! {
    if writeln!(
        std::io::stderr().lock(),
        "Generated-fixture move benchmark failed: {error}"
    )
    .is_err()
    {
        std::process::exit(2);
    }
    std::process::exit(1);
}

fn workflow(c: &mut Criterion) {
    run_workflow(c).unwrap_or_else(|error| benchmark_failure(error.as_ref()));
}

fn run_workflow(c: &mut Criterion) -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    let temp = TempDir::new()?;
    let source_root = temp.path().join("source");
    let target_root = temp.path().join("target");
    std::fs::create_dir(&source_root)?;
    std::fs::create_dir(&target_root)?;
    let registry = Arc::new(StorageRegistry::new());
    for (slug, root) in [("source", &source_root), ("target", &target_root)] {
        registry.register(Arc::new(LocalFsProvider::new(
            ProviderId::new(slug)?,
            slug,
            root,
        )?))?;
    }
    let db = MetadataDb::open(temp.path().join("journal.db"), true)?;
    let engine = TransferEngine::new(db, registry, TransferEngineConfig::default());
    let source = VirtualPath::parse("/source/fixture.bin")?;
    let target = VirtualPath::parse("/target/fixture.bin")?;
    let cancel = CancellationToken::new();
    let mut group = c.benchmark_group("verified_move_with_fixture_reset");
    for size in [1024usize, 1024 * 1024] {
        let data = vec![0x5a; size];
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |bench, _| {
            let iteration = || -> Result<(), Box<dyn std::error::Error>> {
                std::fs::write(source_root.join("fixture.bin"), &data)?;
                runtime.block_on(async {
                    engine
                        .enqueue_virtual(
                            TransferOpKind::Move,
                            &source,
                            &target,
                            OverwritePolicy::Fail,
                        )
                        .await?;
                    let result = engine.run_until_idle(&cancel, None).await?;
                    if result.completed != 1 || result.failed != 0 {
                        return Err("generated-fixture move did not complete".into());
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                })?;
                std::fs::remove_file(target_root.join("fixture.bin"))?;
                Ok(())
            };
            bench.iter(|| {
                iteration().unwrap_or_else(|error| benchmark_failure(error.as_ref()));
            });
        });
    }
    group.finish();
    Ok(())
}

criterion_group!(benches, workflow);
criterion_main!(benches);
