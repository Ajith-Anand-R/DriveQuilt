//! Criterion benchmarks for `DriveQuilt` Phase 1 core storage operations.

// Benchmark harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use bytes::Bytes;
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use drivequilt_core::{OverwritePolicy, ProviderId, ProviderPath, TransferOptions, VirtualPath};
use drivequilt_storage::{
    LocalFsProvider, MemoryProvider, StorageProvider, StorageRegistry, TransferEndpoint,
    copy_between_providers, copy_between_providers_checked, hash_local_file,
};
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

fn bench_path_and_registry(c: &mut Criterion) {
    c.bench_function("virtual_path_parse_and_resolve", |b| {
        b.iter(|| {
            let vp = VirtualPath::parse("/documents/reports/2026/summary.pdf").expect("valid");
            let _ = vp.resolve().expect("resolve");
        });
    });

    c.bench_function("registry_register_and_resolve", |b| {
        let mem: Arc<dyn StorageProvider> = Arc::new(
            MemoryProvider::new(ProviderId::new("scratch").expect("id"), "Scratch").expect("mem"),
        );
        let vp = VirtualPath::parse("/scratch/folder/file.bin").expect("vp");
        b.iter(|| {
            let reg = StorageRegistry::new();
            reg.register(Arc::clone(&mem)).expect("reg");
            let _ = reg.resolve(&vp).expect("resolve");
        });
    });
}

fn bench_local_io_and_copy(c: &mut Criterion) {
    let rt = Runtime::new().expect("tokio runtime");
    let tmp = TempDir::new().expect("temp dir");
    let root_a = tmp.path().join("a");
    let root_b = tmp.path().join("b");
    std::fs::create_dir_all(&root_a).expect("mkdir a");
    std::fs::create_dir_all(&root_b).expect("mkdir b");

    let provider_a = Arc::new(
        LocalFsProvider::new(ProviderId::new("src").expect("id"), "Source", &root_a)
            .expect("local a"),
    );
    let provider_b = Arc::new(
        LocalFsProvider::new(ProviderId::new("dst").expect("id"), "Dest", &root_b)
            .expect("local b"),
    );

    // Seed small directory for listing/stat benchmarks.
    rt.block_on(async {
        for i in 0..50u32 {
            let p = ProviderPath::parse(format!("dir/item_{i:02}.txt")).expect("path");
            let mut w = provider_a
                .open_writer(&p, OverwritePolicy::Overwrite)
                .await
                .expect("writer");
            w.write_chunk(Bytes::from_static(b"hello benchmark"))
                .await
                .expect("write");
            let _ = w.finish().await.expect("finish");
        }
    });

    let dir_path = ProviderPath::parse("dir").expect("dir");
    let stat_path = ProviderPath::parse("dir/item_00.txt").expect("item");

    c.bench_function("local_list_50_entries", |b| {
        b.iter(|| rt.block_on(provider_a.list(&dir_path)).expect("list"));
    });

    c.bench_function("local_stat_file", |b| {
        b.iter(|| rt.block_on(provider_a.stat(&stat_path)).expect("stat"));
    });

    let mut group = c.benchmark_group("throughput");
    for size in [1024usize, 1024 * 1024] {
        let data = vec![0x5Au8; size];
        let src_path = ProviderPath::parse(format!("bench_{size}.bin")).expect("src");
        let dst_path = ProviderPath::parse(format!("copy_{size}.bin")).expect("dst");
        let src_vp = VirtualPath::from_parts(&provider_a.descriptor().id, &src_path);
        let dst_vp = VirtualPath::from_parts(&provider_b.descriptor().id, &dst_path);

        rt.block_on(async {
            let mut w = provider_a
                .open_writer(&src_path, OverwritePolicy::Overwrite)
                .await
                .expect("writer");
            w.write_chunk(Bytes::copy_from_slice(&data))
                .await
                .expect("write");
            let _ = w.finish().await.expect("finish");
        });

        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(
            BenchmarkId::new("cross_provider_copy_verified", size),
            &size,
            |b, _| {
                let opts = TransferOptions {
                    buffer_size: 1024 * 1024,
                    overwrite: OverwritePolicy::Overwrite,
                    verify_blake3: true,
                };
                let cancel = CancellationToken::new();
                b.iter(|| {
                    rt.block_on(copy_between_providers(
                        TransferEndpoint {
                            provider: provider_a.as_ref(),
                            path: &src_path,
                            label: &src_vp,
                        },
                        TransferEndpoint {
                            provider: provider_b.as_ref(),
                            path: &dst_path,
                            label: &dst_vp,
                        },
                        &opts,
                        &cancel,
                        None,
                    ))
                    .expect("copy");
                });
            },
        );

        let raw_file = root_a.join(src_path.as_str());
        group.bench_with_input(
            BenchmarkId::new("blake3_local_hash", size),
            &size,
            |b, _| {
                b.iter(|| {
                    rt.block_on(hash_local_file(&raw_file, 1024 * 1024))
                        .expect("hash")
                });
            },
        );
    }
    group.finish();
}

fn bench_guarded_copy(c: &mut Criterion) {
    let runtime = Runtime::new().expect("runtime");
    let temp = TempDir::new().expect("temp");
    let source_root = temp.path().join("source");
    let target_root = temp.path().join("target");
    std::fs::create_dir(&source_root).expect("source directory");
    std::fs::create_dir(&target_root).expect("target directory");
    let source = LocalFsProvider::new(
        ProviderId::new("source").expect("id"),
        "Source",
        &source_root,
    )
    .expect("provider");
    let target = LocalFsProvider::new(
        ProviderId::new("target").expect("id"),
        "Target",
        &target_root,
    )
    .expect("provider");
    let path = ProviderPath::parse("file.bin").expect("path");
    let src = VirtualPath::parse("/source/file.bin").expect("source path");
    let dst = VirtualPath::parse("/target/file.bin").expect("target path");
    let mut group = c.benchmark_group("guarded_copy_and_cleanup");
    for size in [1024usize, 1024 * 1024] {
        let data = vec![0x5Au8; size];
        std::fs::write(source_root.join("file.bin"), &data).expect("generated fixture");
        let expected = blake3::hash(&data).to_hex().to_string();
        let options = TransferOptions::default();
        let cancel = CancellationToken::new();
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |bench, _| {
            bench.iter(|| {
                runtime
                    .block_on(copy_between_providers_checked(
                        TransferEndpoint {
                            provider: &source,
                            path: &path,
                            label: &src,
                        },
                        TransferEndpoint {
                            provider: &target,
                            path: &path,
                            label: &dst,
                        },
                        &options,
                        &cancel,
                        None,
                        Some(&expected),
                    ))
                    .expect("guarded copy");
                runtime
                    .block_on(target.delete_file(&path))
                    .expect("cleanup generated benchmark copy");
            });
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_path_and_registry,
    bench_local_io_and_copy,
    bench_guarded_copy
);
criterion_main!(benches);
