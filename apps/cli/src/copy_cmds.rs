//! Review copy placement and explicitly queue content-bound non-overwriting jobs.

use std::io::Write;
use std::path::Path;

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, VirtualPath};
use drivequilt_metadata::MetadataDb;
use drivequilt_transfer::{enqueue_copy_placement, preview_copy_placement};

pub(crate) async fn cmd_manage_copies(
    config_path: &Path,
    db_path: Option<&Path>,
    path: Option<&str>,
    entry_id: Option<i64>,
    destinations: &[String],
    apply: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let (_, registry, _) = crate::load_ctx(config_path)?;
    let db = crate::metadata_cmds::open_db(db_path, false)?;
    let result = async {
        let id = resolve_source(&db, path, entry_id).await?;
        let targets = destinations
            .iter()
            .map(VirtualPath::parse)
            .collect::<DriveQuiltResult<Vec<_>>>()?;
        let preview = preview_copy_placement(&db, &registry, id, targets).await?;
        let jobs = if apply {
            enqueue_copy_placement(&db, &registry, &preview).await?
        } else {
            Vec::new()
        };
        Ok::<_, DriveQuiltError>((preview, jobs))
    }
    .await;
    let (preview, jobs) = match (result, db.close().await) {
        (Ok(result), Ok(())) => result,
        (Err(error), Ok(())) => return Err(error),
        (Ok(_), Err(error)) => return Err(error.into()),
        (Err(error), Err(close)) => {
            return Err(DriveQuiltError::Internal(format!(
                "{error}; closing copy journal also failed: {close}"
            )));
        }
    };
    if json {
        return crate::cloud_cmds::write_json(
            &serde_json::json!({ "preview": preview, "queued_jobs": jobs }),
        );
    }
    let mut output = std::io::stdout().lock();
    let render = (|| -> std::io::Result<()> {
        writeln!(
            output,
            "Source: {} ({} bytes)",
            preview.source, preview.size_bytes
        )?;
        writeln!(
            output,
            "Transfer size: {} bytes; space reclaimed: 0 (existing copies retained)",
            preview.transfer_bytes
        )?;
        for note in &preview.source_notes {
            writeln!(output, "Source: {note}")?;
        }
        for target in &preview.destinations {
            writeln!(
                output,
                "{}: {:?}, available={}, pending={} bytes",
                target.destination,
                target.state,
                target
                    .available_bytes
                    .map_or_else(|| "unknown".to_owned(), |bytes| bytes.to_string()),
                target.pending_bytes
            )?;
            for note in &target.notes {
                writeln!(output, "  {note}")?;
            }
        }
        if jobs.is_empty() {
            writeln!(
                output,
                "Preview only; no files changed and no jobs queued. Use --apply to recheck and queue the complete plan."
            )?;
        } else {
            for job in &jobs {
                writeln!(output, "Queued copy job {} -> {}", job.id, job.dst_locator)?;
            }
            writeln!(output, "Start queued copies with: drivequilt transfer run")?;
        }
        Ok(())
    })();
    render.map_err(|error| {
        DriveQuiltError::Internal(format!("could not write copy preview: {error}"))
    })
}

async fn resolve_source(
    db: &MetadataDb,
    path: Option<&str>,
    entry_id: Option<i64>,
) -> DriveQuiltResult<i64> {
    if let Some(id) = entry_id {
        return Ok(id);
    }
    let virtual_path = VirtualPath::parse(path.ok_or_else(|| DriveQuiltError::InvalidConfig {
        reason: "Select an indexed file path or --entry-id.".to_owned(),
    })?)?;
    let (account, relative) =
        virtual_path
            .resolve()?
            .ok_or_else(|| DriveQuiltError::InvalidConfig {
                reason: "Select a file rather than the storage namespace root.".to_owned(),
            })?;
    Ok(db
        .indexed_file_at(account.to_string(), format!("/{}", relative.as_str()))
        .await?
        .entry
        .id)
}
