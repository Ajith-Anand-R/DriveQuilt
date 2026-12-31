//! Secret-free TOML configuration store (`schema_version = 4`, reads `v1`–`v4` seamlessly).
//!
//! Stores **only** non-secret provider metadata and opaque credential vault references.
//! Passwords, OAuth client secrets, access keys, access tokens, and refresh tokens NEVER appear here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use drivequilt_auth::{CredentialId, GoogleDriveScope};
use drivequilt_core::{
    AccountId, DriveQuiltError, DriveQuiltResult, FailureDomain, PoolMode, ProviderId,
};
use serde::{Deserialize, Serialize};

/// Current configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 4;

/// Default deletion safety guard percentage for backup/sync pairs.
pub const DEFAULT_DELETE_GUARD_PCT: u8 = 20;

/// Root configuration document stored as TOML (contains **zero** credentials).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriveQuiltConfig {
    /// Configuration schema version (`1`, `2`, or `3` supported on load).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Registered local filesystem providers.
    #[serde(default)]
    pub local_providers: Vec<LocalProviderConfig>,
    /// Registered Google Drive provider accounts (tokens stored in OS keyring).
    #[serde(default)]
    pub gdrive_providers: Vec<GdriveAccountConfig>,
    /// Registered `WebDAV` / Alpha Cloud provider accounts (passwords stored in OS keyring).
    #[serde(default)]
    pub webdav_providers: Vec<WebdavAccountConfig>,
    /// Registered S3 / Cloudflare R2 / Backblaze B2 accounts (keys stored in OS keyring).
    #[serde(default)]
    pub s3_providers: Vec<S3ProviderConfig>,
    /// Registered Microsoft `OneDrive` accounts (tokens stored in OS keyring).
    #[serde(default)]
    pub onedrive_providers: Vec<OneDriveProviderConfig>,
    /// Registered Dropbox accounts (tokens stored in OS keyring).
    #[serde(default)]
    pub dropbox_providers: Vec<DropboxProviderConfig>,
    /// Registered SFTP servers (passwords/passphrases stored in OS keyring).
    #[serde(default)]
    pub sftp_providers: Vec<SftpProviderConfig>,
    /// Registered read-only HTTP(S) endpoints (optional auth token in OS keyring).
    #[serde(default)]
    pub http_providers: Vec<HttpProviderConfig>,
    /// Registered FTP servers (explicit plaintext opt-in required; password in OS keyring).
    #[serde(default)]
    pub ftp_providers: Vec<FtpProviderConfig>,
    /// Registered `rclone`-backed cloud providers (70+ backends; secrets stored strictly in OS keyring).
    #[serde(default)]
    pub rclone_providers: Vec<RcloneProviderConfig>,
    /// Configured intelligent storage pools and Protection Mode groups.
    #[serde(default)]
    pub pools: Vec<PoolConfig>,
    /// Configured backup and bidirectional sync pairs.
    #[serde(default)]
    pub sync_pairs: Vec<SyncPairConfig>,
}

const fn default_schema_version() -> u32 {
    CONFIG_SCHEMA_VERSION
}

impl Default for DriveQuiltConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            local_providers: Vec::new(),
            gdrive_providers: Vec::new(),
            webdav_providers: Vec::new(),
            s3_providers: Vec::new(),
            onedrive_providers: Vec::new(),
            dropbox_providers: Vec::new(),
            sftp_providers: Vec::new(),
            http_providers: Vec::new(),
            ftp_providers: Vec::new(),
            rclone_providers: Vec::new(),
            pools: Vec::new(),
            sync_pairs: Vec::new(),
        }
    }
}

/// Configuration entry for a local filesystem provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalProviderConfig {
    /// Stable slug identifier (e.g., `documents`, `backup`).
    pub id: ProviderId,
    /// Human-readable display label.
    pub name: String,
    /// Root directory path on the local OS filesystem.
    pub root_path: PathBuf,
}

/// Non-secret configuration entry for a Google Drive account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GdriveAccountConfig {
    /// Stable provider slug (e.g., `personal`, `college`).
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Credential vault key referencing the OAuth token bundle.
    pub credential_ref: CredentialId,
    /// Vault key referencing the BYO Google Desktop OAuth client configuration.
    pub oauth_client_ref: CredentialId,
    /// Selected Google Drive permission scope.
    #[serde(default)]
    pub scope: GoogleDriveScope,
    /// Optional Shared Drive ID.
    #[serde(default)]
    pub drive_id: Option<String>,
    /// Cached non-secret remote Google email address (for duplicate account awareness).
    #[serde(default)]
    pub remote_email: Option<String>,
    /// Cached non-secret remote Drive permission ID.
    #[serde(default)]
    pub remote_permission_id: Option<String>,
}

/// Non-secret configuration entry for a `WebDAV` or Alpha Cloud account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebdavAccountConfig {
    /// Stable provider slug (e.g., `alpha-cloud`, `nas`).
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Server endpoint URL.
    pub endpoint: String,
    /// Optional remote root directory prefix.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Non-secret username for HTTP Basic authentication.
    pub username: String,
    /// Credential vault key referencing the password / App Password.
    pub credential_ref: CredentialId,
    /// Explicitly permit plaintext `http://` endpoints.
    #[serde(default)]
    pub allow_insecure_http: bool,
    /// Disable `Depth: infinity` `PROPFIND` requests.
    #[serde(default = "default_true")]
    pub disable_depth_infinity: bool,
    /// Indicates an Alpha Cloud server (`/dav/`).
    #[serde(default)]
    pub is_alpha_cloud: bool,
}

/// S3-compatible backend flavor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum S3CompatFlavor {
    /// Amazon S3 or generic S3-compatible endpoint.
    #[default]
    S3,
    /// Cloudflare R2.
    CloudflareR2,
    /// Backblaze B2 (S3-compatible API).
    BackblazeB2,
}

/// Non-secret configuration entry for an S3, Cloudflare R2, or Backblaze B2 bucket.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct S3ProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Specific S3-compatible provider flavor.
    #[serde(default)]
    pub flavor: S3CompatFlavor,
    /// Bucket name.
    pub bucket: String,
    /// Region identifier (e.g., `us-east-1`, `auto` for R2).
    pub region: String,
    /// Optional custom endpoint URL (required for R2/B2/custom S3).
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Optional object key prefix root.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Use path-style bucket addressing instead of virtual-hosted style.
    #[serde(default)]
    pub path_style: bool,
    /// Credential vault key referencing the S3 access key bundle in OS keyring.
    pub credential_ref: CredentialId,
    /// Explicitly permit plaintext `http://` endpoints (e.g., local test servers).
    #[serde(default)]
    pub allow_insecure_http: bool,
}

/// Non-secret configuration entry for a Microsoft `OneDrive` account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OneDriveProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Optional remote root path inside `OneDrive`.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Credential vault key referencing the OAuth token bundle.
    pub credential_ref: CredentialId,
    /// Vault key referencing the OAuth client configuration.
    pub oauth_client_ref: CredentialId,
    /// Cached non-secret account email address.
    #[serde(default)]
    pub remote_email: Option<String>,
}

/// Non-secret configuration entry for a Dropbox account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DropboxProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Optional remote root path inside Dropbox.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Credential vault key referencing the OAuth token bundle.
    pub credential_ref: CredentialId,
    /// Vault key referencing the OAuth client configuration.
    pub oauth_client_ref: CredentialId,
    /// Cached non-secret account email address.
    #[serde(default)]
    pub remote_email: Option<String>,
}

/// Non-secret configuration entry for an SFTP server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SftpProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// SSH hostname or IP address.
    pub host: String,
    /// SSH port (defaults to `22`).
    #[serde(default = "default_sftp_port")]
    pub port: u16,
    /// Non-secret SSH username.
    pub username: String,
    /// Remote root directory path.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Optional path to a local private key file (never stores key contents).
    #[serde(default)]
    pub key_path: Option<PathBuf>,
    /// Optional credential vault key referencing the password or key passphrase.
    #[serde(default)]
    pub credential_ref: Option<CredentialId>,
    /// Enforce SSH host-key verification (defaults to `true`).
    #[serde(default = "default_true")]
    pub verify_host_key: bool,
}

/// Non-secret configuration entry for a read-only HTTP(S) endpoint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HttpProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// Base HTTP(S) endpoint URL.
    pub endpoint: String,
    /// Optional root path prefix.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Optional credential vault key referencing an auth token/header secret.
    #[serde(default)]
    pub credential_ref: Option<CredentialId>,
    /// Explicitly permit plaintext `http://` endpoints.
    #[serde(default)]
    pub allow_insecure_http: bool,
}

/// Non-secret configuration entry for an FTP server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FtpProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// FTP hostname or IP address.
    pub host: String,
    /// FTP port (defaults to `21`).
    #[serde(default = "default_ftp_port")]
    pub port: u16,
    /// Non-secret FTP username.
    pub username: String,
    /// Remote root directory path.
    #[serde(default = "default_dav_root")]
    pub root: String,
    /// Credential vault key referencing the FTP password.
    pub credential_ref: CredentialId,
    /// Explicit user opt-in required to allow plaintext FTP transport.
    #[serde(default)]
    pub allow_insecure_plaintext: bool,
}

/// Non-secret configuration entry for any `rclone`-backed provider (70+ cloud services).
///
/// Secrets (passwords, OAuth tokens, API keys, secret access keys) are stored strictly
/// in the OS keyring as a JSON map referenced by `credential_ref` and injected into
/// the loopback `rclone rcd` daemon purely in memory (`--config NUL|/dev/null`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RcloneProviderConfig {
    /// Stable provider slug.
    pub id: ProviderId,
    /// Human-readable display name.
    pub name: String,
    /// Unique internal account identifier (`UUIDv7`).
    pub account_id: AccountId,
    /// `rclone` backend type name (e.g., `mega`, `pcloud`, `protondrive`, `box`, `drive`, `s3`, `local`).
    pub backend: String,
    /// Remote root prefix inside the backend.
    #[serde(default)]
    pub root: String,
    /// Non-secret backend parameters only.
    #[serde(default)]
    pub options: std::collections::BTreeMap<String, String>,
    /// Optional OS keyring reference holding a JSON object of secret backend parameters.
    #[serde(default)]
    pub credential_ref: Option<CredentialId>,
    /// When `true`, instructs `rclone` to obscure plaintext password fields in memory.
    #[serde(default = "default_true")]
    pub obscure_passwords: bool,
    /// Optional explicit path override to the `rclone` binary.
    #[serde(default)]
    pub rclone_binary: Option<PathBuf>,
}

/// Member account configuration inside a storage pool.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PoolMemberConfig {
    /// Referenced provider slug.
    pub account: ProviderId,
    /// Routing priority weight (higher is preferred on ties).
    #[serde(default)]
    pub priority: i32,
    /// Minimum bytes kept free before routing new files here.
    #[serde(default)]
    pub safety_reserve_bytes: u64,
    /// Optional failure-domain label for Protection Mode placement.
    #[serde(default)]
    pub failure_domain: Option<FailureDomain>,
    /// Optional non-secret residency tags for placement filtering.
    #[serde(default)]
    pub residency_tags: Vec<String>,
    /// Optional maximum single-file size permitted on this account.
    #[serde(default)]
    pub max_file_size_bytes: Option<u64>,
    /// Whether this member participates in routing.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Secret-free configuration entry for an intelligent storage pool.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PoolConfig {
    /// Stable pool identifier slug.
    pub id: ProviderId,
    /// Human-readable pool name.
    pub name: String,
    /// Pool operating mode (`namespace`, `intelligent_pool`, or `protection`).
    #[serde(default = "default_pool_mode")]
    pub mode: PoolMode,
    /// Placement policy identifier (e.g., `mfs`, `epmfs`, `lfs`, `ff`).
    #[serde(default = "default_pool_policy")]
    pub policy: String,
    /// Minimum intact file replicas required in Protection Mode.
    #[serde(default = "default_one")]
    pub min_replicas: u32,
    /// Require replicas to land on distinct failure domains.
    #[serde(default = "default_true")]
    pub distinct_failure_domains: bool,
    /// Member accounts participating in this pool.
    #[serde(default)]
    pub members: Vec<PoolMemberConfig>,
}

/// Backup or synchronization mode for a sync pair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPairMode {
    /// One-way backup from local root to remote destination.
    #[default]
    OneWayBackup,
    /// Conflict-aware bidirectional synchronization using baselines.
    Bidirectional,
}

/// Secret-free configuration entry for a backup or sync pair.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncPairConfig {
    /// Stable sync pair slug identifier.
    pub id: ProviderId,
    /// Human-readable display label.
    pub name: String,
    /// Backup or bidirectional mode.
    #[serde(default)]
    pub mode: SyncPairMode,
    /// Local filesystem directory root.
    pub local_root: PathBuf,
    /// Target remote provider slug.
    pub remote_account: ProviderId,
    /// Remote root prefix inside `remote_account`.
    #[serde(default = "default_dav_root")]
    pub remote_root: String,
    /// Additional `.gitignore`-style ignore patterns.
    #[serde(default)]
    pub ignore_patterns: Vec<String>,
    /// Pause automatically if a run tries to delete more than this percentage (`0..=100`).
    #[serde(default = "default_delete_guard_pct")]
    pub delete_guard_pct: u8,
    /// Prefer soft-delete/archiving over permanent deletion.
    #[serde(default = "default_true")]
    pub soft_delete: bool,
    /// Whether this sync pair is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_dav_root() -> String {
    "/".to_owned()
}

fn default_pool_policy() -> String {
    "mfs".to_owned()
}

const fn default_pool_mode() -> PoolMode {
    PoolMode::IntelligentPool
}

const fn default_one() -> u32 {
    1
}

const fn default_delete_guard_pct() -> u8 {
    DEFAULT_DELETE_GUARD_PCT
}

const fn default_sftp_port() -> u16 {
    22
}

const fn default_ftp_port() -> u16 {
    21
}

const fn default_true() -> bool {
    true
}

impl DriveQuiltConfig {
    /// Validates schema version, global uniqueness of provider/pool/sync IDs, and required fields.
    pub fn validate(&self) -> DriveQuiltResult<()> {
        if !(1..=CONFIG_SCHEMA_VERSION).contains(&self.schema_version) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "unsupported config schema_version {} (supported: 1..={CONFIG_SCHEMA_VERSION})",
                    self.schema_version
                ),
            });
        }
        let mut seen = BTreeSet::new();
        self.validate_core_providers(&mut seen)?;
        self.validate_phase8_providers(&mut seen)?;
        self.validate_pools_and_sync()?;
        Ok(())
    }

    fn validate_core_providers(&self, seen: &mut BTreeSet<ProviderId>) -> DriveQuiltResult<()> {
        for p in &self.local_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            if p.root_path.as_os_str().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("provider '{}' root_path cannot be empty", p.id),
                });
            }
        }
        for p in &self.gdrive_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
        }
        for p in &self.webdav_providers {
            ensure_unique_id(seen, &p.id)?;
            if p.endpoint.trim().is_empty() || p.username.trim().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!(
                        "webdav provider '{}' endpoint and username cannot be empty",
                        p.id
                    ),
                });
            }
        }
        Ok(())
    }

    fn validate_phase8_providers(&self, seen: &mut BTreeSet<ProviderId>) -> DriveQuiltResult<()> {
        for p in &self.s3_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            ensure_non_empty(&p.id, "bucket", &p.bucket)?;
            ensure_non_empty(&p.id, "region", &p.region)?;
        }
        for p in &self.onedrive_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
        }
        for p in &self.dropbox_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
        }
        for p in &self.sftp_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            ensure_non_empty(&p.id, "host", &p.host)?;
            ensure_non_empty(&p.id, "username", &p.username)?;
            if p.port == 0 {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("sftp provider '{}' port must be > 0", p.id),
                });
            }
        }
        for p in &self.http_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            ensure_non_empty(&p.id, "endpoint", &p.endpoint)?;
        }
        for p in &self.ftp_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            ensure_non_empty(&p.id, "host", &p.host)?;
            ensure_non_empty(&p.id, "username", &p.username)?;
            if p.port == 0 {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("ftp provider '{}' port must be > 0", p.id),
                });
            }
        }
        for p in &self.rclone_providers {
            ensure_unique_id(seen, &p.id)?;
            ensure_non_empty(&p.id, "display name", &p.name)?;
            ensure_non_empty(&p.id, "rclone backend", &p.backend)?;
            if p.backend.contains(':') || p.backend.chars().any(char::is_whitespace) {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!(
                        "rclone provider '{}' backend '{}' must not contain ':' or whitespace",
                        p.id, p.backend
                    ),
                });
            }
        }
        Ok(())
    }

    fn validate_pools_and_sync(&self) -> DriveQuiltResult<()> {
        let mut pool_ids = BTreeSet::new();
        for pool in &self.pools {
            if !pool_ids.insert(pool.id.clone()) {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("duplicate pool id '{}'", pool.id),
                });
            }
            ensure_non_empty(&pool.id, "pool name", &pool.name)?;
            ensure_non_empty(&pool.id, "pool policy", &pool.policy)?;
            if pool.min_replicas == 0 {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("pool '{}' min_replicas must be >= 1", pool.id),
                });
            }
            let mut member_ids = BTreeSet::new();
            for m in &pool.members {
                if !member_ids.insert(m.account.clone()) {
                    return Err(DriveQuiltError::InvalidConfig {
                        reason: format!(
                            "pool '{}' contains duplicate member account '{}'",
                            pool.id, m.account
                        ),
                    });
                }
            }
        }

        let mut sync_ids = BTreeSet::new();
        for pair in &self.sync_pairs {
            if !sync_ids.insert(pair.id.clone()) {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("duplicate sync pair id '{}'", pair.id),
                });
            }
            ensure_non_empty(&pair.id, "sync pair name", &pair.name)?;
            if pair.local_root.as_os_str().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("sync pair '{}' local_root cannot be empty", pair.id),
                });
            }
            if pair.delete_guard_pct > 100 {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!(
                        "sync pair '{}' delete_guard_pct {} must be within 0..=100",
                        pair.id, pair.delete_guard_pct
                    ),
                });
            }
        }
        Ok(())
    }

    /// Adds a local provider entry after checking global uniqueness of provider IDs.
    pub fn add_local(&mut self, entry: LocalProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.local_providers.push(entry);
        self.validate()
    }

    /// Adds a Google Drive provider entry after checking global uniqueness of provider IDs.
    pub fn add_gdrive(&mut self, entry: GdriveAccountConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.gdrive_providers.push(entry);
        self.validate()
    }

    /// Adds a `WebDAV` / Alpha Cloud provider entry after checking global uniqueness of provider IDs.
    pub fn add_webdav(&mut self, entry: WebdavAccountConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.webdav_providers.push(entry);
        self.validate()
    }

    /// Adds an S3 / R2 / B2 provider entry after checking global uniqueness of provider IDs.
    pub fn add_s3(&mut self, entry: S3ProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.s3_providers.push(entry);
        self.validate()
    }

    /// Adds a `OneDrive` provider entry after checking global uniqueness of provider IDs.
    pub fn add_onedrive(&mut self, entry: OneDriveProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.onedrive_providers.push(entry);
        self.validate()
    }

    /// Adds a Dropbox provider entry after checking global uniqueness of provider IDs.
    pub fn add_dropbox(&mut self, entry: DropboxProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.dropbox_providers.push(entry);
        self.validate()
    }

    /// Adds an SFTP provider entry after checking global uniqueness of provider IDs.
    pub fn add_sftp(&mut self, entry: SftpProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.sftp_providers.push(entry);
        self.validate()
    }

    /// Adds an HTTP read-only provider entry after checking global uniqueness of provider IDs.
    pub fn add_http(&mut self, entry: HttpProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.http_providers.push(entry);
        self.validate()
    }

    /// Adds an FTP provider entry after checking global uniqueness of provider IDs.
    pub fn add_ftp(&mut self, entry: FtpProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.ftp_providers.push(entry);
        self.validate()
    }

    /// Adds an `rclone`-backed provider entry after checking global uniqueness of provider IDs.
    pub fn add_rclone(&mut self, entry: RcloneProviderConfig) -> DriveQuiltResult<()> {
        self.ensure_id_unused(&entry.id)?;
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.rclone_providers.push(entry);
        self.validate()
    }

    /// Adds a storage pool entry after validating uniqueness and fields.
    pub fn add_pool(&mut self, entry: PoolConfig) -> DriveQuiltResult<()> {
        if self.pools.iter().any(|p| p.id == entry.id) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("duplicate pool id '{}'", entry.id),
            });
        }
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.pools.push(entry);
        self.validate()
    }

    /// Adds a sync pair entry after validating uniqueness and fields.
    pub fn add_sync_pair(&mut self, entry: SyncPairConfig) -> DriveQuiltResult<()> {
        if self.sync_pairs.iter().any(|p| p.id == entry.id) {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("duplicate sync pair id '{}'", entry.id),
            });
        }
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.sync_pairs.push(entry);
        self.validate()
    }

    fn ensure_id_unused(&self, id: &ProviderId) -> DriveQuiltResult<()> {
        let exists = self.local_providers.iter().any(|p| &p.id == id)
            || self.gdrive_providers.iter().any(|p| &p.id == id)
            || self.webdav_providers.iter().any(|p| &p.id == id)
            || self.s3_providers.iter().any(|p| &p.id == id)
            || self.onedrive_providers.iter().any(|p| &p.id == id)
            || self.dropbox_providers.iter().any(|p| &p.id == id)
            || self.sftp_providers.iter().any(|p| &p.id == id)
            || self.http_providers.iter().any(|p| &p.id == id)
            || self.ftp_providers.iter().any(|p| &p.id == id)
            || self.rclone_providers.iter().any(|p| &p.id == id);
        if exists {
            Err(DriveQuiltError::DuplicateProvider {
                provider: id.to_string(),
            })
        } else {
            Ok(())
        }
    }

    /// Removes a local provider entry by identifier.
    pub fn remove_local(&mut self, id: &ProviderId) -> DriveQuiltResult<LocalProviderConfig> {
        remove_by_id(&mut self.local_providers, id, |p| &p.id)
    }

    /// Removes a Google Drive provider entry by identifier.
    pub fn remove_gdrive(&mut self, id: &ProviderId) -> DriveQuiltResult<GdriveAccountConfig> {
        remove_by_id(&mut self.gdrive_providers, id, |p| &p.id)
    }

    /// Removes a `WebDAV` provider entry by identifier.
    pub fn remove_webdav(&mut self, id: &ProviderId) -> DriveQuiltResult<WebdavAccountConfig> {
        remove_by_id(&mut self.webdav_providers, id, |p| &p.id)
    }

    /// Removes an S3 / R2 / B2 provider entry by identifier.
    pub fn remove_s3(&mut self, id: &ProviderId) -> DriveQuiltResult<S3ProviderConfig> {
        remove_by_id(&mut self.s3_providers, id, |p| &p.id)
    }

    /// Removes a `OneDrive` provider entry by identifier.
    pub fn remove_onedrive(&mut self, id: &ProviderId) -> DriveQuiltResult<OneDriveProviderConfig> {
        remove_by_id(&mut self.onedrive_providers, id, |p| &p.id)
    }

    /// Removes a Dropbox provider entry by identifier.
    pub fn remove_dropbox(&mut self, id: &ProviderId) -> DriveQuiltResult<DropboxProviderConfig> {
        remove_by_id(&mut self.dropbox_providers, id, |p| &p.id)
    }

    /// Removes an SFTP provider entry by identifier.
    pub fn remove_sftp(&mut self, id: &ProviderId) -> DriveQuiltResult<SftpProviderConfig> {
        remove_by_id(&mut self.sftp_providers, id, |p| &p.id)
    }

    /// Removes an HTTP provider entry by identifier.
    pub fn remove_http(&mut self, id: &ProviderId) -> DriveQuiltResult<HttpProviderConfig> {
        remove_by_id(&mut self.http_providers, id, |p| &p.id)
    }

    /// Removes an FTP provider entry by identifier.
    pub fn remove_ftp(&mut self, id: &ProviderId) -> DriveQuiltResult<FtpProviderConfig> {
        remove_by_id(&mut self.ftp_providers, id, |p| &p.id)
    }

    /// Removes an `rclone` provider entry by identifier.
    pub fn remove_rclone(&mut self, id: &ProviderId) -> DriveQuiltResult<RcloneProviderConfig> {
        remove_by_id(&mut self.rclone_providers, id, |p| &p.id)
    }

    /// Removes any configured provider by identifier (returns removed credential ref if any).
    pub fn remove_any(&mut self, id: &ProviderId) -> DriveQuiltResult<Option<CredentialId>> {
        if self.remove_local(id).is_ok() {
            return Ok(None);
        }
        if let Ok(gd) = self.remove_gdrive(id) {
            return Ok(Some(gd.credential_ref));
        }
        if let Ok(wd) = self.remove_webdav(id) {
            return Ok(Some(wd.credential_ref));
        }
        if let Ok(s3) = self.remove_s3(id) {
            return Ok(Some(s3.credential_ref));
        }
        if let Ok(od) = self.remove_onedrive(id) {
            return Ok(Some(od.credential_ref));
        }
        if let Ok(db) = self.remove_dropbox(id) {
            return Ok(Some(db.credential_ref));
        }
        if let Ok(sf) = self.remove_sftp(id) {
            return Ok(sf.credential_ref);
        }
        if let Ok(ht) = self.remove_http(id) {
            return Ok(ht.credential_ref);
        }
        if let Ok(ft) = self.remove_ftp(id) {
            return Ok(Some(ft.credential_ref));
        }
        if let Ok(rc) = self.remove_rclone(id) {
            return Ok(rc.credential_ref);
        }
        Err(DriveQuiltError::UnknownProvider {
            provider: id.to_string(),
        })
    }

    /// Finds a local provider entry by identifier.
    #[must_use]
    pub fn find_local(&self, id: &ProviderId) -> Option<&LocalProviderConfig> {
        self.local_providers.iter().find(|p| &p.id == id)
    }

    /// Finds a Google Drive provider entry by identifier.
    #[must_use]
    pub fn find_gdrive(&self, id: &ProviderId) -> Option<&GdriveAccountConfig> {
        self.gdrive_providers.iter().find(|p| &p.id == id)
    }

    /// Finds a Google Drive provider entry mutably by identifier.
    #[must_use]
    pub fn find_gdrive_mut(&mut self, id: &ProviderId) -> Option<&mut GdriveAccountConfig> {
        self.gdrive_providers.iter_mut().find(|p| &p.id == id)
    }

    /// Finds a `WebDAV` provider entry by identifier.
    #[must_use]
    pub fn find_webdav(&self, id: &ProviderId) -> Option<&WebdavAccountConfig> {
        self.webdav_providers.iter().find(|p| &p.id == id)
    }

    /// Finds an S3 / R2 / B2 provider entry by identifier.
    #[must_use]
    pub fn find_s3(&self, id: &ProviderId) -> Option<&S3ProviderConfig> {
        self.s3_providers.iter().find(|p| &p.id == id)
    }

    /// Finds a `OneDrive` provider entry by identifier.
    #[must_use]
    pub fn find_onedrive(&self, id: &ProviderId) -> Option<&OneDriveProviderConfig> {
        self.onedrive_providers.iter().find(|p| &p.id == id)
    }

    /// Finds a Dropbox provider entry by identifier.
    #[must_use]
    pub fn find_dropbox(&self, id: &ProviderId) -> Option<&DropboxProviderConfig> {
        self.dropbox_providers.iter().find(|p| &p.id == id)
    }

    /// Finds an SFTP provider entry by identifier.
    #[must_use]
    pub fn find_sftp(&self, id: &ProviderId) -> Option<&SftpProviderConfig> {
        self.sftp_providers.iter().find(|p| &p.id == id)
    }

    /// Finds an HTTP provider entry by identifier.
    #[must_use]
    pub fn find_http(&self, id: &ProviderId) -> Option<&HttpProviderConfig> {
        self.http_providers.iter().find(|p| &p.id == id)
    }

    /// Finds an FTP provider entry by identifier.
    #[must_use]
    pub fn find_ftp(&self, id: &ProviderId) -> Option<&FtpProviderConfig> {
        self.ftp_providers.iter().find(|p| &p.id == id)
    }

    /// Finds an `rclone` provider entry by identifier.
    #[must_use]
    pub fn find_rclone(&self, id: &ProviderId) -> Option<&RcloneProviderConfig> {
        self.rclone_providers.iter().find(|p| &p.id == id)
    }

    /// Finds a pool entry by identifier.
    #[must_use]
    pub fn find_pool(&self, id: &ProviderId) -> Option<&PoolConfig> {
        self.pools.iter().find(|p| &p.id == id)
    }

    /// Finds a sync pair entry by identifier.
    #[must_use]
    pub fn find_sync_pair(&self, id: &ProviderId) -> Option<&SyncPairConfig> {
        self.sync_pairs.iter().find(|p| &p.id == id)
    }

    /// Loads configuration from `path`, returning default empty config if the file does not exist.
    pub fn load_from(path: &Path) -> DriveQuiltResult<Self> {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(DriveQuiltError::io("read config file", &err)),
        };
        let cfg: Self = toml::from_str(&content).map_err(|err| DriveQuiltError::InvalidConfig {
            reason: format!("failed to parse TOML config '{}': {err}", path.display()),
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Atomically saves configuration to `path` via a sibling temp file + rename.
    pub fn save_to(&self, path: &Path) -> DriveQuiltResult<()> {
        self.validate()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| DriveQuiltError::io("create config directory", &err))?;
        }
        let serialized =
            toml::to_string_pretty(self).map_err(|err| DriveQuiltError::InvalidConfig {
                reason: format!("failed to serialize TOML config: {err}"),
            })?;

        let tmp_name = format!(
            "{}.tmp-{}",
            path.file_name()
                .map_or("config.toml", |n| n.to_str().unwrap_or("config.toml")),
            uuid::Uuid::now_v7()
        );
        let tmp_path = path.with_file_name(tmp_name);
        std::fs::write(&tmp_path, serialized)
            .map_err(|err| DriveQuiltError::io("write temporary config file", &err))?;
        if path.exists() {
            std::fs::remove_file(path)
                .map_err(|err| DriveQuiltError::io("replace old config file", &err))?;
        }
        std::fs::rename(&tmp_path, path)
            .map_err(|err| DriveQuiltError::io("commit config file", &err))?;
        Ok(())
    }
}

fn ensure_unique_id(seen: &mut BTreeSet<ProviderId>, id: &ProviderId) -> DriveQuiltResult<()> {
    if seen.insert(id.clone()) {
        Ok(())
    } else {
        Err(DriveQuiltError::DuplicateProvider {
            provider: id.to_string(),
        })
    }
}

fn ensure_non_empty(id: &ProviderId, field: &str, value: &str) -> DriveQuiltResult<()> {
    if value.trim().is_empty() {
        Err(DriveQuiltError::InvalidConfig {
            reason: format!("provider '{id}' {field} cannot be empty"),
        })
    } else {
        Ok(())
    }
}

fn remove_by_id<T>(
    items: &mut Vec<T>,
    id: &ProviderId,
    get_id: impl Fn(&T) -> &ProviderId,
) -> DriveQuiltResult<T> {
    let Some(pos) = items.iter().position(|item| get_id(item) == id) else {
        return Err(DriveQuiltError::UnknownProvider {
            provider: id.to_string(),
        });
    };
    Ok(items.remove(pos))
}

/// Resolves the default OS-appropriate configuration file path for `DriveQuilt`.
pub fn default_config_path() -> DriveQuiltResult<PathBuf> {
    if let Ok(explicit) = std::env::var("DRIVEQUILT_CONFIG")
        && !explicit.trim().is_empty()
    {
        return Ok(PathBuf::from(explicit));
    }

    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return Ok(PathBuf::from(appdata)
                .join("drivequilt")
                .join("config.toml"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("drivequilt")
                .join("config.toml"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return Ok(PathBuf::from(xdg).join("drivequilt").join("config.toml"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("drivequilt")
                .join("config.toml"));
        }
    }

    Err(DriveQuiltError::InvalidConfig {
        reason: "could not determine OS configuration directory; set DRIVEQUILT_CONFIG or --config"
            .to_owned(),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn pid(raw: &str) -> ProviderId {
        ProviderId::new(raw).expect("valid provider id")
    }

    #[test]
    fn loads_v1_v2_and_round_trips_v3_without_secrets() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let root_escaped = dir.path().display().to_string().replace('\\', "\\\\");

        // v1
        let v1_path = dir.path().join("v1.toml");
        std::fs::write(
            &v1_path,
            format!(
                "schema_version = 1\n\n[[local_providers]]\nid = \"docs\"\nname = \"Docs\"\nroot_path = \"{root_escaped}\"\n"
            ),
        )
        .expect("write v1");
        let v1 = DriveQuiltConfig::load_from(&v1_path).expect("load v1");
        assert_eq!(v1.schema_version, 1);
        assert_eq!(v1.local_providers.len(), 1);
        assert_eq!(v1.s3_providers.len(), 0);
        assert_eq!(v1.pools.len(), 0);
        assert_eq!(v1.sync_pairs.len(), 0);

        // v2
        let v2_path = dir.path().join("v2.toml");
        std::fs::write(
            &v2_path,
            format!(
                "schema_version = 2\n\n[[local_providers]]\nid = \"docs\"\nname = \"Docs\"\nroot_path = \"{root_escaped}\"\n"
            ),
        )
        .expect("write v2");
        let mut cfg = DriveQuiltConfig::load_from(&v2_path).expect("load v2");
        assert_eq!(cfg.schema_version, 2);

        populate_v3_sample(&mut cfg, dir.path());

        let v3_path = dir.path().join("v3.toml");
        cfg.save_to(&v3_path).expect("save v3");
        let raw = std::fs::read_to_string(&v3_path).expect("read v3");
        assert!(raw.contains("schema_version = 4"));
        assert!(!raw.contains("secret_access_key"));
        assert!(!raw.contains("refresh_token"));
        assert!(!raw.contains("access_token"));

        let reloaded = DriveQuiltConfig::load_from(&v3_path).expect("reload v3");
        assert_eq!(reloaded, cfg);
    }

    fn populate_v3_sample(cfg: &mut DriveQuiltConfig, local_root: &Path) {
        cfg.add_s3(S3ProviderConfig {
            id: pid("r2-archive"),
            name: "Cloudflare R2".to_owned(),
            account_id: AccountId::new(),
            flavor: S3CompatFlavor::CloudflareR2,
            bucket: "archive-bucket".to_owned(),
            region: "auto".to_owned(),
            endpoint: Some("https://acct.r2.cloudflarestorage.com".to_owned()),
            root: "/".to_owned(),
            path_style: false,
            credential_ref: CredentialId::for_provider_account("r2-archive", "a1"),
            allow_insecure_http: false,
        })
        .expect("add s3");
        cfg.add_onedrive(OneDriveProviderConfig {
            id: pid("od-work"),
            name: "OneDrive Work".to_owned(),
            account_id: AccountId::new(),
            root: "/".to_owned(),
            credential_ref: CredentialId::for_provider_account("od-work", "a2"),
            oauth_client_ref: CredentialId::for_oauth_client("onedrive-default"),
            remote_email: Some("me@example.com".to_owned()),
        })
        .expect("add onedrive");
        cfg.add_dropbox(DropboxProviderConfig {
            id: pid("dbx"),
            name: "Dropbox".to_owned(),
            account_id: AccountId::new(),
            root: "/".to_owned(),
            credential_ref: CredentialId::for_provider_account("dbx", "a3"),
            oauth_client_ref: CredentialId::for_oauth_client("dropbox-default"),
            remote_email: None,
        })
        .expect("add dropbox");
        cfg.add_sftp(SftpProviderConfig {
            id: pid("home-sftp"),
            name: "Home SFTP".to_owned(),
            account_id: AccountId::new(),
            host: "nas.local".to_owned(),
            port: 22,
            username: "alice".to_owned(),
            root: "/srv/files".to_owned(),
            key_path: None,
            credential_ref: Some(CredentialId::for_provider_account("home-sftp", "a4")),
            verify_host_key: true,
        })
        .expect("add sftp");
        cfg.add_http(HttpProviderConfig {
            id: pid("pub-http"),
            name: "Public Mirror".to_owned(),
            account_id: AccountId::new(),
            endpoint: "https://mirror.example.org/files".to_owned(),
            root: "/".to_owned(),
            credential_ref: None,
            allow_insecure_http: false,
        })
        .expect("add http");
        cfg.add_ftp(FtpProviderConfig {
            id: pid("legacy-ftp"),
            name: "Legacy FTP".to_owned(),
            account_id: AccountId::new(),
            host: "ftp.example.local".to_owned(),
            port: 21,
            username: "bob".to_owned(),
            root: "/".to_owned(),
            credential_ref: CredentialId::for_provider_account("legacy-ftp", "a5"),
            allow_insecure_plaintext: true,
        })
        .expect("add ftp");
        cfg.add_pool(PoolConfig {
            id: pid("main-pool"),
            name: "Main Pool".to_owned(),
            mode: PoolMode::Protection,
            policy: "mfs".to_owned(),
            min_replicas: 2,
            distinct_failure_domains: true,
            members: vec![PoolMemberConfig {
                account: pid("docs"),
                priority: 10,
                safety_reserve_bytes: 1_000_000_000,
                failure_domain: Some(FailureDomain::new("local_disk").expect("fd")),
                residency_tags: vec!["local".to_owned()],
                max_file_size_bytes: None,
                enabled: true,
            }],
        })
        .expect("add pool");
        cfg.add_sync_pair(SyncPairConfig {
            id: pid("docs-backup"),
            name: "Docs Backup".to_owned(),
            mode: SyncPairMode::OneWayBackup,
            local_root: local_root.to_path_buf(),
            remote_account: pid("r2-archive"),
            remote_root: "/backup".to_owned(),
            ignore_patterns: vec!["*.tmp".to_owned()],
            delete_guard_pct: 20,
            soft_delete: true,
            enabled: true,
        })
        .expect("add sync pair");
    }

    #[test]
    fn validates_uniqueness_and_bounds() {
        let mut cfg = DriveQuiltConfig::default();
        cfg.add_http(HttpProviderConfig {
            id: pid("shared"),
            name: "HTTP".to_owned(),
            account_id: AccountId::new(),
            endpoint: "https://example.org".to_owned(),
            root: "/".to_owned(),
            credential_ref: None,
            allow_insecure_http: false,
        })
        .expect("add http");

        // Duplicate ID across distinct provider tables must fail.
        let dup = cfg.add_s3(S3ProviderConfig {
            id: pid("shared"),
            name: "S3".to_owned(),
            account_id: AccountId::new(),
            flavor: S3CompatFlavor::S3,
            bucket: "b".to_owned(),
            region: "us-east-1".to_owned(),
            endpoint: None,
            root: "/".to_owned(),
            path_style: false,
            credential_ref: CredentialId::for_provider_account("shared", "x"),
            allow_insecure_http: false,
        });
        assert!(matches!(
            dup,
            Err(DriveQuiltError::DuplicateProvider { .. })
        ));

        // Unsupported version 0 or 5 must fail.
        let mut bad_ver = DriveQuiltConfig {
            schema_version: 5,
            ..DriveQuiltConfig::default()
        };
        assert!(matches!(
            bad_ver.validate(),
            Err(DriveQuiltError::InvalidConfig { .. })
        ));
        bad_ver.schema_version = 0;
        assert!(matches!(
            bad_ver.validate(),
            Err(DriveQuiltError::InvalidConfig { .. })
        ));

        // delete_guard_pct > 100 must fail.
        let bad_sync = cfg.add_sync_pair(SyncPairConfig {
            id: pid("bad-sync"),
            name: "Bad".to_owned(),
            mode: SyncPairMode::Bidirectional,
            local_root: PathBuf::from("/tmp/x"),
            remote_account: pid("shared"),
            remote_root: "/".to_owned(),
            ignore_patterns: Vec::new(),
            delete_guard_pct: 101,
            soft_delete: true,
            enabled: true,
        });
        assert!(matches!(
            bad_sync,
            Err(DriveQuiltError::InvalidConfig { .. })
        ));

        // Duplicate member inside a pool must fail.
        let bad_pool = cfg.add_pool(PoolConfig {
            id: pid("bad-pool"),
            name: "Bad Pool".to_owned(),
            mode: PoolMode::IntelligentPool,
            policy: "mfs".to_owned(),
            min_replicas: 1,
            distinct_failure_domains: true,
            members: vec![
                PoolMemberConfig {
                    account: pid("shared"),
                    priority: 0,
                    safety_reserve_bytes: 0,
                    failure_domain: None,
                    residency_tags: Vec::new(),
                    max_file_size_bytes: None,
                    enabled: true,
                },
                PoolMemberConfig {
                    account: pid("shared"),
                    priority: 1,
                    safety_reserve_bytes: 0,
                    failure_domain: None,
                    residency_tags: Vec::new(),
                    max_file_size_bytes: None,
                    enabled: true,
                },
            ],
        });
        assert!(matches!(
            bad_pool,
            Err(DriveQuiltError::InvalidConfig { .. })
        ));
    }
}
