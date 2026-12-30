//! Secret-free TOML configuration store (`schema_version = 2`, reads `v1` seamlessly).
//!
//! Stores **only** non-secret provider metadata and opaque credential vault references.
//! Passwords, OAuth client secrets, access tokens, and refresh tokens NEVER appear here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use drivequilt_auth::{CredentialId, GoogleDriveScope};
use drivequilt_core::{AccountId, DriveQuiltError, DriveQuiltResult, ProviderId};
use serde::{Deserialize, Serialize};

/// Current configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 2;

/// Root configuration document stored as TOML (contains **zero** credentials).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriveQuiltConfig {
    /// Configuration schema version (`1` or `2` supported on load).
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

fn default_dav_root() -> String {
    "/".to_owned()
}

const fn default_true() -> bool {
    true
}

impl DriveQuiltConfig {
    /// Validates schema version, global uniqueness of provider IDs, and required fields.
    pub fn validate(&self) -> DriveQuiltResult<()> {
        if self.schema_version != 1 && self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!(
                    "unsupported config schema_version {} (supported: 1, {CONFIG_SCHEMA_VERSION})",
                    self.schema_version
                ),
            });
        }
        let mut seen = BTreeSet::new();
        for p in &self.local_providers {
            ensure_unique_id(&mut seen, &p.id)?;
            if p.name.trim().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("provider '{}' display name cannot be empty", p.id),
                });
            }
            if p.root_path.as_os_str().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("provider '{}' root_path cannot be empty", p.id),
                });
            }
        }
        for p in &self.gdrive_providers {
            ensure_unique_id(&mut seen, &p.id)?;
            if p.name.trim().is_empty() {
                return Err(DriveQuiltError::InvalidConfig {
                    reason: format!("gdrive provider '{}' display name cannot be empty", p.id),
                });
            }
        }
        for p in &self.webdav_providers {
            ensure_unique_id(&mut seen, &p.id)?;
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

    fn ensure_id_unused(&self, id: &ProviderId) -> DriveQuiltResult<()> {
        let exists = self.local_providers.iter().any(|p| &p.id == id)
            || self.gdrive_providers.iter().any(|p| &p.id == id)
            || self.webdav_providers.iter().any(|p| &p.id == id);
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
        let Some(pos) = self.local_providers.iter().position(|p| &p.id == id) else {
            return Err(DriveQuiltError::UnknownProvider {
                provider: id.to_string(),
            });
        };
        Ok(self.local_providers.remove(pos))
    }

    /// Removes a Google Drive provider entry by identifier.
    pub fn remove_gdrive(&mut self, id: &ProviderId) -> DriveQuiltResult<GdriveAccountConfig> {
        let Some(pos) = self.gdrive_providers.iter().position(|p| &p.id == id) else {
            return Err(DriveQuiltError::UnknownProvider {
                provider: id.to_string(),
            });
        };
        Ok(self.gdrive_providers.remove(pos))
    }

    /// Removes a `WebDAV` provider entry by identifier.
    pub fn remove_webdav(&mut self, id: &ProviderId) -> DriveQuiltResult<WebdavAccountConfig> {
        let Some(pos) = self.webdav_providers.iter().position(|p| &p.id == id) else {
            return Err(DriveQuiltError::UnknownProvider {
                provider: id.to_string(),
            });
        };
        Ok(self.webdav_providers.remove(pos))
    }

    /// Removes any configured provider by identifier (returns removed credential ref if any).
    pub fn remove_any(&mut self, id: &ProviderId) -> DriveQuiltResult<Option<CredentialId>> {
        if let Ok(local) = self.remove_local(id) {
            let _ = local;
            return Ok(None);
        }
        if let Ok(gd) = self.remove_gdrive(id) {
            return Ok(Some(gd.credential_ref));
        }
        if let Ok(wd) = self.remove_webdav(id) {
            return Ok(Some(wd.credential_ref));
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
