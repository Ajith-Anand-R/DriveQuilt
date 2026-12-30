//! Loopback-only (`127.0.0.1` / `[::1]`), token-authenticated HTTP byte-range
//! streaming server backed by `StorageProvider` for `DriveQuilt` (Phase 8).

pub mod error;
mod mime;
pub mod range;
pub mod server;
pub mod token;

pub use error::StreamError;
pub use range::{
    RangeOutcome, format_content_range, format_unsatisfiable_content_range, parse_range_header,
};
pub use server::{StreamServer, StreamServerConfig, StreamServerHandle, validate_loopback};
pub use token::{SESSION_TOKEN_BYTES, SESSION_TOKEN_HEX_LEN, SessionToken};
