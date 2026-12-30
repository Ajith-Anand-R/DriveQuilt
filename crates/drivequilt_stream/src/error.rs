//! Error types for the loopback media streaming server.

use std::net::SocketAddr;

use thiserror::Error;

/// Errors returned by [`crate::StreamServer`] and [`crate::StreamServerHandle`].
#[derive(Debug, Error)]
pub enum StreamError {
    /// Refused to bind to a non-loopback network address.
    #[error("refusing to bind streaming server to non-loopback address {addr}")]
    NonLoopbackAddress {
        /// Rejected bind address.
        addr: SocketAddr,
    },

    /// Failed to bind the loopback TCP listener.
    #[error("failed to bind streaming server on {addr}: {reason}")]
    BindFailed {
        /// Target bind address.
        addr: SocketAddr,
        /// Sanitized underlying I/O error message.
        reason: String,
    },

    /// Failed to inspect the bound listener address.
    #[error("failed to read bound listener address: {0}")]
    LocalAddrFailed(String),

    /// Background server task terminated unexpectedly or panicked.
    #[error("streaming server task failed: {0}")]
    ServerTaskFailed(String),
}
