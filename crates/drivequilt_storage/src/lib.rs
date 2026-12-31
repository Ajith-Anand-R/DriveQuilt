//! Storage abstraction, Apache `OpenDAL` adapters, Google Drive, `WebDAV`, S3-compatible,
//! `OneDrive`, Dropbox, `SFTP`, read-only `HTTP`, and `FTP` providers, network reliability
//! policy, provider registry, streaming transfers, and TOML config.

pub mod config;
pub mod dropbox;
pub mod ftp;
pub mod gdrive;
pub mod http_ro;
pub mod loader;
pub mod local;
pub mod memory;
pub mod network;
pub mod onedrive;
pub mod opendal_adapter;
pub mod provider;
pub mod rclone;
pub mod registry;
pub mod s3_compat;
pub mod sftp;
pub mod transfer;
pub mod webdav;

pub use config::{
    CONFIG_SCHEMA_VERSION, DEFAULT_DELETE_GUARD_PCT, DriveQuiltConfig, DropboxProviderConfig,
    FtpProviderConfig, GdriveAccountConfig, HttpProviderConfig, LocalProviderConfig,
    OneDriveProviderConfig, PoolConfig, PoolMemberConfig, RcloneProviderConfig, S3CompatFlavor,
    S3ProviderConfig, SftpProviderConfig, SyncPairConfig, SyncPairMode, WebdavAccountConfig,
    default_config_path,
};
pub use dropbox::{DropboxAuth, DropboxConfig, DropboxProvider};
pub use ftp::{FTP_PLAINTEXT_WARNING, FtpConfig, FtpProvider};
pub use gdrive::{
    GOOGLE_DRIVE_API_BASE, GOOGLE_DRIVE_UPLOAD_BASE, GoogleAccountIdentity, GoogleDriveConfig,
    GoogleDriveProvider,
};
pub use http_ro::{HttpAuth, HttpReadOnlyConfig, HttpReadOnlyProvider};
pub use loader::{UnavailableProvider, load_configured_registry};
pub use local::LocalFsProvider;
pub use memory::MemoryProvider;
pub use network::{
    FailureClass, NetworkPolicy, classify_http_status, execute_with_retry, parse_retry_after,
};
pub use onedrive::{OneDriveAuth, OneDriveConfig, OneDriveProvider};
pub use provider::{BoxByteStream, StorageProvider, StorageWriter};
pub use rclone::{
    PINNED_RCLONE_VERSION, RcloneAvailability, RcloneBackendOption, RcloneBackendProvider,
    RcloneCheckOptions, RcloneCheckReport, RcloneDaemon, RcloneFsInfo, RcloneInfo, RcloneJobStatus,
    RcloneListItem, RcloneProviderConfigRuntime, RcloneStorageProvider, RcloneSyncOptions,
    RcloneTransferStats, SharedRcloneDaemon, detect_rclone, find_rclone_binary,
};
pub use registry::StorageRegistry;
pub use s3_compat::{S3CompatConfig, S3CompatProvider, flavor_to_provider_kind};
pub use sftp::{SftpConfig, SftpHostKeyPolicy, SftpProvider};
pub use transfer::{
    ProgressCallback, TransferEndpoint, copy_between_providers, copy_between_providers_checked,
    download_to_local_file, hash_local_file, hash_provider_file, upload_local_file,
};
pub use webdav::{WebDavConfig, WebDavProvider};
