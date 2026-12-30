//! Storage abstraction, Apache `OpenDAL` adapters, Google Drive & `WebDAV` providers,
//! network reliability policy, provider registry, streaming transfers, and TOML config.

pub mod config;
pub mod gdrive;
pub mod local;
pub mod memory;
pub mod network;
pub mod opendal_adapter;
pub mod provider;
pub mod registry;
pub mod transfer;
pub mod webdav;

pub use config::{
    CONFIG_SCHEMA_VERSION, DEFAULT_DELETE_GUARD_PCT, DriveQuiltConfig, DropboxProviderConfig,
    FtpProviderConfig, GdriveAccountConfig, HttpProviderConfig, LocalProviderConfig,
    OneDriveProviderConfig, PoolConfig, PoolMemberConfig, S3CompatFlavor, S3ProviderConfig,
    SftpProviderConfig, SyncPairConfig, SyncPairMode, WebdavAccountConfig, default_config_path,
};
pub use gdrive::{
    GOOGLE_DRIVE_API_BASE, GOOGLE_DRIVE_UPLOAD_BASE, GoogleAccountIdentity, GoogleDriveConfig,
    GoogleDriveProvider,
};
pub use local::LocalFsProvider;
pub use memory::MemoryProvider;
pub use network::{
    FailureClass, NetworkPolicy, classify_http_status, execute_with_retry, parse_retry_after,
};
pub use provider::{BoxByteStream, StorageProvider, StorageWriter};
pub use registry::StorageRegistry;
pub use transfer::{
    ProgressCallback, TransferEndpoint, copy_between_providers, download_to_local_file,
    hash_local_file, hash_provider_file, upload_local_file,
};
pub use webdav::{WebDavConfig, WebDavProvider};
