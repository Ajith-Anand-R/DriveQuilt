//! Non-blocking async bridge exposing `DriveQuilt`'s native `RustyFiles` & Glint engines
//! (`drivequilt_native_ops`, `drivequilt_native_index`, `drivequilt_storage_analysis`,
//! `drivequilt_archive`, and pure-Rust `drivequilt_search`) to the Iced desktop UI.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use drivequilt_core::VirtualPath;
use drivequilt_native_index::{FileIndex, IndexBackend};
use drivequilt_native_ops::{
    OpControl, RecycleItem, RenameUndoPair, apply_bulk_rename, delete_permanent,
    delete_recycle_item_permanent, empty_recycle_bin, list_recycle_bin, move_to_recycle_bin,
    restore_recycle_item, undo_bulk_rename,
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
    /// True when a persisted Glint snapshot was written (or updated) for reuse on next start.
    pub(crate) snapshot_persisted: bool,
    /// Real byte delta compared to the previous recorded scan for the same root.
    pub(crate) growth_delta_bytes: Option<i64>,
    /// Number of historical scans stored for this root.
    pub(crate) growth_points: usize,
}

/// Summary of background Glint snapshot loading performed at application startup.
#[derive(Debug, Clone)]
pub(crate) struct GlintStartupSummary {
    /// Valid persisted snapshots loaded cleanly without blocking startup.
    pub(crate) loaded_snapshots: usize,
    /// Total indexed file records loaded from snapshots.
    pub(crate) total_files: u64,
    /// Snapshots older than 24 hours (eligible for background reconciliation).
    pub(crate) stale_count: usize,
    /// Corrupt or incompatible snapshots safely removed.
    pub(crate) corrupt_removed: usize,
    /// Background load wall time in milliseconds.
    pub(crate) elapsed_ms: u64,
    /// Total growth-history records loaded across roots.
    pub(crate) reconciled_roots: usize,
}

/// One persisted storage growth observation for a real local scan.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct GrowthPoint {
    pub(crate) root: String,
    pub(crate) total_bytes: u64,
    pub(crate) file_count: u64,
    pub(crate) dir_count: u64,
    pub(crate) recorded_at_ms: i64,
}

/// Resolves either a direct local OS path (`C:\...`) or a configured local provider virtual path.
pub(crate) fn resolve_local_os_path(
    cfg: &DriveQuiltConfig,
    virtual_path: &str,
) -> Result<Option<PathBuf>, String> {
    if crate::local_devices::is_os_path(virtual_path) {
        let norm = crate::local_devices::normalize_os_path(virtual_path);
        return Ok(Some(PathBuf::from(norm)));
    }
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

/// Lists entries inside a local archive using vendored `rf-archive` (ZIP, 7z, tar*, ISO/UDF).
/// Returns `(entries, is_editable)`.
pub(crate) async fn list_archive_entries(
    virtual_path: String,
) -> Result<(Vec<drivequilt_archive::ArchiveEntry>, bool), String> {
    let (cfg, _, _) = load_runtime()?;
    let archive_path = resolve_local_os_path(&cfg, &virtual_path)?
        .ok_or_else(|| "Archive browsing currently supports local storage files.".to_owned())?;
    tokio::task::spawn_blocking(move || {
        let editable = drivequilt_archive::is_archive_editable(&archive_path);
        let entries = drivequilt_archive::list_archive(&archive_path).map_err(|e| e.to_string())?;
        Ok((entries, editable))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Deletes a single entry inside an editable local archive via vendored `rf-archive::delete`.
pub(crate) async fn delete_local_archive_entry(
    archive_vp: String,
    inner_path: String,
) -> Result<String, String> {
    let (cfg, _, _) = load_runtime()?;
    let archive_path = resolve_local_os_path(&cfg, &archive_vp)?
        .ok_or_else(|| "Archive editing currently supports local storage files.".to_owned())?;
    let deleted_name = inner_path.clone();
    tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        drivequilt_archive::delete_archive_entries(&archive_path, &[inner_path], &cancel)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(format!("Removed '{deleted_name}' from archive."))
}

/// Creates a directory inside an editable local archive via vendored `rf-archive::create_dir`.
pub(crate) async fn create_local_archive_dir(
    archive_vp: String,
    name: String,
) -> Result<String, String> {
    let trimmed = name.trim().to_owned();
    if trimmed.is_empty() {
        return Err("Enter a folder name.".to_owned());
    }
    let (cfg, _, _) = load_runtime()?;
    let archive_path = resolve_local_os_path(&cfg, &archive_vp)?
        .ok_or_else(|| "Archive editing currently supports local storage files.".to_owned())?;
    let created_name = trimmed.clone();
    tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        drivequilt_archive::create_folder_in_archive(&archive_path, "", &trimmed, &cancel)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(format!("Created folder '{created_name}' inside archive."))
}

/// Picks a local file and adds it into an editable archive via vendored `rf-archive::add`.
pub(crate) async fn add_local_file_to_archive(archive_vp: String) -> Result<String, String> {
    let picked = crate::backend::pick_upload_file()
        .await
        .ok_or_else(|| "Cancelled.".to_owned())?;
    let (cfg, _, _) = load_runtime()?;
    let archive_path = resolve_local_os_path(&cfg, &archive_vp)?
        .ok_or_else(|| "Archive editing currently supports local storage files.".to_owned())?;
    let fname = picked
        .file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
    tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        drivequilt_archive::add_files_to_archive(&archive_path, &[picked], "", &cancel)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(format!("Added '{fname}' to archive."))
}

/// Compresses selected local items into a sibling `.zip` archive via vendored `rf-archive`.
pub(crate) async fn create_zip_from_selection(
    dir_virtual_path: String,
    target_paths: Vec<String>,
) -> Result<String, String> {
    create_archive_from_selection(
        dir_virtual_path,
        target_paths,
        drivequilt_archive::ArchiveFormat::Zip,
    )
    .await
}

/// Compresses selected local items into a `.zip`, `.7z`, or `.tar.zst` archive via `rf-archive`.
pub(crate) async fn create_archive_from_selection(
    dir_virtual_path: String,
    target_paths: Vec<String>,
    format: drivequilt_archive::ArchiveFormat,
) -> Result<String, String> {
    let (cfg, _, _) = load_runtime()?;
    let os_dir = resolve_local_os_path(&cfg, &dir_virtual_path)?
        .ok_or_else(|| "Archive creation currently supports local storage folders.".to_owned())?;
    let mut os_sources = Vec::with_capacity(target_paths.len());
    for vp in &target_paths {
        let Some(p) = resolve_local_os_path(&cfg, vp)? else {
            return Err(format!("Cannot archive remote path '{vp}'."));
        };
        os_sources.push(p);
    }
    if os_sources.is_empty() {
        return Err("Select at least one local file or folder to compress.".to_owned());
    }
    let ext = format.extension();
    let stem = if os_sources.len() == 1 {
        os_sources[0].file_stem().map_or_else(
            || "archive".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        )
    } else {
        "selection".to_owned()
    };
    let mut out_path = os_dir.join(format!("{stem}.{ext}"));
    if out_path.exists() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        out_path = os_dir.join(format!("archive_{ts}.{ext}"));
    }
    let archive_out = out_path.clone();
    let count = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        drivequilt_archive::create_archive(&archive_out, &os_sources, format, 6, &cancel)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(format!(
        "Created '{}' ({count} file(s)).",
        out_path.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Computes a full `BLAKE3` checksum for a local file via `drivequilt_native_ops::blake3_file`.
pub(crate) async fn compute_local_blake3_hash(
    virtual_path: String,
) -> Result<(String, u64, String), String> {
    let (cfg, _, _) = load_runtime()?;
    let os_path = resolve_local_os_path(&cfg, &virtual_path)?
        .ok_or_else(|| "Checksum computation currently supports local files.".to_owned())?;
    let (len, hex) = tokio::task::spawn_blocking(move || {
        let ctrl = OpControl::new();
        drivequilt_native_ops::blake3_file(&os_path, &ctrl).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok((virtual_path, len, hex))
}

/// Lists recoverable items from the Windows Recycle Bin for the active local drive
/// (falls back to the primary OS drive when opened from Home/Search).
pub(crate) async fn load_local_recycle_bin(
    virtual_path: String,
) -> Result<(String, Vec<RecycleItem>), String> {
    let drive_root = match load_runtime().ok().and_then(|(cfg, _, _)| {
        resolve_local_os_path(&cfg, &virtual_path)
            .ok()
            .flatten()
            .and_then(|p| drive_root_of(&p))
    }) {
        Some(root) => root,
        None => default_recycle_drive_root(),
    };
    let label = drive_root.display().to_string();
    let items = tokio::task::spawn_blocking(move || {
        list_recycle_bin(&drive_root).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok((label, items))
}

fn default_recycle_drive_root() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(sys) = std::env::var_os("SystemDrive") {
            let mut s = sys.to_string_lossy().into_owned();
            if !s.ends_with('\\') {
                s.push('\\');
            }
            return PathBuf::from(s);
        }
        PathBuf::from(r"C:\")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/")
    }
}

/// Restores a recycled item back to its original location without overwriting existing files.
pub(crate) async fn restore_local_recycle_item(item: RecycleItem) -> Result<String, String> {
    let restored =
        tokio::task::spawn_blocking(move || restore_recycle_item(&item).map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())??;
    Ok(format!("Restored '{}'.", restored.display()))
}

/// Permanently deletes a single recycled item via the fast parallel native engine.
pub(crate) async fn delete_local_recycle_item(item: RecycleItem) -> Result<String, String> {
    let name = item.original_path.file_name().map_or_else(
        || item.original_path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    tokio::task::spawn_blocking(move || {
        delete_recycle_item_permanent(&item).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(format!("Permanently deleted '{name}'."))
}

/// Empties all recoverable items in the Recycle Bin for `drive_label`.
pub(crate) async fn empty_local_recycle_bin(drive_label: String) -> Result<String, String> {
    let root = if drive_label.trim().is_empty() {
        default_recycle_drive_root()
    } else {
        PathBuf::from(drive_label.trim())
    };
    let count =
        tokio::task::spawn_blocking(move || empty_recycle_bin(&root).map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())??;
    Ok(format!("Emptied Recycle Bin ({count} item(s) removed)."))
}

/// Reads read-only Windows file owner & ACL summary via vendored `rf_win_ops::security::read`.
pub(crate) fn read_local_security_summary(virtual_path: &str) -> Option<(String, String)> {
    #[cfg(windows)]
    {
        let os_path = resolve_local_os_path_for_watch(virtual_path)?;
        let sec = drivequilt_native_ops::upstream_security::read(&os_path).ok()?;
        let owner = sec.owner.unwrap_or_else(|| "Unknown".to_owned());
        let acl_summary = if sec.null_dacl {
            "Unrestricted (null DACL)".to_owned()
        } else {
            let names: Vec<&str> = sec
                .entries
                .iter()
                .take(3)
                .map(|e| e.name.as_str())
                .collect();
            if sec.entries.len() > 3 {
                format!("{} (+{} more)", names.join(", "), sec.entries.len() - 3)
            } else if names.is_empty() {
                "No explicit ACEs".to_owned()
            } else {
                names.join(", ")
            }
        };
        Some((owner, acl_summary))
    }
    #[cfg(not(windows))]
    {
        let _ = virtual_path;
        None
    }
}

/// Resolves a local OS path synchronously for feeding the continuous Spacedrive `FsWatcher`.
pub(crate) fn resolve_local_os_path_for_watch(virtual_path: &str) -> Option<PathBuf> {
    let (cfg, _, _) = load_runtime().ok()?;
    resolve_local_os_path(&cfg, virtual_path).ok().flatten()
}

fn drive_root_of(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(PathBuf::from(format!("{}:\\", b[0] as char)))
    } else {
        None
    }
}

fn snapshots_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map_or_else(
            || std::env::temp_dir().join("drivequilt_glint_snapshots"),
            |p| p.join("DriveQuilt").join("glint_snapshots"),
        );
    if let Err(err) = std::fs::create_dir_all(&base) {
        tracing::warn!(dir = %base.display(), error = %err, "Failed to create Glint snapshot directory");
    }
    base
}

fn snapshot_file_for_root(root: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    snapshots_dir().join(format!("glint_{hash:016x}.idx"))
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct GrowthHistoryFile {
    #[serde(default)]
    points: Vec<GrowthPoint>,
}

fn growth_history_path() -> PathBuf {
    snapshots_dir().join("growth_history.toml")
}

fn record_growth_point(
    root: &Path,
    total_bytes: u64,
    file_count: u64,
    dir_count: u64,
) -> (Option<i64>, usize) {
    let path = growth_history_path();
    let mut history: Vec<GrowthPoint> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| toml::from_str::<GrowthHistoryFile>(&s).ok())
        .map_or_else(Vec::new, |f| f.points);
    let root_key = root.to_string_lossy().into_owned();
    let prev = history
        .iter()
        .rev()
        .find(|p| p.root == root_key)
        .map(|p| p.total_bytes);
    let delta = prev.map(|p| {
        i64::try_from(total_bytes)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(p).unwrap_or(i64::MAX))
    });
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    history.push(GrowthPoint {
        root: root_key.clone(),
        total_bytes,
        file_count,
        dir_count,
        recorded_at_ms: now_ms,
    });
    if history.len() > 60 {
        let drop_n = history.len() - 60;
        history.drain(..drop_n);
    }
    let root_points = history.iter().filter(|p| p.root == root_key).count();
    if let Ok(encoded) = toml::to_string(&GrowthHistoryFile { points: history })
        && let Err(err) = std::fs::write(&path, encoded)
    {
        tracing::warn!(path = %path.display(), error = %err, "Failed to persist storage growth history");
    }
    (delta, root_points)
}

/// Validates and loads existing persisted Glint snapshots in the background during startup.
/// Corrupt/incompatible files are safely removed. Missing or stale (> 24h) snapshots are
/// flagged without kicking off a heavy recursive disk walk during app launch; users trigger
/// full scans on demand from Analytics or Global Search.
pub(crate) async fn load_startup_glint_snapshots() -> GlintStartupSummary {
    let started = std::time::Instant::now();
    let Ok((cfg, _, _)) = load_runtime() else {
        return GlintStartupSummary {
            loaded_snapshots: 0,
            total_files: 0,
            stale_count: 0,
            corrupt_removed: 0,
            elapsed_ms: 0,
            reconciled_roots: 0,
        };
    };
    let roots: Vec<PathBuf> = cfg
        .local_providers
        .iter()
        .map(|p| {
            let raw = PathBuf::from(&p.root_path);
            std::fs::canonicalize(&raw).unwrap_or(raw)
        })
        .collect();
    tokio::task::spawn_blocking(move || {
        const STALE_MS: i64 = 24 * 60 * 60 * 1000;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let mut loaded = 0usize;
        let mut total_files = 0u64;
        let mut stale = 0usize;
        let mut corrupt_removed = 0usize;

        for root in roots {
            if !root.exists() {
                continue;
            }
            let snap_path = snapshot_file_for_root(&root);
            if !snap_path.exists() {
                stale += 1;
                continue;
            }
            match FileIndex::load_glint_snapshot(&snap_path) {
                Ok((tree, meta)) => {
                    loaded += 1;
                    total_files = total_files.saturating_add(tree.stats().files);
                    let age_ms = now_ms.saturating_sub(meta.saved_at);
                    if meta.saved_at <= 0 || age_ms > STALE_MS {
                        stale += 1;
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        path = %snap_path.display(),
                        error = %err,
                        "Removing corrupt or incompatible Glint snapshot"
                    );
                    if std::fs::remove_file(&snap_path).is_ok() {
                        corrupt_removed += 1;
                    }
                    stale += 1;
                }
            }
        }
        GlintStartupSummary {
            loaded_snapshots: loaded,
            total_files,
            stale_count: stale,
            corrupt_removed,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
            reconciled_roots: 0,
        }
    })
    .await
    .unwrap_or(GlintStartupSummary {
        loaded_snapshots: 0,
        total_files: 0,
        stale_count: 0,
        corrupt_removed: 0,
        elapsed_ms: 0,
        reconciled_roots: 0,
    })
}

/// Runs native NTFS/USN (or graceful native walk fallback) indexing + parallel disk analysis
/// + squarified treemap generation for the specified local path (or first local provider root).
pub(crate) async fn run_native_storage_analysis(
    target_root: Option<PathBuf>,
) -> Result<NativeAnalysisResult, String> {
    let root = if let Some(p) = target_root {
        std::fs::canonicalize(&p).unwrap_or(p)
    } else {
        let (cfg, _, _) = load_runtime()?;
        let first = cfg.local_providers.first().ok_or_else(|| {
            "Connect a local storage folder to run native disk analysis.".to_owned()
        })?;
        let raw = PathBuf::from(&first.root_path);
        std::fs::canonicalize(&raw).unwrap_or(raw)
    };
    let root_for_watch = root.clone();
    let mut result = tokio::task::spawn_blocking(move || {
        let index = FileIndex::build(&root);
        let idx_stats = index.stats();
        let (glint_tree, _) = index.to_glint_tree();
        let glint_tree_files = glint_tree.stats().files;
        let snap_path = snapshot_file_for_root(&root);
        let snapshot_persisted = index.save_glint_snapshot(&snap_path).is_ok();
        let report = analyze_directory(&root, 15, 12);
        let (growth_delta_bytes, growth_points) = record_growth_point(
            &root,
            report.total_bytes,
            report.file_count,
            report.dir_count,
        );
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
            snapshot_persisted,
            growth_delta_bytes,
            growth_points,
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    // Ensure the continuous Spacedrive `FsWatcher` lifecycle is monitoring the scanned root.
    crate::watcher::set_watched_dir(Some(root_for_watch));
    result.watcher_verified = crate::watcher::snapshot().active;
    Ok(result)
}

/// Runs pure-Rust content search across all configured local provider roots (no `rg` needed).
pub(crate) async fn run_local_content_search(query: String) -> Result<Vec<ContentMatch>, String> {
    let (cfg, _, _) = load_runtime()?;
    let roots: Vec<PathBuf> = cfg
        .local_providers
        .iter()
        .map(|p| {
            let raw = PathBuf::from(&p.root_path);
            std::fs::canonicalize(&raw).unwrap_or(raw)
        })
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
