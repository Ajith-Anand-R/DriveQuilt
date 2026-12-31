//! Async bridge for reviewed, non-overwriting copy placement through the durable queue.

use drivequilt_core::VirtualPath;
use drivequilt_metadata::MetadataDb;
use drivequilt_transfer::{CopyPlacementPreview, enqueue_copy_placement, preview_copy_placement};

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

async fn finish<T>(db: MetadataDb, result: Result<T, String>) -> Result<T, String> {
    match (result, db.close().await) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(format!("Could not close copy-placement journal: {error}")),
        (Err(error), Err(close)) => Err(format!(
            "{error}; closing copy-placement journal also failed: {close}"
        )),
    }
}
