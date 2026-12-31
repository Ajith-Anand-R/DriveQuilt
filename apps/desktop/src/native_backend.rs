//! Non-blocking async bridge exposing `DriveQuilt`'s native `RustyFiles` & Glint engines
//! (`drivequilt_native_ops`, `drivequilt_native_index`, `drivequilt_storage_analysis`,
//! `drivequilt_archive`, and pure-Rust `drivequilt_search`) to the Iced desktop UI.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use drivequilt_core::VirtualPath;
use drivequilt_native_index::{FileIndex, IndexBackend};
use drivequilt_native_ops::{
    OpControl, RenameUndoPair, apply_bulk_rename, delete_permanent, move_to_recycle_bin,
    undo_bulk_rename,
};
use drivequilt_search::{
    ContentMatch, ContentSearchOptions, DEFAULT_PAGE_SIZE, SearchEngine, SearchHit, score_filename,
    search_content,
};
use drivequilt_storage::DriveQuiltConfig;
use drivequilt_storage_analysis::{
    Rect, StorageReport, TreemapTile, analyze_directory, layout_treemap,
};

use crate::backend::{load_runtime, open_metadata_db};

/// Result bundle returned by the native storage intelligence analyzer.
#[derive(Debug, Clone)]
pub(crate) struct NativeAnalysisResult {
    /// Human-readable backend name used for indexing (`NTFS USN/MFT` or `Fast Native Walk`).
    pub(crate) index_backend: &'static str,
    /// Optional reason why NTFS USN fell back to native walk (e.g., non-admin session).
    pub(crate) fallback_reason: Option<String>,
    /// Number of entries seen during index build.
    pub(crate) indexed_entries: usize,
    /// Number of files materialized in the live vendored `glint_index::tree::Tree`.
    pub(crate) glint_tree_files: u64,
    /// True when `sd_fs_watcher::FsWatcher` successfully attached to the scanned root.
    pub(crate) watcher_verified: bool,
    /// Index build wall time in microseconds.
    pub(crate) index_elapsed_us: u64,
    /// Full disk usage breakdown, largest files, extensions, and volume utilization.
    pub(crate) report: StorageReport,
    /// Precomputed squarified treemap tiles inside a canonical 960×340 canvas.
    pub(crate) treemap_tiles: Vec<TreemapTile>,
}

/// Resolves a virtual path to its validated local OS filesystem path (only for `LocalFsProvider`).
pub(crate) fn resolve_local_os_path(
    cfg: &DriveQuiltConfig,
    virtual_path: &str,
) -> Result<Option<PathBuf>, String> {
    let vp = VirtualPath::parse(virtual_path).map_err(|e| e.to_string())?;
    let Some((pid, rel)) = vp.resolve().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let Some(local) = cfg.local_providers.iter().find(|p| p.id == pid) else {
        return Ok(None);
    };
    let canonical_root = std::fs::canonicalize(&local.root_path).map_err(|e| {
        format!(
            "Cannot access local root '{}': {e}",
            local.root_path.display()
        )
    })?;
    let mut candidate = canonical_root.clone();
    for seg in rel.segments() {
        candidate.push(seg);
    }
    if !candidate.starts_with(&canonical_root) {
        return Err("Resolved path escaped configured local root.".to_owned());
    }
    Ok(Some(candidate))
}

/// Deletes items safely using Windows Recycle Bin (when `recycle = true` and target is local)
/// or parallel `fastdelete` (when `recycle = false` and target is local), falling back to
/// `StorageProvider` for remote/cloud providers.
pub(crate) async fn delete_entries_smart(
    targets: Vec<(String, bool)>,
    recycle: bool,
) -> Result<String, String> {
    let (cfg, registry, _) = load_runtime()?;
    let mut local_paths = Vec::new();
    let mut remote_targets = Vec::new();

    for (vp_str, is_dir) in targets {
        match resolve_local_os_path(&cfg, &vp_str) {
            Ok(Some(os_path)) => local_paths.push(os_path),
            Ok(None) => remote_targets.push((vp_str, is_dir)),
            Err(err) => return Err(format!("{vp_str}: {err}")),
        }
    }

    let mut summary_parts = Vec::new();
    let mut errors = Vec::new();

    if !local_paths.is_empty() {
        let local_res = tokio::task::spawn_blocking(move || {
            if recycle {
                match move_to_recycle_bin(&local_paths) {
                    Ok(rep) => {
                        let errs: Vec<String> = rep
                            .failures
                            .into_iter()
                            .map(|(p, r)| format!("{}: {r}", p.display()))
                            .collect();
                        Ok((
                            format!("Moved {} item(s) to Recycle Bin.", rep.recycled.len()),
                            errs,
                        ))
                    }
                    Err(e) => Err(format!("Recycle Bin unavailable: {e}")),
                }
            } else {
                let ctrl = OpControl::new();
                let rep = delete_permanent(&local_paths, &ctrl, 0, None);
                let errs: Vec<String> = rep
                    .failures
                    .into_iter()
                    .map(|(p, r)| format!("{}: {r}", p.display()))
                    .collect();
                Ok((
                    format!(
                        "Permanently deleted {} file(s) and {} folder(s).",
                        rep.files_deleted, rep.dirs_deleted
                    ),
                    errs,
                ))
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        summary_parts.push(local_res.0);
        errors.extend(local_res.1);
    }

    if !remote_targets.is_empty() {
        let mut deleted = 0usize;
        for (path, is_dir) in remote_targets {
            let vp = VirtualPath::parse(&path).map_err(|e| e.to_string())?;
            let (provider, rel) = registry.resolve(&vp).map_err(|e| e.to_string())?;
            let res = if is_dir {
                provider.delete_empty_dir(&rel).await
            } else {
                provider.delete_file(&rel).await
            };
            match res {
                Ok(()) => deleted += 1,
                Err(e) => errors.push(format!("{path}: {e}")),
            }
        }
        summary_parts.push(format!("Deleted {deleted} remote item(s)."));
    }

    if errors.is_empty() {
        Ok(summary_parts.join(" "))
    } else {
        Err(format!(
            "{} ({} error(s): {})",
            summary_parts.join(" "),
            errors.len(),
            errors.join("; ")
        ))
    }
}

/// Applies a swap-safe bulk rename inside a local folder and returns undo pairs.
pub(crate) async fn execute_bulk_rename(
    dir_virtual_path: String,
    pairs: Vec<(String, String)>,
) -> Result<(String, Vec<RenameUndoPair>), String> {
    let (cfg, _, _) = load_runtime()?;
    let os_dir = resolve_local_os_path(&cfg, &dir_virtual_path)?
        .ok_or_else(|| "Bulk rename currently supports local storage folders.".to_owned())?;
    let count = pairs.iter().filter(|(a, b)| a != b).count();
    let undo = tokio::task::spawn_blocking(move || apply_bulk_rename(&os_dir, &pairs))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok((format!("Renamed {count} item(s). Undo is available."), undo))
}

/// Reverses the last bulk rename operation using swap-safe planning.
pub(crate) async fn execute_undo_rename(pairs: Vec<RenameUndoPair>) -> Result<String, String> {
    let count = tokio::task::spawn_blocking(move || undo_bulk_rename(&pairs))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(format!("Restored {count} renamed item(s)."))
}

/// Extracts a local archive (`.zip` / optional `.tar.gz`) safely into a sibling folder.
pub(crate) async fn extract_local_archive(virtual_path: String) -> Result<String, String> {
    let (cfg, _, _) = load_runtime()?;
    let archive_path = resolve_local_os_path(&cfg, &virtual_path)?
        .ok_or_else(|| "Archive extraction currently supports local storage files.".to_owned())?;
    let stem = archive_path.file_stem().map_or_else(
        || "extracted".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let dest_dir = archive_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(stem);
    let rep = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        drivequilt_archive::extract_archive(&archive_path, &dest_dir, &cancel)
            .map(|r| (r, dest_dir))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(format!(
        "Extracted {} file(s) ({} bytes) to '{}'.",
        rep.0.files_extracted,
        rep.0.bytes_written,
        rep.1.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Runs native NTFS/USN (or graceful native walk fallback) indexing + parallel disk analysis
/// + squarified treemap generation for the specified local path (or first local provider root).
pub(crate) async fn run_native_storage_analysis(
    target_root: Option<PathBuf>,
) -> Result<NativeAnalysisResult, String> {
    let root = if let Some(p) = target_root {
        p
    } else {
        let (cfg, _, _) = load_runtime()?;
        let first = cfg.local_providers.first().ok_or_else(|| {
            "Connect a local storage folder to run native disk analysis.".to_owned()
        })?;
        PathBuf::from(&first.root_path)
    };
    let root_for_watch = root.clone();
    let mut result = tokio::task::spawn_blocking(move || {
        let index = FileIndex::build(&root);
        let idx_stats = index.stats();
        let (glint_tree, _) = index.to_glint_tree();
        let glint_tree_files = glint_tree.stats().files;
        let report = analyze_directory(&root, 15, 12);
        let treemap_tiles = layout_treemap(&report.children, Rect::new(0.0, 0.0, 960.0, 340.0), 18);
        let backend_label = match idx_stats.backend {
            IndexBackend::NtfsUsn => "NTFS USN/MFT",
            IndexBackend::NativeWalk => "Fast Native Walk",
        };
        Ok::<NativeAnalysisResult, String>(NativeAnalysisResult {
            index_backend: backend_label,
            fallback_reason: idx_stats.fallback_reason,
            indexed_entries: idx_stats.entry_count,
            glint_tree_files,
            watcher_verified: false,
            index_elapsed_us: idx_stats.elapsed_us,
            report,
            treemap_tiles,
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    // Probe Spacedrive `sd-fs-watcher` directly against the scanned local root.
    let watcher = drivequilt_native_index::sd_fs_watcher::FsWatcher::new(
        drivequilt_native_index::sd_fs_watcher::WatcherConfig::default(),
    );
    let attached = watcher
        .watch(
            &root_for_watch,
            drivequilt_native_index::sd_fs_watcher::WatchConfig::shallow(),
        )
        .await
        .is_ok();
    if attached {
        let _ = watcher.unwatch(&root_for_watch).await;
    }
    result.watcher_verified = attached;
    Ok(result)
}

/// Runs pure-Rust content search across all configured local provider roots (no `rg` needed).
pub(crate) async fn run_local_content_search(query: String) -> Result<Vec<ContentMatch>, String> {
    let (cfg, _, _) = load_runtime()?;
    let roots: Vec<PathBuf> = cfg
        .local_providers
        .iter()
        .map(|p| PathBuf::from(&p.root_path))
        .collect();
    if roots.is_empty() {
        return Err("Connect a local storage folder to search file contents.".to_owned());
    }
    tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let opts = ContentSearchOptions::default();
        let mut all = Vec::new();
        for root in roots {
            let hits = search_content(&root, &query, &opts, &cancel);
            all.extend(hits);
            if all.len() >= opts.max_results {
                all.truncate(opts.max_results);
                break;
            }
        }
        all
    })
    .await
    .map_err(|e| e.to_string())
}

/// Runs SQLite FTS5 search with optional Glint-budget typo-tolerant fallback & ranking.
pub(crate) async fn run_search_ranked(
    query: String,
    offset: usize,
    typo_tolerant: bool,
) -> Result<(Vec<SearchHit>, bool, u64), String> {
    let db = open_metadata_db(false)?;
    let engine = SearchEngine::new(db.clone());
    let page = engine
        .search(&query, DEFAULT_PAGE_SIZE, offset)
        .await
        .map_err(|e| e.to_string())?;

    if !page.hits.is_empty() || !typo_tolerant || query.contains(':') || offset > 0 {
        let _ = db.close().await;
        return Ok((page.hits, page.has_more, page.elapsed_us));
    }

    // Typo-tolerant fallback scan across indexed filenames using Glint's edit budget.
    let started = std::time::Instant::now();
    let db_clone = db.clone();
    let q_owned = query.clone();
    let fuzzy_hits = tokio::task::spawn_blocking(move || -> Result<Vec<SearchHit>, String> {
        let conn = db_clone.open_reader().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT e.id, a.label, a.provider_kind, e.logical_path, e.name, e.entry_kind,
                        e.extension, e.size_bytes, e.modified_at, a.health_state,
                        e.checksum_kind, e.checksum_value, e.is_trashed
                 FROM entries e
                 JOIN accounts a ON a.id = e.account_id
                 WHERE e.is_trashed = 0
                 LIMIT 20000",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let id: i64 = row.get(0)?;
                let label: String = row.get(1)?;
                let provider_kind: String = row.get(2)?;
                let logical: String = row.get(3)?;
                let name: String = row.get(4)?;
                let kind: String = row.get(5)?;
                let ext: Option<String> = row.get(6)?;
                let size: Option<i64> = row.get(7)?;
                let modified: Option<i64> = row.get(8)?;
                let health: String = row.get(9)?;
                let checksum_kind: Option<String> = row.get(10)?;
                let checksum_value: Option<String> = row.get(11)?;
                let is_trashed: i64 = row.get(12)?;
                Ok((
                    id,
                    label,
                    provider_kind,
                    logical,
                    name,
                    kind,
                    ext,
                    size,
                    modified,
                    health,
                    checksum_kind,
                    checksum_value,
                    is_trashed != 0,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut scored: Vec<(u32, SearchHit)> = Vec::new();
        for r in rows {
            let (
                id,
                label,
                provider_kind,
                logical,
                name,
                kind,
                ext,
                size,
                modified,
                health,
                checksum_kind,
                checksum_value,
                is_trashed,
            ) = r.map_err(|e| e.to_string())?;
            if let Some(score) = score_filename(&name, &q_owned, true) {
                scored.push((
                    score,
                    SearchHit {
                        entry_id: id,
                        account_label: label.clone(),
                        provider_kind,
                        is_offline: health != "online",
                        health_state: health,
                        virtual_path: format!("/{label}{logical}"),
                        name,
                        entry_kind: kind,
                        extension: ext,
                        size_bytes: size.and_then(|v| u64::try_from(v).ok()),
                        modified_at: modified,
                        checksum_kind,
                        checksum_value,
                        is_trashed,
                    },
                ));
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        Ok(scored
            .into_iter()
            .take(DEFAULT_PAGE_SIZE)
            .map(|(_, h)| h)
            .collect())
    })
    .await
    .map_err(|e| e.to_string())??;

    let elapsed = u64::try_from(started.elapsed().as_micros()).unwrap_or(page.elapsed_us);
    let _ = db.close().await;
    Ok((fuzzy_hits, false, elapsed))
}
