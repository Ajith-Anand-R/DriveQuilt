//! Reproducible native engine benchmark comparing baseline `std::fs` operations
//! against `drivequilt_native_ops` (`RustyFiles` `CopyFile2`, `FindFirstFileExW`, parallel `fastdelete`).
//!
//! Run in release mode:
//! `cargo run --release -p drivequilt_native_ops --example native_bench`
//!
//! Operates strictly inside an isolated temporary directory and cleans up automatically.

use std::io::Write;
use std::path::Path;
use std::time::Instant;

use drivequilt_native_ops::{
    ConflictPolicy, CopyOptions, OpControl, VerifyMode, copy_batch, copy_file, delete_permanent,
    list_dir_all, move_path,
};

type BenchResult<T> = Result<T, Box<dyn std::error::Error>>;

fn make_small_tree(
    root: &Path,
    dirs: usize,
    files_per_dir: usize,
    payload: &[u8],
) -> BenchResult<()> {
    for d in 0..dirs {
        let sub = root.join(format!("bucket_{d:03}"));
        std::fs::create_dir_all(&sub)?;
        for f in 0..files_per_dir {
            std::fs::write(sub.join(format!("item_{f:05}.dat")), payload)?;
        }
    }
    Ok(())
}

fn copy_tree_std(src: &Path, dst: &Path) -> BenchResult<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let from = e.path();
        let to = dst.join(e.file_name());
        if from.is_dir() {
            copy_tree_std(&from, &to)?;
        } else {
            let _ = std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn delete_tree_std(root: &Path) -> BenchResult<()> {
    if !root.exists() {
        return Ok(());
    }
    let mut stack = vec![root.to_path_buf()];
    let mut dirs = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)? {
            let p = e?.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                std::fs::remove_file(p)?;
            }
        }
        dirs.push(d);
    }
    for d in dirs.into_iter().rev() {
        std::fs::remove_dir(d)?;
    }
    Ok(())
}

fn bench_enum_100k(base: &Path, ctrl: &OpControl) -> BenchResult<()> {
    let enum_dir = base.join("enum_100k");
    std::fs::create_dir_all(&enum_dir)?;
    for i in 0..100_000usize {
        let _ = std::fs::File::create(enum_dir.join(format!("e_{i:06}.txt")))?;
    }
    let t = Instant::now();
    let mut std_count = 0usize;
    for e in std::fs::read_dir(&enum_dir)? {
        let _ = e?.metadata()?;
        std_count += 1;
    }
    let enum_std_ms = t.elapsed().as_secs_f64() * 1000.0;

    let t = Instant::now();
    let nat_entries = list_dir_all(&enum_dir)?;
    let enum_nat_ms = t.elapsed().as_secs_f64() * 1000.0;
    if std_count != 100_000 || nat_entries.len() != 100_000 {
        return Err("enumeration count mismatch".into());
    }
    #[allow(clippy::print_stdout)]
    {
        println!(
            "Enumerate 100,000 entries: std={enum_std_ms:.1} ms | native={enum_nat_ms:.1} ms | speedup={:.2}x",
            enum_std_ms / enum_nat_ms.max(0.001)
        );
    }
    let t = Instant::now();
    let _ = delete_permanent(&[enum_dir], ctrl, 0, None);
    #[allow(clippy::print_stdout)]
    {
        println!(
            "Cleanup 100,000 entries (native parallel): {:.1} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

#[allow(clippy::print_stdout)]
fn main() -> BenchResult<()> {
    let base = tempfile::tempdir()?;
    let ctrl = OpControl::new();
    println!(
        "DriveQuilt Native Engine Benchmark ({})",
        drivequilt_native_ops::backend_name()
    );
    println!("Isolated tempdir: {}", base.path().display());

    // 1. Copy 10,000 small files (std::fs sequential vs RustyFiles CopyFile2 + folder spread)
    let small_src = base.path().join("small_src");
    let small_std = base.path().join("small_dst_std");
    let small_nat = base.path().join("small_dst_native");
    let payload = vec![b'Q'; 1024];
    let t0 = Instant::now();
    make_small_tree(&small_src, 20, 500, &payload)?;
    println!(
        "Setup 10,000 x 1 KiB files: {:.1} ms",
        t0.elapsed().as_secs_f64() * 1000.0
    );

    let t = Instant::now();
    copy_tree_std(&small_src, &small_std)?;
    let copy_10k_std_ms = t.elapsed().as_secs_f64() * 1000.0;

    let copy_opts = CopyOptions {
        conflict: ConflictPolicy::Fail,
        verify: VerifyMode::Off,
        threads: 0,
        expected_blake3: None,
    };
    let t = Instant::now();
    let rep = copy_batch(&[(small_src, small_nat.clone())], &copy_opts, &ctrl, None);
    let copy_10k_nat_ms = t.elapsed().as_secs_f64() * 1000.0;
    if !rep.failures.is_empty() {
        return Err(format!("copy failures: {:?}", rep.failures).into());
    }
    println!(
        "Copy 10,000 small files: std={copy_10k_std_ms:.1} ms | native={copy_10k_nat_ms:.1} ms | speedup={:.2}x",
        copy_10k_std_ms / copy_10k_nat_ms.max(0.001)
    );

    // 2. Delete 10,000 files comparison + 20,000 files native parallel
    let t = Instant::now();
    delete_tree_std(&small_std)?;
    let del_10k_std_ms = t.elapsed().as_secs_f64() * 1000.0;

    let t = Instant::now();
    let del_rep = delete_permanent(&[small_nat], &ctrl, 0, None);
    let del_10k_nat_ms = t.elapsed().as_secs_f64() * 1000.0;
    if !del_rep.failures.is_empty() {
        return Err(format!("delete failures: {:?}", del_rep.failures).into());
    }
    println!(
        "Delete 10,000 files:     std={del_10k_std_ms:.1} ms | native={del_10k_nat_ms:.1} ms | speedup={:.2}x",
        del_10k_std_ms / del_10k_nat_ms.max(0.001)
    );

    let d20_a = base.path().join("d20_a");
    let d20_b = base.path().join("d20_b");
    make_small_tree(&d20_a, 20, 500, b"x")?;
    make_small_tree(&d20_b, 20, 500, b"x")?;
    let t = Instant::now();
    let del20 = delete_permanent(&[d20_a, d20_b], &ctrl, 0, None);
    let del_20k_nat_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Delete {} files (native parallel): {del_20k_nat_ms:.1} ms",
        del20.files_deleted
    );

    // 3. Large file copy (256 MiB)
    let large_src = base.path().join("large_256m.bin");
    let large_std = base.path().join("large_std.bin");
    let large_nat = base.path().join("large_nat.bin");
    let chunk = vec![0xA5u8; 4 * 1024 * 1024];
    {
        let mut f = std::fs::File::create(&large_src)?;
        for _ in 0..64 {
            f.write_all(&chunk)?;
        }
        f.sync_all()?;
    }
    let t = Instant::now();
    let _ = std::fs::copy(&large_src, &large_std)?;
    let large_std_ms = t.elapsed().as_secs_f64() * 1000.0;

    let t = Instant::now();
    let lres = copy_file(&large_src, &large_nat, &copy_opts, &ctrl, None)?;
    let large_nat_ms = t.elapsed().as_secs_f64() * 1000.0;
    if lres.bytes != 256 * 1024 * 1024 {
        return Err("large file byte count mismatch".into());
    }
    println!(
        "Copy 256 MiB large file: std={large_std_ms:.1} ms | native={large_nat_ms:.1} ms | speedup={:.2}x",
        large_std_ms / large_nat_ms.max(0.001)
    );

    // 4. Same-volume move (rename)
    let moved_dst = base.path().join("large_moved.bin");
    let t = Instant::now();
    let mres = move_path(&large_nat, &moved_dst, &copy_opts, &ctrl, None)?;
    let move_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Same-volume move (256 MiB, renamed={}): {move_ms:.3} ms",
        mres.renamed
    );

    bench_enum_100k(base.path(), &ctrl)?;
    Ok(())
}
