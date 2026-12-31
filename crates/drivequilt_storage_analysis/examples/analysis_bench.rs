//! Reproducible benchmark for `drivequilt_native_index` (Glint-adapted) and
//! `drivequilt_storage_analysis` (`RustyFiles` squarified treemap + parallel disk scan).

use std::time::Instant;

use drivequilt_native_index::{FileIndex, IndexQuery};
use drivequilt_native_ops::{OpControl, delete_permanent};
use drivequilt_storage_analysis::{Rect, analyze_directory, analyze_index, layout_treemap};

#[allow(clippy::print_stdout)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base = tempfile::tempdir()?;
    let root = base.path().join("corpus");
    for d in 0..50usize {
        let sub = root.join(format!("folder_{d:02}"));
        std::fs::create_dir_all(&sub)?;
        for f in 0..400usize {
            let ext = match f % 4 {
                0 => "pdf",
                1 => "rs",
                2 => "png",
                _ => "log",
            };
            std::fs::write(sub.join(format!("report_{d}_{f:03}.{ext}")), b"drivequilt")?;
        }
    }

    let t = Instant::now();
    let idx = FileIndex::build_with_options(&root, false, &|| false);
    let idx_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Index 20,000 files ({}): {idx_ms:.1} ms ({} entries)",
        idx.backend.label(),
        idx.len()
    );

    let t = Instant::now();
    let hits = idx.search(&IndexQuery {
        text: "report_25".to_owned(),
        extension: Some("pdf".to_owned()),
        ..IndexQuery::default()
    });
    let search_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "In-memory search (20,000 files): {search_ms:.3} ms ({} hits)",
        hits.len()
    );

    let t = Instant::now();
    let rep_idx = analyze_index(&idx, 10, 10);
    let index_scan_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Storage analysis from index: {index_scan_ms:.2} ms ({} top children, {} bytes)",
        rep_idx.children.len(),
        rep_idx.total_bytes
    );

    let t = Instant::now();
    let rep_dir = analyze_directory(&root, 10, 10);
    let live_scan_ms = t.elapsed().as_secs_f64() * 1000.0;
    let tiles = layout_treemap(&rep_dir.children, Rect::new(0.0, 0.0, 960.0, 340.0), 18);
    println!(
        "Parallel live disk analysis + treemap: {live_scan_ms:.1} ms ({} tiles)",
        tiles.len()
    );

    let _ = delete_permanent(&[root], &OpControl::new(), 0, None);
    Ok(())
}
