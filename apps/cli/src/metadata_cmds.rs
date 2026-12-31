//! Phase 3 CLI handlers: `index`, `search`, and `stats` backed by `SQLite` WAL + FTS5.

use std::io::Write;
use std::path::{Path, PathBuf};

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, ProviderPath, VirtualPath};
use drivequilt_metadata::{
    IndexMode, IndexOptions, IndexRunSummary, MetadataDb, default_db_path, index_provider,
};
use drivequilt_search::{DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, SearchEngine};
use tokio_util::sync::CancellationToken;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;

/// Cached copy lookup, with full-file verification only when explicitly requested.
pub(crate) async fn cmd_copies(
    config_path: &Path,
    db_override: Option<&Path>,
    path: Option<&str>,
    entry_id: Option<i64>,
    verify: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, false)?;
    let result = async {
        let id = if let Some(id) = entry_id { id } else {
            let vp = VirtualPath::parse(path.ok_or_else(|| DriveQuiltError::InvalidConfig {
                reason: "Provide an indexed file path or --entry-id.".to_owned(),
            })?)?;
            let (account, relative) = vp.resolve()?.ok_or_else(|| DriveQuiltError::InvalidConfig {
                reason: "Select an indexed file, rather than the storage namespace root.".to_owned(),
            })?;
            db.indexed_file_at(account.to_string(), format!("/{}", relative.as_str().trim_matches('/')))
                .await?.entry.id
        };
        if verify {
            let file = db.lookup_file_copies(id, 1).await?.selected;
            let (_, registry, _) = load_ctx(config_path)?;
            let provider = registry.get(&drivequilt_core::ProviderId::new(file.account_label)?)?;
            let cancel = CancellationToken::new();
            let operation = drivequilt_metadata::verify_indexed_file(&db, provider.as_ref(), id, &cancel);
            tokio::pin!(operation);
            tokio::select! {
                result = &mut operation => result.map_err(DriveQuiltError::from),
                signal = tokio::signal::ctrl_c() => {
                    cancel.cancel();
                    signal.map_err(|error| DriveQuiltError::Internal(format!("could not monitor cancellation: {error}")))?;
                    operation.await.map_err(DriveQuiltError::from)
                }
            }
        } else {
            db.lookup_file_copies(id, 50).await.map_err(DriveQuiltError::from)
        }
    }.await;
    let closed = db.close().await;
    let report = match (result, closed) {
        (Ok(report), Ok(())) => report,
        (Err(error), Ok(())) => return Err(error),
        (Ok(_), Err(error)) => return Err(error.into()),
        (Err(error), Err(close)) => {
            return Err(DriveQuiltError::Internal(format!(
                "{error}; closing file index also failed: {close}"
            )));
        }
    };
    if json {
        return write_json(&report);
    }
    let mut output = std::io::stdout().lock();
    writeln!(
        output,
        "Previously verified other locations: {}{}",
        report.known_copies.len(),
        if report.has_more_known { "+" } else { "" }
    )
    .map_err(|error| DriveQuiltError::Internal(format!("could not write copy results: {error}")))?;
    for copy in &report.known_copies {
        writeln!(
            output,
            "  /{}{} [{}; verified at {}]",
            copy.account_label,
            copy.logical_path,
            copy.health_state,
            copy.verified_at
                .map_or_else(|| "unknown".to_owned(), |time| time.to_string())
        )
        .map_err(|error| {
            DriveQuiltError::Internal(format!("could not write copy results: {error}"))
        })?;
    }
    writeln!(output, "Same-size candidates (unverified): {}{}. Cached locations may be aliases; reverify before changes.",
        report.candidates.len(), if report.has_more_candidates { "+" } else { "" })
        .map_err(|error| DriveQuiltError::Internal(format!("could not write copy results: {error}")))?;
    for candidate in &report.candidates {
        writeln!(
            output,
            "  #{} /{}{} [{}; unverified same size]",
            candidate.entry_id,
            candidate.account_label,
            candidate.logical_path,
            candidate.health_state
        )
        .map_err(|error| {
            DriveQuiltError::Internal(format!("could not write copy results: {error}"))
        })?;
    }
    if !report.candidates.is_empty() {
        writeln!(
            output,
            "To verify a candidate: copies --entry-id <id> --verify (reads the whole file)."
        )
        .map_err(|error| {
            DriveQuiltError::Internal(format!("could not write copy results: {error}"))
        })?;
    }
    Ok(())
}

fn resolve_db_path(override_path: Option<&Path>) -> DriveQuiltResult<PathBuf> {
    if let Some(p) = override_path {
        return Ok(p.to_path_buf());
    }
    default_db_path().map_err(DriveQuiltError::from)
}

pub(crate) fn open_db(
    override_path: Option<&Path>,
    verify_integrity: bool,
) -> DriveQuiltResult<MetadataDb> {
    let db_path = resolve_db_path(override_path)?;
    if verify_integrity {
        let report = MetadataDb::open_with_recovery(&db_path).map_err(DriveQuiltError::from)?;
        if let Some(quarantined) = report.quarantined_path {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "warning: corrupt metadata DB quarantined to '{}' and rebuilt cleanly",
                quarantined.display()
            );
        }
        return Ok(report.db);
    }
    match MetadataDb::open(&db_path, false) {
        Ok(db) => Ok(db),
        Err(_) => open_db(override_path, true),
    }
}

/// Indexes one provider/path or all registered providers into the local `SQLite` metadata DB.
pub(crate) async fn cmd_index(
    config_path: &Path,
    db_override: Option<&Path>,
    virtual_path: Option<&str>,
    mode: IndexMode,
    batch_size: usize,
    no_prune: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let (_cfg, registry, unavailable) = load_ctx(config_path)?;
    let db = open_db(db_override, true)?;
    let cancel = CancellationToken::new();
    let opts = IndexOptions {
        mode,
        batch_size,
        prune_stale: !no_prune,
    };

    let mut summaries: Vec<IndexRunSummary> = Vec::new();
    if let Some(raw_vp) = virtual_path {
        let vp = VirtualPath::parse(raw_vp)?;
        if vp.is_root() {
            for desc in registry.descriptors()? {
                let provider = registry.get(&desc.id)?;
                let s = index_provider(
                    &db,
                    provider.as_ref(),
                    &ProviderPath::root(),
                    &opts,
                    &cancel,
                )
                .await
                .map_err(DriveQuiltError::from)?;
                summaries.push(s);
            }
        } else {
            let (provider, rel_path) = registry.resolve(&vp)?;
            let s = index_provider(&db, provider.as_ref(), &rel_path, &opts, &cancel)
                .await
                .map_err(DriveQuiltError::from)?;
            summaries.push(s);
        }
    } else {
        for desc in registry.descriptors()? {
            let provider = registry.get(&desc.id)?;
            let s = index_provider(
                &db,
                provider.as_ref(),
                &ProviderPath::root(),
                &opts,
                &cancel,
            )
            .await
            .map_err(DriveQuiltError::from)?;
            summaries.push(s);
        }
    }

    db.checkpoint_truncate()
        .await
        .map_err(DriveQuiltError::from)?;

    if json {
        write_json(&serde_json::json!({
            "db_path": db.path().display().to_string(),
            "runs": summaries,
            "skipped_unavailable": unavailable.len(),
        }))
    } else if summaries.is_empty() {
        write_stdout("No online providers available to index.");
        Ok(())
    } else {
        for s in summaries {
            write_stdout(&format!(
                "Indexed '{}' ({}): {} seen, {} written, {} pruned, {} bytes in {} ms",
                s.account_label,
                s.mode.as_str(),
                s.entries_seen,
                s.entries_written,
                s.entries_pruned,
                s.bytes_scanned,
                s.elapsed_ms
            ));
        }
        if !unavailable.is_empty() {
            write_stdout(&format!(
                "Note: {} unavailable provider(s) skipped (offline metadata preserved).",
                unavailable.len()
            ));
        }
        Ok(())
    }
}

/// Runs a global `SQLite` FTS5 search query across all indexed providers (works offline).
pub(crate) async fn cmd_search(
    db_override: Option<&Path>,
    query: &str,
    limit: usize,
    offset: usize,
    json: bool,
) -> DriveQuiltResult<()> {
    let db = open_db(db_override, false)?;
    let engine = SearchEngine::new(db);
    let page = engine
        .search(query, limit.clamp(1, MAX_PAGE_SIZE), offset)
        .await
        .map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;

    if json {
        write_json(&page)
    } else if page.hits.is_empty() {
        write_stdout(&format!(
            "No matches for '{query}' (searched in {:.2} ms).",
            elapsed_ms(page.elapsed_us)
        ));
        Ok(())
    } else {
        for h in &page.hits {
            let offline_tag = if h.is_offline { " [offline]" } else { "" };
            let size = h
                .size_bytes
                .map_or_else(|| "-".to_owned(), |s| s.to_string());
            write_stdout(&format!(
                "{:<11} {:>12}  {}{}",
                h.entry_kind, size, h.virtual_path, offline_tag
            ));
        }
        write_stdout(&format!(
            "--- {} hit(s) in {:.2} ms (limit={} offset={} has_more={}) ---",
            page.hits.len(),
            elapsed_ms(page.elapsed_us),
            page.limit,
            page.offset,
            page.has_more
        ));
        Ok(())
    }
}

/// Displays metadata DB statistics, duplicate-size candidate counts, and disk usage.
pub(crate) async fn cmd_stats(db_override: Option<&Path>, json: bool) -> DriveQuiltResult<()> {
    let db = open_db(db_override, true)?;
    let stats = db.stats().await.map_err(DriveQuiltError::from)?;
    if json {
        write_json(&serde_json::json!({
            "db_path": db.path().display().to_string(),
            "stats": stats,
        }))
    } else {
        write_stdout(&format!("Metadata DB:      {}", db.path().display()));
        write_stdout(&format!("Schema version:   {}", stats.schema_version));
        write_stdout(&format!(
            "Accounts:         {} ({} offline/unavailable)",
            stats.account_count, stats.offline_account_count
        ));
        write_stdout(&format!(
            "Entries:          {} ({} files, {} dirs, {} virtual docs, {} trashed)",
            stats.total_entries,
            stats.file_count,
            stats.dir_count,
            stats.virtual_doc_count,
            stats.trashed_count
        ));
        write_stdout(&format!(
            "Indexed bytes:    {} bytes",
            stats.total_indexed_bytes
        ));
        write_stdout(&format!(
            "Dup size groups:  {} (zero-network candidates)",
            stats.duplicate_size_groups
        ));
        write_stdout(&format!(
            "DB disk usage:    {} bytes (db={} wal={} shm={})",
            stats.disk_usage.total_bytes(),
            stats.disk_usage.db_bytes,
            stats.disk_usage.wal_bytes,
            stats.disk_usage.shm_bytes
        ));
        Ok(())
    }
}

#[allow(clippy::cast_precision_loss)]
fn elapsed_ms(elapsed_us: u64) -> f64 {
    (elapsed_us as f64) / 1000.0
}

pub(crate) const fn default_search_limit() -> usize {
    DEFAULT_PAGE_SIZE
}
