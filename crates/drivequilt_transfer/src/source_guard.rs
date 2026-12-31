//! Fresh source checks before legacy move removal.

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata};
use drivequilt_storage::{StorageProvider, hash_provider_file};
use tokio_util::sync::CancellationToken;

/// Re-read source contents and compare metadata on both sides of the read.
/// This narrows concurrent-edit exposure; it is not an atomic conditional delete.
pub(crate) async fn revalidate_move_source(
    provider: &dyn StorageProvider,
    original: &EntryMetadata,
    expected_hash: &str,
    buffer_size: usize,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    check_cancel(cancel)?;
    let before = provider.stat(&original.path).await?;
    ensure_same_source(original, &before)?;
    let actual = hash_provider_file(provider, &original.path, buffer_size, cancel).await?;
    if actual != expected_hash {
        return Err(DriveQuiltError::IntegrityMismatch {
            path: original.path.to_string(),
            expected: "source contents unchanged since verified copy".to_owned(),
            actual: "source changed; source and destination retained".to_owned(),
        });
    }
    let after = provider.stat(&original.path).await?;
    ensure_same_source(original, &after)?;
    check_cancel(cancel)
}

fn check_cancel(cancel: &CancellationToken) -> DriveQuiltResult<()> {
    if cancel.is_cancelled() {
        return Err(DriveQuiltError::TransferCancelled {
            bytes_transferred: 0,
        });
    }
    Ok(())
}

fn ensure_same_source(original: &EntryMetadata, current: &EntryMetadata) -> DriveQuiltResult<()> {
    if original.kind != EntryKind::File
        || current.kind != original.kind
        || current.path != original.path
        || current.size_bytes != original.size_bytes
        || current.modified_at != original.modified_at
        || current.file_id != original.file_id
        || current.etag != original.etag
    {
        return Err(DriveQuiltError::IntegrityMismatch {
            path: original.path.to_string(),
            expected: "original source identity and version".to_owned(),
            actual: "source metadata changed; source and destination retained".to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use drivequilt_core::{FileId, ProviderPath};

    #[test]
    fn source_metadata_guard_rejects_changed_identity_version_kind_and_size() {
        let original = EntryMetadata {
            name: "source".to_owned(),
            path: ProviderPath::parse("source").expect("path"),
            kind: EntryKind::File,
            size_bytes: Some(14),
            modified_at: None,
            content_type: None,
            etag: Some("version-1".to_owned()),
            checksum: None,
            file_id: Some(FileId::new("file-1").expect("id")),
            dir_id: None,
        };
        assert!(ensure_same_source(&original, &original).is_ok());
        for field in ["id", "etag", "kind", "size", "path", "missing-version"] {
            let mut changed = original.clone();
            match field {
                "id" => changed.file_id = Some(FileId::new("file-2").expect("id")),
                "etag" => changed.etag = Some("version-2".to_owned()),
                "kind" => changed.kind = EntryKind::Symlink,
                "size" => changed.size_bytes = Some(15),
                "path" => changed.path = ProviderPath::parse("other").expect("path"),
                "missing-version" => changed.etag = None,
                _ => unreachable!(),
            }
            assert!(
                matches!(
                    ensure_same_source(&original, &changed),
                    Err(DriveQuiltError::IntegrityMismatch { .. })
                ),
                "{field}"
            );
        }
    }
}
