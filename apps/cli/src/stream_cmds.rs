//! Loopback-only, token-authenticated media streaming CLI handler backed by `drivequilt_stream`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use drivequilt_core::{DriveQuiltError, DriveQuiltResult, VirtualPath};
use drivequilt_stream::StreamServer;
use serde::Serialize;

use crate::cloud_cmds::{write_json, write_stdout};
use crate::load_ctx;

#[derive(Serialize)]
struct StreamSessionInfo {
    virtual_path: String,
    bind_addr: String,
    stream_url: String,
    range_seek_supported: bool,
    opened_external_player: bool,
}

/// Starts a loopback-only HTTP byte-range streaming session for `virtual_path`.
///
/// Bound strictly to `127.0.0.1:0` with an ephemeral per-session token.
/// Shuts down cleanly on `Ctrl+C` or after `timeout_secs` (if specified).
pub(crate) async fn cmd_stream(
    config_path: &Path,
    raw_vp: &str,
    open_player: bool,
    timeout_secs: Option<u64>,
    json: bool,
) -> DriveQuiltResult<()> {
    let vp = VirtualPath::parse(raw_vp)?;
    let (_cfg, registry, _unavail) = load_ctx(config_path)?;
    let (provider, rel) = registry.resolve(&vp)?;
    let _meta = provider.stat(&rel).await?;
    let seek_ok = provider.capabilities().range_read;

    let handle = StreamServer::start_loopback(Arc::new(registry))
        .await
        .map_err(|e| DriveQuiltError::Internal(e.to_string()))?;

    let url_with_token = handle.stream_url_with_token(&vp);
    let opened = if open_player {
        open::that_detached(url_with_token.as_str()).is_ok()
    } else {
        false
    };

    let info = StreamSessionInfo {
        virtual_path: vp.to_string(),
        bind_addr: handle.addr().to_string(),
        stream_url: handle.stream_url(&vp),
        range_seek_supported: seek_ok,
        opened_external_player: opened,
    };
    if json {
        write_json(&info)?;
    } else {
        write_stdout(&format!(
            "Streaming {} on {} (range seek: {}, player opened: {}). Press Ctrl+C to stop.",
            info.virtual_path,
            info.bind_addr,
            info.range_seek_supported,
            info.opened_external_player
        ));
    }

    if let Some(secs) = timeout_secs {
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(secs)) => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    } else {
        let _ = tokio::signal::ctrl_c().await;
    }

    handle
        .shutdown()
        .await
        .map_err(|e| DriveQuiltError::Internal(e.to_string()))?;
    Ok(())
}
