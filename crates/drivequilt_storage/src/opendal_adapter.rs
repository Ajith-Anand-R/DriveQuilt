//! Shared Apache `OpenDAL` conversion helpers (capabilities, metadata, errors).

use std::ops::Range;

use bytes::Bytes;
use drivequilt_core::{
    Checksum, ChecksumAlgorithm, DriveQuiltError, DriveQuiltResult, EntryKind, EntryMetadata,
    ProviderCapabilities, ProviderPath,
};
use futures::StreamExt;
use opendal::{Capability, ErrorKind, Metadata, Operator};
use time::OffsetDateTime;

use crate::provider::{BoxByteStream, StorageWriter};

/// Maps an `OpenDAL` [`Capability`] snapshot into [`ProviderCapabilities`].
#[must_use]
pub fn map_capabilities(cap: &Capability, range_read: bool) -> ProviderCapabilities {
    ProviderCapabilities {
        read: cap.read(),
        write: cap.write(),
        create_no_replace: false,
        list: cap.list(),
        stat: cap.stat(),
        create_dir: cap.create_dir(),
        delete: cap.delete(),
        copy: cap.copy(),
        rename: cap.rename(),
        range_read,
        resumable_upload: false,
        multipart_upload: cap.write_can_multi(),
        server_side_copy: false,
        file_versioning: cap.stat_with_version(),
        trash_recovery: false,
        change_notifications: false,
        auth_refresh: false,
        quota_reporting: false,
        stable_file_ids: false,
    }
}

/// Maps an `OpenDAL` error into a structured [`DriveQuiltError`].
#[must_use]
pub fn map_error(provider: &str, path: &str, err: &opendal::Error) -> DriveQuiltError {
    match err.kind() {
        ErrorKind::NotFound => DriveQuiltError::NotFound {
            path: path.to_owned(),
        },
        ErrorKind::PermissionDenied => DriveQuiltError::PermissionDenied {
            path: path.to_owned(),
        },
        ErrorKind::IsADirectory => DriveQuiltError::IsADirectory {
            path: path.to_owned(),
        },
        ErrorKind::NotADirectory => DriveQuiltError::NotADirectory {
            path: path.to_owned(),
        },
        ErrorKind::AlreadyExists | ErrorKind::ConditionNotMatch => DriveQuiltError::AlreadyExists {
            path: path.to_owned(),
        },
        ErrorKind::Unsupported => DriveQuiltError::UnsupportedOperation {
            provider: provider.to_owned(),
            operation: err.to_string(),
        },
        ErrorKind::RangeNotSatisfied => DriveQuiltError::InvalidRange {
            path: path.to_owned(),
            reason: err.to_string(),
        },
        ErrorKind::RateLimited => DriveQuiltError::ProviderUnavailable {
            provider: provider.to_owned(),
            reason: format!("rate limited: {err}"),
        },
        ErrorKind::ChecksumMismatch => DriveQuiltError::IntegrityMismatch {
            path: path.to_owned(),
            expected: "provider-expected".to_owned(),
            actual: err.to_string(),
        },
        _ => DriveQuiltError::Io {
            context: format!("{provider}:{path}"),
            message: err.to_string(),
        },
    }
}

/// Maps `OpenDAL` [`Metadata`] into [`EntryMetadata`].
#[must_use]
pub fn map_metadata(path: &ProviderPath, meta: &Metadata) -> EntryMetadata {
    let kind = if meta.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let size_bytes = if meta.is_file() {
        Some(meta.content_length())
    } else {
        None
    };
    let modified_at = meta.last_modified().and_then(|ts| {
        OffsetDateTime::from_unix_timestamp_nanos(ts.into_inner().as_nanosecond()).ok()
    });
    let checksum = meta
        .content_md5()
        .map(|md5| Checksum::new(ChecksumAlgorithm::Md5, md5));
    let name = path
        .file_name()
        .map_or_else(|| "/".to_owned(), ToOwned::to_owned);

    EntryMetadata {
        name,
        path: path.clone(),
        kind,
        size_bytes,
        modified_at,
        content_type: meta.content_type().map(ToOwned::to_owned),
        etag: meta.etag().map(ToOwned::to_owned),
        checksum,
        file_id: None,
        dir_id: None,
    }
}

/// Opens a streaming reader over an `OpenDAL` operator with optional `[start..end)` range.
pub async fn opendal_read_stream(
    op: &Operator,
    provider_id: &str,
    path: &ProviderPath,
    range: Option<Range<u64>>,
) -> DriveQuiltResult<BoxByteStream> {
    let key = path.as_str();
    let reader = op
        .reader(key)
        .await
        .map_err(|e| map_error(provider_id, key, &e))?;

    let stream = match range {
        Some(r) => reader.into_stream(r).await,
        None => reader.into_stream(..).await,
    }
    .map_err(|e| map_error(provider_id, key, &e))?;

    let pid = provider_id.to_owned();
    let path_owned = key.to_owned();
    let mapped = stream.map(move |item| {
        item.map(|b| b.to_bytes())
            .map_err(|e| map_error(&pid, &path_owned, &e))
    });
    Ok(Box::pin(mapped))
}

/// Reads an exact `[start..end)` byte range via `OpenDAL`.
pub async fn opendal_read_range(
    op: &Operator,
    provider_id: &str,
    path: &ProviderPath,
    range: Range<u64>,
) -> DriveQuiltResult<Bytes> {
    if range.start > range.end {
        return Err(DriveQuiltError::InvalidRange {
            path: path.to_string(),
            reason: format!("start ({}) exceeds end ({})", range.start, range.end),
        });
    }
    let key = path.as_str();
    let reader = op
        .reader(key)
        .await
        .map_err(|e| map_error(provider_id, key, &e))?;
    let buf = reader
        .read(range)
        .await
        .map_err(|e| map_error(provider_id, key, &e))?;
    Ok(buf.to_bytes())
}

/// Generic `OpenDAL` streaming writer wrapper.
pub struct OpenDalWriter {
    pub(crate) writer: opendal::Writer,
    pub(crate) provider_id: String,
    pub(crate) path: ProviderPath,
}

#[async_trait::async_trait]
impl StorageWriter for OpenDalWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        self.writer
            .write(chunk)
            .await
            .map_err(|e| map_error(&self.provider_id, self.path.as_str(), &e))
    }

    async fn finish(mut self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        let meta = match self.writer.close().await {
            Ok(meta) => meta,
            Err(error) => {
                let primary = map_error(&self.provider_id, self.path.as_str(), &error);
                if let Err(cleanup) = self.writer.abort().await {
                    return Err(DriveQuiltError::Io {
                        context: format!(
                            "{}:{}: commit and upload cleanup failed",
                            self.provider_id, self.path
                        ),
                        message: format!(
                            "{primary}; cleanup: {}",
                            map_error(&self.provider_id, self.path.as_str(), &cleanup)
                        ),
                    });
                }
                return Err(primary);
            }
        };
        Ok(map_metadata(&self.path, &meta))
    }

    async fn abort(mut self: Box<Self>) -> DriveQuiltResult<()> {
        self.writer
            .abort()
            .await
            .map_err(|e| map_error(&self.provider_id, self.path.as_str(), &e))
    }
}
