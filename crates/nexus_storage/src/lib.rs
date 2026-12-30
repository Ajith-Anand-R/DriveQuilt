//! Storage abstraction, Apache `OpenDAL` adapters, provider registry,
//! streaming transfer foundation, and TOML configuration for Alpha Nexus.

pub mod config;
pub mod local;
pub mod memory;
pub mod opendal_adapter;
pub mod provider;
pub mod registry;
pub mod transfer;

pub use config::{CONFIG_SCHEMA_VERSION, LocalProviderConfig, NexusConfig, default_config_path};
pub use local::LocalFsProvider;
pub use memory::MemoryProvider;
pub use provider::{BoxByteStream, StorageProvider, StorageWriter};
pub use registry::StorageRegistry;
pub use transfer::{
    ProgressCallback, TransferEndpoint, copy_between_providers, download_to_local_file,
    hash_local_file, hash_provider_file, upload_local_file,
};
