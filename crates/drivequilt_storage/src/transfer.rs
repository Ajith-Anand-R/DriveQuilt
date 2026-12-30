//! Bounded-memory streaming transfer engine with progress, cancellation, and BLAKE3 verification.

use std::path::Path;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use drivequilt_core::{
    Checksum, DriveQuiltError, DriveQuiltResult, EntryKind, OverwritePolicy, ProviderPath,
    TransferOptions, TransferProgress, TransferSummary, VirtualPath,
};
use futures::StreamExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::provider::{BoxByteStream, StorageProvider, StorageWriter};

/// Callback invoked periodically as streaming bytes are transferred.
pub type ProgressCallback = Arc<dyn Fn(TransferProgress) + Send + Sync>;

/// Borrowed endpoint identifying a file inside a registered [`StorageProvider`].
#[derive(Clone, Copy)]
pub struct TransferEndpoint<'a> {
    /// Target storage provider instance.
    pub provider: &'a dyn StorageProvider,
    /// Validated provider-relative path.
    pub path: &'a ProviderPath,
    /// Unified virtual path label used for progress and errors.
    pub label: &'a VirtualPath,
}

/// Copies a file between any two registered storage providers (or within the same provider).
pub async fn copy_between_providers(
    src: TransferEndpoint<'_>,
    dst: TransferEndpoint<'_>,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> DriveQuiltResult<TransferSummary> {
    ensure_not_cancelled(cancel)?;

    let src_meta = src.provider.stat(src.path).await?;
    if src_meta.kind == EntryKind::Directory {
        return Err(DriveQuiltError::IsADirectory {
            path: src.label.to_string(),
        });
    }

    if dst.provider.exists(dst.path).await? {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(DriveQuiltError::AlreadyExists {
                    path: dst.label.to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(skipped_summary(
                    src.label.to_string(),
                    dst.label.to_string(),
                    Some(dst.label.clone()),
                ));
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    let same_provider = src.provider.descriptor().id == dst.provider.descriptor().id;
    if same_provider
        && src.provider.capabilities().copy
        && !options.verify_blake3
        && on_progress.is_none()
    {
        let meta = src
            .provider
            .copy(src.path, dst.path, options.overwrite)
            .await?;
        return Ok(TransferSummary {
            source: src.label.to_string(),
            destination: dst.label.to_string(),
            bytes_transferred: meta.size_bytes.unwrap_or(0),
            skipped: false,
            used_native_copy: true,
            checksum: None,
            destination_virtual_path: Some(dst.label.clone()),
        });
    }

    let chunk_cap = options.clamped_buffer_size();
    let reader = src.provider.read_stream(src.path, None).await?;
    let writer = dst
        .provider
        .open_writer(dst.path, options.overwrite)
        .await?;

    let (transferred, expected_hex) = stream_to_writer(
        reader,
        writer,
        chunk_cap,
        src_meta.size_bytes,
        options.verify_blake3,
        cancel,
        on_progress,
    )
    .await?;

    let checksum = verify_provider_digest(
        dst.provider,
        dst.path,
        dst.label.as_str(),
        expected_hex,
        chunk_cap,
        cancel,
    )
    .await?;

    Ok(TransferSummary {
        source: src.label.to_string(),
        destination: dst.label.to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: Some(dst.label.clone()),
    })
}

/// Streams a local OS file into a registered storage provider with bounded memory.
pub async fn upload_local_file(
    local_src: &Path,
    dst: TransferEndpoint<'_>,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> DriveQuiltResult<TransferSummary> {
    ensure_not_cancelled(cancel)?;

    let file_meta = tokio::fs::metadata(local_src)
        .await
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => DriveQuiltError::NotFound {
                path: local_src.display().to_string(),
            },
            std::io::ErrorKind::PermissionDenied => DriveQuiltError::PermissionDenied {
                path: local_src.display().to_string(),
            },
            _ => DriveQuiltError::io("upload stat source", &err),
        })?;
    if file_meta.is_dir() {
        return Err(DriveQuiltError::IsADirectory {
            path: local_src.display().to_string(),
        });
    }

    if dst.provider.exists(dst.path).await? {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(DriveQuiltError::AlreadyExists {
                    path: dst.label.to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(skipped_summary(
                    local_src.display().to_string(),
                    dst.label.to_string(),
                    Some(dst.label.clone()),
                ));
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    let chunk_cap = options.clamped_buffer_size();
    let total_bytes = Some(file_meta.len());
    let mut file = tokio::fs::File::open(local_src)
        .await
        .map_err(|err| DriveQuiltError::io("open upload source", &err))?;
    let mut writer = dst
        .provider
        .open_writer(dst.path, options.overwrite)
        .await?;

    let mut hasher = options.verify_blake3.then(blake3::Hasher::new);
    let mut buf = vec![0u8; chunk_cap];
    let mut transferred: u64 = 0;

    loop {
        if cancel.is_cancelled() {
            let _ = writer.abort().await;
            return Err(DriveQuiltError::TransferCancelled {
                bytes_transferred: transferred,
            });
        }
        let n = match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => {
                let _ = writer.abort().await;
                return Err(DriveQuiltError::TransferInterrupted {
                    bytes_transferred: transferred,
                    reason: err.to_string(),
                });
            }
        };
        let chunk = Bytes::copy_from_slice(&buf[..n]);
        if let Some(h) = &mut hasher {
            h.update(&chunk);
        }
        if let Err(err) = writer.write_chunk(chunk).await {
            let _ = writer.abort().await;
            return Err(err);
        }
        transferred = transferred
            .checked_add(n as u64)
            .ok_or_else(|| DriveQuiltError::Internal("byte counter overflow".to_owned()))?;
        emit_progress(on_progress, transferred, total_bytes);
    }

    let _ = writer.finish().await?;
    let expected_hex = hasher.map(|h| h.finalize().to_hex().to_string());
    let checksum = verify_provider_digest(
        dst.provider,
        dst.path,
        dst.label.as_str(),
        expected_hex,
        chunk_cap,
        cancel,
    )
    .await?;

    Ok(TransferSummary {
        source: local_src.display().to_string(),
        destination: dst.label.to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: Some(dst.label.clone()),
    })
}

/// Streams a file from a registered storage provider to a local OS path using an atomic `.part` file.
pub async fn download_to_local_file(
    src: TransferEndpoint<'_>,
    local_dst: &Path,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> DriveQuiltResult<TransferSummary> {
    ensure_not_cancelled(cancel)?;

    let src_meta = src.provider.stat(src.path).await?;
    if src_meta.kind == EntryKind::Directory {
        return Err(DriveQuiltError::IsADirectory {
            path: src.label.to_string(),
        });
    }

    let destination_exists = match tokio::fs::symlink_metadata(local_dst).await {
        Ok(_) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(DriveQuiltError::io("stat download target", &err)),
    };
    if destination_exists {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(DriveQuiltError::AlreadyExists {
                    path: local_dst.display().to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(skipped_summary(
                    src.label.to_string(),
                    local_dst.display().to_string(),
                    None,
                ));
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    if let Some(parent) = local_dst.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| DriveQuiltError::io("create download parent dir", &err))?;
    }

    let part_path = local_dst.with_file_name(format!(
        "{}.drivequilt-part-{}",
        local_dst
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download"),
        uuid::Uuid::now_v7()
    ));

    let chunk_cap = options.clamped_buffer_size();
    let reader = src.provider.read_stream(src.path, None).await?;
    let (transferred, expected_hex) = stream_to_local_stage(
        reader,
        &part_path,
        chunk_cap,
        src_meta.size_bytes,
        options.verify_blake3,
        cancel,
        on_progress,
    )
    .await?;

    let checksum = if let Some(expected) = expected_hex {
        let actual = hash_local_file(&part_path, chunk_cap).await?;
        if actual != expected {
            tokio::fs::remove_file(&part_path)
                .await
                .map_err(|err| DriveQuiltError::io("clean up invalid download stage", &err))?;
            return Err(DriveQuiltError::IntegrityMismatch {
                path: local_dst.display().to_string(),
                expected,
                actual,
            });
        }
        Some(Checksum::blake3(expected))
    } else {
        None
    };

    // A no-overwrite hard link commits the sibling stage without replacing a
    // target created after the earlier existence check. Rename is used only
    // when the caller explicitly requested overwrite.
    let commit = if options.overwrite == OverwritePolicy::Overwrite {
        tokio::fs::rename(&part_path, local_dst).await
    } else {
        tokio::fs::hard_link(&part_path, local_dst).await
    };
    if let Err(err) = commit {
        if let Err(cleanup_err) = tokio::fs::remove_file(&part_path).await {
            return Err(DriveQuiltError::Io {
                context: "commit and clean up staging download file".to_owned(),
                message: format!("commit failed: {err}; cleanup failed: {cleanup_err}"),
            });
        }
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            return match options.overwrite {
                OverwritePolicy::Fail => Err(DriveQuiltError::AlreadyExists {
                    path: local_dst.display().to_string(),
                }),
                OverwritePolicy::Skip => Ok(skipped_summary(
                    src.label.to_string(),
                    local_dst.display().to_string(),
                    None,
                )),
                OverwritePolicy::Overwrite => {
                    Err(DriveQuiltError::io("commit staging download file", &err))
                }
            };
        }
        return Err(DriveQuiltError::io("commit staging download file", &err));
    }
    if options.overwrite != OverwritePolicy::Overwrite {
        tokio::fs::remove_file(&part_path)
            .await
            .map_err(|err| DriveQuiltError::io("clean up committed download stage", &err))?;
    }

    Ok(TransferSummary {
        source: src.label.to_string(),
        destination: local_dst.display().to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: None,
    })
}

async fn stream_to_writer(
    mut reader: BoxByteStream,
    mut writer: Box<dyn StorageWriter>,
    chunk_cap: usize,
    total_bytes: Option<u64>,
    verify_blake3: bool,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> DriveQuiltResult<(u64, Option<String>)> {
    let mut hasher = verify_blake3.then(blake3::Hasher::new);
    let mut transferred: u64 = 0;
    let mut pending = BytesMut::with_capacity(chunk_cap);

    while let Some(next_item) = tokio::select! {
        () = cancel.cancelled() => {
            let _ = writer.abort().await;
            return Err(DriveQuiltError::TransferCancelled { bytes_transferred: transferred });
        }
        item = reader.next() => item,
    } {
        let chunk = match next_item {
            Ok(c) => c,
            Err(err) => {
                let _ = writer.abort().await;
                return Err(DriveQuiltError::TransferInterrupted {
                    bytes_transferred: transferred,
                    reason: err.to_string(),
                });
            }
        };
        if chunk.is_empty() {
            continue;
        }
        if let Some(h) = &mut hasher {
            h.update(&chunk);
        }
        transferred = transferred
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| DriveQuiltError::Internal("byte counter overflow".to_owned()))?;
        pending.extend_from_slice(&chunk);
        if pending.len() >= chunk_cap {
            if let Err(err) = writer.write_chunk(pending.split().freeze()).await {
                let _ = writer.abort().await;
                return Err(err);
            }
            emit_progress(on_progress, transferred, total_bytes);
        }
    }

    if !pending.is_empty()
        && let Err(err) = writer.write_chunk(pending.freeze()).await
    {
        let _ = writer.abort().await;
        return Err(err);
    }

    let _ = writer.finish().await?;
    emit_progress(on_progress, transferred, total_bytes);
    Ok((
        transferred,
        hasher.map(|h| h.finalize().to_hex().to_string()),
    ))
}

async fn stream_to_local_stage(
    mut reader: BoxByteStream,
    part_path: &Path,
    chunk_cap: usize,
    total_bytes: Option<u64>,
    verify_blake3: bool,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> DriveQuiltResult<(u64, Option<String>)> {
    let mut out = tokio::fs::File::create(part_path)
        .await
        .map_err(|err| DriveQuiltError::io("create staging download file", &err))?;
    let mut hasher = verify_blake3.then(blake3::Hasher::new);
    let mut transferred: u64 = 0;
    let mut buf = BytesMut::with_capacity(chunk_cap);

    while let Some(item) = tokio::select! {
        () = cancel.cancelled() => {
            drop(out);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(DriveQuiltError::TransferCancelled { bytes_transferred: transferred });
        }
        next = reader.next() => next,
    } {
        let chunk = match item {
            Ok(c) => c,
            Err(err) => {
                drop(out);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err(DriveQuiltError::TransferInterrupted {
                    bytes_transferred: transferred,
                    reason: err.to_string(),
                });
            }
        };
        if let Some(h) = &mut hasher {
            h.update(&chunk);
        }
        buf.extend_from_slice(&chunk);
        transferred = transferred
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| DriveQuiltError::Internal("byte counter overflow".to_owned()))?;
        if buf.len() >= chunk_cap {
            if let Err(err) = out.write_all(&buf).await {
                drop(out);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err(DriveQuiltError::io("write staging download file", &err));
            }
            buf.clear();
            emit_progress(on_progress, transferred, total_bytes);
        }
    }

    if !buf.is_empty()
        && let Err(err) = out.write_all(&buf).await
    {
        drop(out);
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DriveQuiltError::io("write final download chunk", &err));
    }
    if let Err(err) = out.flush().await {
        drop(out);
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DriveQuiltError::io("flush staging download file", &err));
    }
    if let Err(err) = out.sync_all().await {
        drop(out);
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DriveQuiltError::io("sync staging download file", &err));
    }
    emit_progress(on_progress, transferred, total_bytes);
    Ok((
        transferred,
        hasher.map(|h| h.finalize().to_hex().to_string()),
    ))
}

async fn verify_provider_digest(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    label: &str,
    expected_hex: Option<String>,
    chunk_cap: usize,
    cancel: &CancellationToken,
) -> DriveQuiltResult<Option<Checksum>> {
    let Some(expected) = expected_hex else {
        return Ok(None);
    };
    let actual = hash_provider_file(provider, path, chunk_cap, cancel).await?;
    if actual != expected {
        return Err(DriveQuiltError::IntegrityMismatch {
            path: label.to_owned(),
            expected,
            actual,
        });
    }
    Ok(Some(Checksum::blake3(expected)))
}

fn ensure_not_cancelled(cancel: &CancellationToken) -> DriveQuiltResult<()> {
    if cancel.is_cancelled() {
        Err(DriveQuiltError::TransferCancelled {
            bytes_transferred: 0,
        })
    } else {
        Ok(())
    }
}

fn emit_progress(cb: Option<&ProgressCallback>, bytes_transferred: u64, total_bytes: Option<u64>) {
    if let Some(f) = cb {
        f(TransferProgress {
            bytes_transferred,
            total_bytes,
        });
    }
}

const fn skipped_summary(
    source: String,
    destination: String,
    destination_virtual_path: Option<VirtualPath>,
) -> TransferSummary {
    TransferSummary {
        source,
        destination,
        bytes_transferred: 0,
        skipped: true,
        used_native_copy: false,
        checksum: None,
        destination_virtual_path,
    }
}

/// Computes the streaming `BLAKE3` hex digest of a file stored on `provider`.
pub async fn hash_provider_file(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    _chunk_size: usize,
    cancel: &CancellationToken,
) -> DriveQuiltResult<String> {
    let mut reader = provider.read_stream(path, None).await?;
    let mut hasher = blake3::Hasher::new();
    let mut seen: u64 = 0;

    while let Some(item) = tokio::select! {
        () = cancel.cancelled() => {
            return Err(DriveQuiltError::TransferCancelled { bytes_transferred: seen });
        }
        next = reader.next() => next,
    } {
        let chunk = item?;
        hasher.update(&chunk);
        seen = seen.saturating_add(chunk.len() as u64);
    }

    Ok(hasher.finalize().to_hex().to_string())
}

/// Computes the streaming `BLAKE3` hex digest of a local OS file.
pub async fn hash_local_file(path: &Path, chunk_size: usize) -> DriveQuiltResult<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|err| DriveQuiltError::io("open file for blake3 hash", &err))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; chunk_size.max(4096)];

    loop {
        let n = file
            .read(&mut buf)
            .await
            .map_err(|err| DriveQuiltError::io("read file for blake3 hash", &err))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}
