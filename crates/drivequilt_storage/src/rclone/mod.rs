//! Supervised, loopback-only, zero-plaintext-config `rclone` integration.
//!
//! Architecture invariants:
//! - Pure Rust (`unsafe_code = "forbid"`): communicates with a supervised `rclone rcd`
//!   subprocess over authenticated loopback HTTP (`127.0.0.1:<ephemeral_port>`).
//! - **Zero plaintext config files on disk**: passes `--config NUL` (Windows) or
//!   `--config /dev/null` (Unix) so `rclone` operates strictly in memory. Secrets are
//!   injected at runtime from `drivequilt_auth::CredentialStore` (OS keyring).
//! - **Mandatory per-session auth**: generates CSPRNG Basic Auth credentials on every
//!   daemon launch (never `--rc-no-auth`).
//! - **Proxy bypass**: loopback RC client always sets `.no_proxy()`.
//! - **Clean lifecycle**: shuts down via `core/quit` and reaps/kills the child on drop.

pub mod discovery;
pub mod provider;
pub mod rc;

pub use discovery::{
    PINNED_RCLONE_VERSION, RcloneAvailability, RcloneInfo, detect_rclone, find_rclone_binary,
};
pub use provider::{RcloneProviderConfigRuntime, RcloneStorageProvider, SharedRcloneDaemon};
pub use rc::{
    RcloneBackendOption, RcloneBackendProvider, RcloneCheckOptions, RcloneCheckReport,
    RcloneDaemon, RcloneFsInfo, RcloneJobStatus, RcloneListItem, RcloneSyncOptions,
    RcloneTransferStats, null_config_path, sanitize_remote_name,
};
