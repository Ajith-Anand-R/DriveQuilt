//! Bounded-memory streaming transfer engine with progress, cancellation, and BLAKE3 verification.

use std::path::Path;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use nexus_core::{
    Checksum, EntryKind, NexusError, NexusResult, OverwritePolicy, ProviderPath, TransferOptions,
    TransferProgress, TransferSummary, VirtualPath,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::provider::StorageProvider;

/// Callback invoked periodically as streaming bytes are transferred.
pub type ProgressCallback = Arc<dyn Fn(TransferProgress) + Send + Sync>;

/// Copies a file between any two registered storage providers (or within the same provider).
///
/// Guarantees:
/// - Bounded memory usage controlled by `options.buffer_size`.
/// - Zero-byte files handled safely.
/// - Conflict policy (`Fail` / `Skip` / `Overwrite`) enforced before modifying destination.
/// - Incomplete destination uploads are aborted via [`crate::StorageWriter::abort`] on error or cancellation.
/// - Optional end-to-end `BLAKE3` verification re-reads destination stream when `verify_blake3` is `true`.
pub async fn copy_between_providers(
    src_provider: &dyn StorageProvider,
    src_path: &ProviderPath,
    src_label: &VirtualPath,
    dst_provider: &dyn StorageProvider,
    dst_path: &ProviderPath,
    dst_label: &VirtualPath,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> NexusResult<TransferSummary> {
    if cancel.is_cancelled() {
        return Err(NexusError::TransferCancelled {
            bytes_transferred: 0,
        });
    }

    let src_meta = src_provider.stat(src_path).await?;
    if src_meta.kind == EntryKind::Directory {
        return Err(NexusError::IsADirectory {
            path: src_label.to_string(),
        });
    }

    // Check existing destination according to explicit overwrite policy.
    if dst_provider.exists(dst_path).await? {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(NexusError::AlreadyExists {
                    path: dst_label.to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(TransferSummary {
                    source: src_label.to_string(),
                    destination: dst_label.to_string(),
                    bytes_transferred: 0,
                    skipped: true,
                    used_native_copy: false,
                    checksum: None,
                    destination_virtual_path: Some(dst_label.clone()),
                });
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    // Fast path: same provider native copy when caller does not request streaming progress/hash.
    let same_provider = src_provider.descriptor().id == dst_provider.descriptor().id;
    if same_provider
        && src_provider.capabilities().copy
        && !options.verify_blake3
        && on_progress.is_none()
    {
        let meta = src_provider
            .copy(src_path, dst_path, options.overwrite)
            .await?;
        return Ok(TransferSummary {
            source: src_label.to_string(),
            destination: dst_label.to_string(),
            bytes_transferred: meta.size_bytes.unwrap_or(0),
            skipped: false,
            used_native_copy: true,
            checksum: None,
            destination_virtual_path: Some(dst_label.clone()),
        });
    }

    let chunk_cap = options.clamped_buffer_size();
    let total_bytes = src_meta.size_bytes;
    let mut reader = src_provider.read_stream(src_path, None).await?;
    let mut writer = dst_provider
        .open_writer(dst_path, options.overwrite)
        .await?;

    let mut hasher = options.verify_blake3.then(blake3::Hasher::new);
    let mut transferred: u64 = 0;
    let mut pending = BytesMut::with_capacity(chunk_cap);

    while let Some(next_item) = tokio::select! {
        () = cancel.cancelled() => {
            let _ = writer.abort().await;
            return Err(NexusError::TransferCancelled { bytes_transferred: transferred });
        }
        item = reader.next() => item,
    } {
        let chunk = match next_item {
            Ok(c) => c,
            Err(err) => {
                let _ = writer.abort().await;
                return Err(NexusError::TransferInterrupted {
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
            .ok_or_else(|| NexusError::Internal("byte counter overflow".to_owned()))?;

        pending.extend_from_slice(&chunk);
        if pending.len() >= chunk_cap {
            let to_write = pending.split().freeze();
            if let Err(err) = writer.write_chunk(to_write).await {
                let _ = writer.abort().await;
                return Err(err);
            }
            if let Some(cb) = on_progress {
                cb(TransferProgress {
                    bytes_transferred: transferred,
                    total_bytes,
                });
            }
        }
    }

    if !pending.is_empty() {
        let tail = pending.freeze();
        if let Err(err) = writer.write_chunk(tail).await {
            let _ = writer.abort().await;
            return Err(err);
        }
    }

    let _dst_meta = writer.finish().await?;

    if let Some(cb) = on_progress {
        cb(TransferProgress {
            bytes_transferred: transferred,
            total_bytes,
        });
    }

    let checksum = if let Some(h) = hasher {
        let expected_hex = h.finalize().to_hex().to_string();
        let actual_hex = hash_provider_file(dst_provider, dst_path, chunk_cap, cancel).await?;
        if actual_hex != expected_hex {
            return Err(NexusError::IntegrityMismatch {
                path: dst_label.to_string(),
                expected: expected_hex,
                actual: actual_hex,
            });
        }
        Some(Checksum::blake3(expected_hex))
    } else {
        None
    };

    Ok(TransferSummary {
        source: src_label.to_string(),
        destination: dst_label.to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: Some(dst_label.clone()),
    })
}

/// Streams a local OS file into a registered storage provider with bounded memory.
pub async fn upload_local_file(
    local_src: &Path,
    dst_provider: &dyn StorageProvider,
    dst_path: &ProviderPath,
    dst_label: &VirtualPath,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> NexusResult<TransferSummary> {
    if cancel.is_cancelled() {
        return Err(NexusError::TransferCancelled {
            bytes_transferred: 0,
        });
    }

    let file_meta = tokio::fs::metadata(local_src)
        .await
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => NexusError::NotFound {
                path: local_src.display().to_string(),
            },
            std::io::ErrorKind::PermissionDenied => NexusError::PermissionDenied {
                path: local_src.display().to_string(),
            },
            _ => NexusError::io("upload stat source", &err),
        })?;
    if file_meta.is_dir() {
        return Err(NexusError::IsADirectory {
            path: local_src.display().to_string(),
        });
    }

    if dst_provider.exists(dst_path).await? {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(NexusError::AlreadyExists {
                    path: dst_label.to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(TransferSummary {
                    source: local_src.display().to_string(),
                    destination: dst_label.to_string(),
                    bytes_transferred: 0,
                    skipped: true,
                    used_native_copy: false,
                    checksum: None,
                    destination_virtual_path: Some(dst_label.clone()),
                });
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    let chunk_cap = options.clamped_buffer_size();
    let total_bytes = Some(file_meta.len());
    let mut file = tokio::fs::File::open(local_src)
        .await
        .map_err(|err| NexusError::io("open upload source", &err))?;
    let mut writer = dst_provider
        .open_writer(dst_path, options.overwrite)
        .await?;

    let mut hasher = options.verify_blake3.then(blake3::Hasher::new);
    let mut buf = vec![0u8; chunk_cap];
    let mut transferred: u64 = 0;

    loop {
        if cancel.is_cancelled() {
            let _ = writer.abort().await;
            return Err(NexusError::TransferCancelled {
                bytes_transferred: transferred,
            });
        }
        let n = match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => {
                let _ = writer.abort().await;
                return Err(NexusError::TransferInterrupted {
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
            .ok_or_else(|| NexusError::Internal("byte counter overflow".to_owned()))?;
        if let Some(cb) = on_progress {
            cb(TransferProgress {
                bytes_transferred: transferred,
                total_bytes,
            });
        }
    }

    let _ = writer.finish().await?;

    let checksum = if let Some(h) = hasher {
        let expected_hex = h.finalize().to_hex().to_string();
        let actual_hex = hash_provider_file(dst_provider, dst_path, chunk_cap, cancel).await?;
        if actual_hex != expected_hex {
            return Err(NexusError::IntegrityMismatch {
                path: dst_label.to_string(),
                expected: expected_hex,
                actual: actual_hex,
            });
        }
        Some(Checksum::blake3(expected_hex))
    } else {
        None
    };

    Ok(TransferSummary {
        source: local_src.display().to_string(),
        destination: dst_label.to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: Some(dst_label.clone()),
    })
}

/// Streams a file from a registered storage provider to a local OS path using an atomic `.part` file.
pub async fn download_to_local_file(
    src_provider: &dyn StorageProvider,
    src_path: &ProviderPath,
    src_label: &VirtualPath,
    local_dst: &Path,
    options: &TransferOptions,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> NexusResult<TransferSummary> {
    if cancel.is_cancelled() {
        return Err(NexusError::TransferCancelled {
            bytes_transferred: 0,
        });
    }

    let src_meta = src_provider.stat(src_path).await?;
    if src_meta.kind == EntryKind::Directory {
        return Err(NexusError::IsADirectory {
            path: src_label.to_string(),
        });
    }

    if tokio::fs::symlink_metadata(local_dst).await.is_ok() {
        match options.overwrite {
            OverwritePolicy::Fail => {
                return Err(NexusError::AlreadyExists {
                    path: local_dst.display().to_string(),
                });
            }
            OverwritePolicy::Skip => {
                return Ok(TransferSummary {
                    source: src_label.to_string(),
                    destination: local_dst.display().to_string(),
                    bytes_transferred: 0,
                    skipped: true,
                    used_native_copy: false,
                    checksum: None,
                    destination_virtual_path: None,
                });
            }
            OverwritePolicy::Overwrite => {}
        }
    }

    if let Some(parent) = local_dst.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| NexusError::io("create download parent dir", &err))?;
    }

    let part_name = format!(
        "{}.nexus-part-{}",
        local_dst
            .file_name()
            .map_or("download", |n| n.to_str().unwrap_or("download")),
        uuid::Uuid::now_v7()
    );
    let part_path = local_dst.with_file_name(part_name);

    let chunk_cap = options.clamped_buffer_size();
    let total_bytes = src_meta.size_bytes;
    let mut reader = src_provider.read_stream(src_path, None).await?;
    let mut out = tokio::fs::File::create(&part_path)
        .await
        .map_err(|err| NexusError::io("create staging download file", &err))?;

    let mut hasher = options.verify_blake3.then(blake3::Hasher::new);
    let mut transferred: u64 = 0;
    let mut buf = BytesMut::with_capacity(chunk_cap);

    while let Some(item) = tokio::select! {
        () = cancel.cancelled() => {
            drop(out);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(NexusError::TransferCancelled { bytes_transferred: transferred });
        }
        next = reader.next() => next,
    } {
        let chunk = match item {
            Ok(c) => c,
            Err(err) => {
                drop(out);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(NexusError::TransferInterrupted {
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
            .ok_or_else(|| NexusError::Internal("byte counter overflow".to_owned()))?;
        if buf.len() >= chunk_cap {
            if let Err(err) = out.write_all(&buf).await {
                drop(out);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(NexusError::io("write staging download file", &err));
            }
            buf.clear();
            if let Some(cb) = on_progress {
                cb(TransferProgress {
                    bytes_transferred: transferred,
                    total_bytes,
                });
            }
        }
    }

    if !buf.is_empty()
        && let Err(err) = out.write_all(&buf).await
    {
        drop(out);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(NexusError::io("write final download chunk", &err));
    }

    if let Err(err) = out.flush().await {
        drop(out);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(NexusError::io("flush staging download file", &err));
    }
    if let Err(err) = out.sync_all().await {
        drop(out);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(NexusError::io("sync staging download file", &err));
    }
    drop(out);

    let checksum = if let Some(h) = hasher {
        let expected_hex = h.finalize().to_hex().to_string();
        let actual_hex = hash_local_file(&part_path, chunk_cap).await?;
        if actual_hex != expected_hex {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(NexusError::IntegrityMismatch {
                path: local_dst.display().to_string(),
                expected: expected_hex,
                actual: actual_hex,
            });
        }
        Some(Checksum::blake3(expected_hex))
    } else {
        None
    };

    if options.overwrite == OverwritePolicy::Overwrite
        && tokio::fs::symlink_metadata(local_dst).await.is_ok()
    {
        tokio::fs::remove_file(local_dst)
            .await
            .map_err(|err| NexusError::io("replace existing download target", &err))?;
    }
    tokio::fs::rename(&part_path, local_dst)
        .await
        .map_err(|err| NexusError::io("commit staging download file", &err))?;

    if let Some(cb) = on_progress {
        cb(TransferProgress {
            bytes_transferred: transferred,
            total_bytes,
        });
    }

    Ok(TransferSummary {
        source: src_label.to_string(),
        destination: local_dst.display().to_string(),
        bytes_transferred: transferred,
        skipped: false,
        used_native_copy: false,
        checksum,
        destination_virtual_path: None,
    })
}

/// Computes the streaming `BLAKE3` hex digest of a file stored on `provider`.
pub async fn hash_provider_file(
    provider: &dyn StorageProvider,
    path: &ProviderPath,
    chunk_size: usize,
    cancel: &CancellationToken,
) -> NexusResult<String> {
    let mut reader = provider.read_stream(path, None).await?;
    let mut hasher = blake3::Hasher::new();
    let _ = chunk_size;
    let mut seen: u64 = 0;

    while let Some(item) = tokio::select! {
        () = cancel.cancelled() => {
            return Err(NexusError::TransferCancelled { bytes_transferred: seen });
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
pub async fn hash_local_file(path: &Path, chunk_size: usize) -> NexusResult<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|err| NexusError::io("open file for blake3 hash", &err))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; chunk_size.max(4096)];

    loop {
        let n = file
            .read(&mut buf)
            .await
            .map_err(|err| NexusError::io("read file for blake3 hash", &err))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}
