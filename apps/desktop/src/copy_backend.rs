//! Async bridge for reviewed, non-overwriting copy placement, verified duplicate
//! management, backup protection, safe redundant removal, and upload duplicate checks.

use std::path::PathBuf;

use drivequilt_core::VirtualPath;
use drivequilt_metadata::{MetadataDb, VerifiedDuplicateSummary};
use drivequilt_transfer::{
    CopyPlacementPreview, RemovedCopyReport, UploadDuplicateCheck, check_local_upload_duplicates,
    enqueue_copy_placement, preview_copy_placement, remove_redundant_copy as exec_remove_redundant,
};
use tokio_util::sync::CancellationToken;

use crate::backend::{load_runtime, open_metadata_db};

pub(crate) async fn preview(
    source_entry_id: i64,
    destination: String,
) -> Result<CopyPlacementPreview, String> {
    let target = VirtualPath::parse(destination).map_err(|error| error.to_string())?;
    let (db, registry) = tokio::task::spawn_blocking(|| {
        let (_, registry, _) = load_runtime()?;
        Ok::<_, String>((open_metadata_db(false)?, registry))
    })
    .await
    .map_err(|error| error.to_string())??;
    let result = preview_copy_placement(&db, &registry, source_entry_id, vec![target])
        .await
        .map_err(|error| error.to_string());
    finish(db, result).await
}

pub(crate) async fn queue(preview: &CopyPlacementPreview) -> Result<usize, String> {
    let (db, registry) = tokio::task::spawn_blocking(|| {
        let (_, registry, _) = load_runtime()?;
        Ok::<_, String>((open_metadata_db(false)?, registry))
    })
    .await
    .map_err(|error| error.to_string())??;
    let result = enqueue_copy_placement(&db, &registry, preview)
        .await
        .map(|jobs| jobs.len())
        .map_err(|error| error.to_string());
    finish(db, result).await
}

pub(crate) async fn load_duplicate_groups(
    limit: usize,
    offset: usize,
) -> Result<VerifiedDuplicateSummary, String> {
    let db = tokio::task::spawn_blocking(|| open_metadata_db(false))
        .await
        .map_err(|error| error.to_string())??;
    let result = db
        .list_verified_duplicate_groups(limit, offset)
        .await
        .map_err(|error| error.to_string());
    finish(db, result).await
}

pub(crate) async fn set_copy_protected(
    entry_id: i64,
    protected: bool,
    note: Option<String>,
) -> Result<String, String> {
    let db = tokio::task::spawn_blocking(|| open_metadata_db(false))
        .await
        .map_err(|error| error.to_string())??;
    let result = db
        .set_copy_protected(entry_id, protected, note)
        .await
        .map(|()| {
            if protected {
                "Copy protected as a backup.".to_owned()
            } else {
                "Backup protection removed from copy.".to_owned()
            }
        })
        .map_err(|error| error.to_string());
    finish(db, result).await
}

pub(crate) async fn remove_redundant_copy(entry_id: i64) -> Result<RemovedCopyReport, String> {
    let (db, registry) = tokio::task::spawn_blocking(|| {
        let (_, registry, _) = load_runtime()?;
        Ok::<_, String>((open_metadata_db(false)?, registry))
    })
    .await
    .map_err(|error| error.to_string())??;
    let cancel = CancellationToken::new();
    let result = exec_remove_redundant(&db, &registry, entry_id, &cancel)
        .await
        .map_err(|error| error.to_string());
    finish(db, result).await
}

pub(crate) async fn check_upload_duplicates(
    local_path: PathBuf,
    dst_virtual_path: String,
) -> Result<UploadDuplicateCheck, String> {
    let dst = VirtualPath::parse(&dst_virtual_path).map_err(|error| error.to_string())?;
    let Some((account_id, _)) = dst.resolve().map_err(|error| error.to_string())? else {
        return Err("Select a storage provider folder before uploading.".to_owned());
    };
    let account_label = account_id.to_string();
    let db = tokio::task::spawn_blocking(|| open_metadata_db(false))
        .await
        .map_err(|error| error.to_string())??;
    let result = check_local_upload_duplicates(&db, &local_path, &account_label)
        .await
        .map_err(|error| error.to_string());
    finish(db, result).await
}

async fn finish<T>(db: MetadataDb, result: Result<T, String>) -> Result<T, String> {
    match (result, db.close().await) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(format!("Could not close copy-placement journal: {error}")),
        (Err(error), Err(close)) => Err(format!(
            "{error}; closing copy-placement journal also failed: {close}"
        )),
    }
}
