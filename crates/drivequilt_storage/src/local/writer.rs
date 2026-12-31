//! Local no-replace commit: `OpenDAL` staging followed by atomic hard-link creation.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use bytes::Bytes;
use drivequilt_core::{DriveQuiltError, DriveQuiltResult, EntryMetadata, ProviderPath};

use super::LocalFsProvider;
use crate::opendal_adapter::OpenDalWriter;
use crate::{StorageProvider, StorageWriter};

pub(super) struct NoReplaceWriter {
    inner: OpenDalWriter,
    provider: LocalFsProvider,
    path: ProviderPath,
    stage: PathBuf,
}

impl NoReplaceWriter {
    pub(super) const fn new(
        inner: OpenDalWriter,
        provider: LocalFsProvider,
        path: ProviderPath,
        stage: PathBuf,
    ) -> Self {
        Self {
            inner,
            provider,
            path,
            stage,
        }
    }
}

#[async_trait]
impl StorageWriter for NoReplaceWriter {
    async fn write_chunk(&mut self, chunk: Bytes) -> DriveQuiltResult<()> {
        self.inner.write_chunk(chunk).await
    }

    async fn finish(self: Box<Self>) -> DriveQuiltResult<EntryMetadata> {
        let Self {
            inner,
            provider,
            path,
            stage,
        } = *self;
        if let Err(error) = Box::new(inner).finish().await {
            return finish_cleanup(Err(error), &stage, "closing local staging writer").await;
        }
        let commit = async {
            provider.check_staging_dir()?;
            let destination = provider.resolve_and_guard(&path)?;
            tokio::fs::hard_link(&stage, destination)
                .await
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        DriveQuiltError::AlreadyExists {
                            path: path.to_string(),
                        }
                    } else {
                        DriveQuiltError::io("commit local no-replace copy", &error)
                    }
                })
        }
        .await;
        finish_cleanup(commit, &stage, "local no-replace commit").await?;
        provider.stat(&path).await
    }

    async fn abort(self: Box<Self>) -> DriveQuiltResult<()> {
        let Self { inner, stage, .. } = *self;
        finish_cleanup(
            Box::new(inner).abort().await,
            &stage,
            "aborting local writer",
        )
        .await
    }
}

async fn finish_cleanup<T>(
    result: DriveQuiltResult<T>,
    stage: &Path,
    operation: &str,
) -> DriveQuiltResult<T> {
    let cleanup = match tokio::fs::remove_file(stage).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(DriveQuiltError::io(
            "clean local no-replace staging file",
            &error,
        )),
    };
    match (result, cleanup) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(DriveQuiltError::Internal(format!(
            "{operation} succeeded but staging cleanup failed: {error}"
        ))),
        (Err(primary), Err(cleanup)) => Err(DriveQuiltError::Internal(format!(
            "{primary}; staging cleanup also failed: {cleanup}"
        ))),
    }
}
