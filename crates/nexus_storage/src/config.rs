//! Minimal secret-free TOML configuration store for Phase 1 providers.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nexus_core::{NexusError, NexusResult, ProviderId};
use serde::{Deserialize, Serialize};

/// Current configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Root configuration document stored as TOML (contains **zero** credentials).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NexusConfig {
    /// Configuration schema version.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Registered local filesystem providers.
    #[serde(default)]
    pub local_providers: Vec<LocalProviderConfig>,
}

const fn default_schema_version() -> u32 {
    CONFIG_SCHEMA_VERSION
}

impl Default for NexusConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            local_providers: Vec::new(),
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

impl NexusConfig {
    /// Validates schema version, duplicate IDs, and non-empty fields.
    pub fn validate(&self) -> NexusResult<()> {
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(NexusError::InvalidConfig {
                reason: format!(
                    "unsupported config schema_version {} (expected {CONFIG_SCHEMA_VERSION})",
                    self.schema_version
                ),
            });
        }
        let mut seen = BTreeSet::new();
        for p in &self.local_providers {
            if !seen.insert(p.id.clone()) {
                return Err(NexusError::DuplicateProvider {
                    provider: p.id.to_string(),
                });
            }
            if p.name.trim().is_empty() {
                return Err(NexusError::InvalidConfig {
                    reason: format!("provider '{}' display name cannot be empty", p.id),
                });
            }
            if p.root_path.as_os_str().is_empty() {
                return Err(NexusError::InvalidConfig {
                    reason: format!("provider '{}' root_path cannot be empty", p.id),
                });
            }
        }
        Ok(())
    }

    /// Adds a local provider entry after checking for duplicate IDs.
    pub fn add_local(&mut self, entry: LocalProviderConfig) -> NexusResult<()> {
        if self.local_providers.iter().any(|p| p.id == entry.id) {
            return Err(NexusError::DuplicateProvider {
                provider: entry.id.to_string(),
            });
        }
        self.local_providers.push(entry);
        self.validate()
    }

    /// Removes a local provider entry by identifier.
    pub fn remove_local(&mut self, id: &ProviderId) -> NexusResult<LocalProviderConfig> {
        let Some(pos) = self.local_providers.iter().position(|p| &p.id == id) else {
            return Err(NexusError::UnknownProvider {
                provider: id.to_string(),
            });
        };
        Ok(self.local_providers.remove(pos))
    }

    /// Finds a local provider entry by identifier.
    #[must_use]
    pub fn find_local(&self, id: &ProviderId) -> Option<&LocalProviderConfig> {
        self.local_providers.iter().find(|p| &p.id == id)
    }

    /// Loads configuration from `path`, returning default empty config if the file does not exist.
    pub fn load_from(path: &Path) -> NexusResult<Self> {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(NexusError::io("read config file", &err)),
        };
        let cfg: Self = toml::from_str(&content).map_err(|err| NexusError::InvalidConfig {
            reason: format!("failed to parse TOML config '{}': {err}", path.display()),
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Atomically saves configuration to `path` via a sibling temp file + rename.
    pub fn save_to(&self, path: &Path) -> NexusResult<()> {
        self.validate()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| NexusError::io("create config directory", &err))?;
        }
        let serialized = toml::to_string_pretty(self).map_err(|err| NexusError::InvalidConfig {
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
            .map_err(|err| NexusError::io("write temporary config file", &err))?;
        if path.exists() {
            std::fs::remove_file(path)
                .map_err(|err| NexusError::io("replace old config file", &err))?;
        }
        std::fs::rename(&tmp_path, path)
            .map_err(|err| NexusError::io("commit config file", &err))?;
        Ok(())
    }
}

/// Resolves the default OS-appropriate configuration file path for Alpha Nexus.
///
/// Respects:
/// - `ALPHA_NEXUS_CONFIG` override if set
/// - Windows: `%APPDATA%\alpha-nexus\config.toml`
/// - Linux/BSD: `$XDG_CONFIG_HOME/alpha-nexus/config.toml` or `~/.config/alpha-nexus/config.toml`
/// - macOS: `~/Library/Application Support/alpha-nexus/config.toml`
pub fn default_config_path() -> NexusResult<PathBuf> {
    if let Ok(explicit) = std::env::var("ALPHA_NEXUS_CONFIG")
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
                .join("alpha-nexus")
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
                .join("alpha-nexus")
                .join("config.toml"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return Ok(PathBuf::from(xdg).join("alpha-nexus").join("config.toml"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("alpha-nexus")
                .join("config.toml"));
        }
    }

    Err(NexusError::InvalidConfig {
        reason:
            "could not determine OS configuration directory; set ALPHA_NEXUS_CONFIG or --config"
                .to_owned(),
    })
}
