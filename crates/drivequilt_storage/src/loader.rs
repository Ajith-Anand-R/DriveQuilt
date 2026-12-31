//! Canonical loader turning a secret-free [`DriveQuiltConfig`] plus an OS
//! [`CredentialStore`] into a live [`StorageRegistry`] covering **all**
//! supported provider adapters (Local, Google Drive, `WebDAV` / Alpha Cloud,
//! S3 / R2 / B2, `OneDrive`, Dropbox, `SFTP`, read-only `HTTP`, and `FTP`).

use std::sync::Arc;

use drivequilt_auth::{CredentialStore, TokenManager};
use drivequilt_core::{DriveQuiltError, ProviderHealth, ProviderId};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

use crate::config::{DriveQuiltConfig, S3CompatFlavor};
use crate::dropbox::{DropboxAuth, DropboxConfig, DropboxProvider};
use crate::ftp::{FtpConfig, FtpProvider};
use crate::gdrive::{GoogleDriveConfig, GoogleDriveProvider};
use crate::http_ro::{HttpAuth, HttpReadOnlyConfig, HttpReadOnlyProvider};
use crate::local::LocalFsProvider;
use crate::network::NetworkPolicy;
use crate::onedrive::{OneDriveAuth, OneDriveConfig, OneDriveProvider};
use crate::provider::StorageProvider;
use crate::rclone::{RcloneProviderConfigRuntime, RcloneStorageProvider, SharedRcloneDaemon};
use crate::registry::StorageRegistry;
use crate::s3_compat::{S3CompatConfig, S3CompatProvider};
use crate::sftp::{SftpConfig, SftpHostKeyPolicy, SftpProvider};
use crate::webdav::{WebDavConfig, WebDavProvider};

/// Non-secret description of a configured provider that could not be registered live.
#[derive(Debug, Clone)]
pub struct UnavailableProvider {
    /// Configured provider slug.
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Provider kind label (e.g., `local_fs`, `google_drive`, `s3`, `sftp`).
    pub kind: String,
    /// Non-secret location description.
    pub location: String,
    /// Reason the provider is unavailable (`NeedsReauth` or `Unavailable`).
    pub health: ProviderHealth,
}

#[derive(Deserialize)]
struct StoredS3Creds {
    access_key_id: String,
    secret_access_key: String,
    #[serde(default)]
    session_token: Option<String>,
}

/// Loads every configured provider into a [`StorageRegistry`], returning any
/// unavailable/unauthenticated providers honestly instead of silently dropping them.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn load_configured_registry(
    config: &DriveQuiltConfig,
    store: &Arc<dyn CredentialStore>,
    http: &reqwest::Client,
) -> (StorageRegistry, Vec<UnavailableProvider>) {
    let registry = StorageRegistry::new();
    let mut unavailable = Vec::new();
    let tokens = TokenManager::new(Arc::clone(store), http.clone());

    for entry in &config.local_providers {
        let loc = entry.root_path.display().to_string();
        match LocalFsProvider::new(entry.id.clone(), entry.name.clone(), &entry.root_path) {
            Ok(p) => try_register(&registry, &mut unavailable, Arc::new(p), "local_fs", &loc),
            Err(err) => unavailable.push(unavail(&entry.id, &entry.name, "local_fs", &loc, &err)),
        }
    }

    for entry in &config.gdrive_providers {
        let loc = format!(
            "gdrive://{} ({})",
            entry.drive_id.as_deref().unwrap_or("My Drive"),
            entry.scope.as_uri()
        );
        match tokens.load_client_config(&entry.oauth_client_ref) {
            Ok(oauth_client) => {
                let mut gcfg = GoogleDriveConfig::production(
                    entry.id.clone(),
                    entry.name.clone(),
                    entry.credential_ref.clone(),
                    oauth_client,
                    entry.scope,
                );
                gcfg.drive_id.clone_from(&entry.drive_id);
                let p = GoogleDriveProvider::new(gcfg, http.clone(), tokens.clone());
                try_register(
                    &registry,
                    &mut unavailable,
                    Arc::new(p),
                    "google_drive",
                    &loc,
                );
            }
            Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, "google_drive", &loc)),
        }
    }

    for entry in &config.webdav_providers {
        let kind = if entry.is_alpha_cloud {
            "alpha_cloud"
        } else {
            "webdav"
        };
        match store.load(&entry.credential_ref) {
            Ok(password) => {
                let wcfg = WebDavConfig {
                    id: entry.id.clone(),
                    display_name: entry.name.clone(),
                    endpoint: entry.endpoint.clone(),
                    root: entry.root.clone(),
                    username: entry.username.clone(),
                    password,
                    allow_insecure_http: entry.allow_insecure_http,
                    disable_depth_infinity: entry.disable_depth_infinity,
                    is_alpha_cloud: entry.is_alpha_cloud,
                    network: NetworkPolicy::default(),
                };
                match WebDavProvider::new(wcfg) {
                    Ok(p) => try_register(
                        &registry,
                        &mut unavailable,
                        Arc::new(p),
                        kind,
                        &entry.endpoint,
                    ),
                    Err(err) => unavailable.push(unavail(
                        &entry.id,
                        &entry.name,
                        kind,
                        &entry.endpoint,
                        &err,
                    )),
                }
            }
            Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, kind, &entry.endpoint)),
        }
    }

    for entry in &config.s3_providers {
        let kind = match entry.flavor {
            S3CompatFlavor::S3 => "s3",
            S3CompatFlavor::CloudflareR2 => "cloudflare_r2",
            S3CompatFlavor::BackblazeB2 => "backblaze_b2",
        };
        let loc = format!(
            "s3://{}{}",
            entry.bucket,
            entry
                .endpoint
                .as_deref()
                .map_or_else(String::new, |e| format!(" ({e})"))
        );
        match store.load(&entry.credential_ref) {
            Ok(raw) => match serde_json::from_str::<StoredS3Creds>(raw.expose_secret()) {
                Ok(creds) => {
                    let scfg = S3CompatConfig {
                        id: entry.id.clone(),
                        display_name: entry.name.clone(),
                        flavor: entry.flavor,
                        bucket: entry.bucket.clone(),
                        region: entry.region.clone(),
                        endpoint: entry.endpoint.clone(),
                        root: entry.root.clone(),
                        path_style: entry.path_style,
                        access_key_id: creds.access_key_id,
                        secret_access_key: SecretString::from(creds.secret_access_key),
                        session_token: creds.session_token.map(SecretString::from),
                        allow_insecure_http: entry.allow_insecure_http,
                        network: NetworkPolicy::default(),
                    };
                    match S3CompatProvider::new(scfg) {
                        Ok(p) => try_register(&registry, &mut unavailable, Arc::new(p), kind, &loc),
                        Err(err) => {
                            unavailable.push(unavail(&entry.id, &entry.name, kind, &loc, &err));
                        }
                    }
                }
                Err(_) => unavailable.push(unavail(
                    &entry.id,
                    &entry.name,
                    kind,
                    &loc,
                    &DriveQuiltError::InvalidConfig {
                        reason: "stored S3 credential bundle could not be parsed".to_owned(),
                    },
                )),
            },
            Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, kind, &loc)),
        }
    }

    for entry in &config.onedrive_providers {
        let loc = format!("onedrive://{}", entry.root);
        match tokens.load_client_config(&entry.oauth_client_ref) {
            Ok(oauth_client) => {
                let ocfg = OneDriveConfig {
                    id: entry.id.clone(),
                    display_name: entry.name.clone(),
                    root: entry.root.clone(),
                    auth: OneDriveAuth::Managed {
                        token_manager: tokens.clone(),
                        credential_id: entry.credential_ref.clone(),
                        oauth_client,
                    },
                };
                match OneDriveProvider::new(ocfg) {
                    Ok(p) => {
                        try_register(&registry, &mut unavailable, Arc::new(p), "onedrive", &loc);
                    }
                    Err(err) => {
                        unavailable.push(unavail(&entry.id, &entry.name, "onedrive", &loc, &err));
                    }
                }
            }
            Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, "onedrive", &loc)),
        }
    }

    for entry in &config.dropbox_providers {
        let loc = format!("dropbox://{}", entry.root);
        match tokens.load_client_config(&entry.oauth_client_ref) {
            Ok(oauth_client) => {
                let dcfg = DropboxConfig {
                    id: entry.id.clone(),
                    display_name: entry.name.clone(),
                    root: entry.root.clone(),
                    auth: DropboxAuth::Managed {
                        token_manager: tokens.clone(),
                        credential_id: entry.credential_ref.clone(),
                        oauth_client,
                    },
                };
                match DropboxProvider::new(dcfg) {
                    Ok(p) => {
                        try_register(&registry, &mut unavailable, Arc::new(p), "dropbox", &loc);
                    }
                    Err(err) => {
                        unavailable.push(unavail(&entry.id, &entry.name, "dropbox", &loc, &err));
                    }
                }
            }
            Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, "dropbox", &loc)),
        }
    }

    for entry in &config.sftp_providers {
        let loc = format!("sftp://{}:{}{}", entry.host, entry.port, entry.root);
        let password = entry
            .credential_ref
            .as_ref()
            .and_then(|cid| store.load(cid).ok());
        if password.is_none() && entry.key_path.is_none() {
            unavailable.push(needs_reauth(&entry.id, &entry.name, "sftp", &loc));
            continue;
        }
        let scfg = SftpConfig {
            id: entry.id.clone(),
            display_name: entry.name.clone(),
            host: entry.host.clone(),
            port: entry.port,
            root: entry.root.clone(),
            username: entry.username.clone(),
            key_path: entry.key_path.clone(),
            password,
            host_key_policy: if entry.verify_host_key {
                SftpHostKeyPolicy::Strict
            } else {
                SftpHostKeyPolicy::Accept
            },
        };
        match SftpProvider::new(scfg) {
            Ok(p) => try_register(&registry, &mut unavailable, Arc::new(p), "sftp", &loc),
            Err(err) => unavailable.push(unavail(&entry.id, &entry.name, "sftp", &loc, &err)),
        }
    }

    for entry in &config.http_providers {
        let loc = entry.endpoint.clone();
        let auth = match &entry.credential_ref {
            Some(cid) => {
                if let Ok(tok) = store.load(cid) {
                    HttpAuth::Bearer(tok)
                } else {
                    unavailable.push(needs_reauth(&entry.id, &entry.name, "http", &loc));
                    continue;
                }
            }
            None => HttpAuth::None,
        };
        let hcfg = HttpReadOnlyConfig {
            id: entry.id.clone(),
            display_name: entry.name.clone(),
            endpoint: entry.endpoint.clone(),
            root: entry.root.clone(),
            auth,
            allow_insecure_http: entry.allow_insecure_http,
            network: NetworkPolicy::default(),
        };
        match HttpReadOnlyProvider::new(hcfg) {
            Ok(p) => try_register(&registry, &mut unavailable, Arc::new(p), "http", &loc),
            Err(err) => unavailable.push(unavail(&entry.id, &entry.name, "http", &loc, &err)),
        }
    }

    for entry in &config.ftp_providers {
        let loc = format!("ftp://{}:{}{}", entry.host, entry.port, entry.root);
        match store.load(&entry.credential_ref) {
            Ok(password) => {
                let fcfg = FtpConfig {
                    id: entry.id.clone(),
                    display_name: entry.name.clone(),
                    host: entry.host.clone(),
                    port: entry.port,
                    username: entry.username.clone(),
                    password,
                    root: entry.root.clone(),
                    allow_insecure_plaintext: entry.allow_insecure_plaintext,
                    use_ftps: !entry.allow_insecure_plaintext,
                };
                match FtpProvider::new(fcfg) {
                    Ok(p) => try_register(&registry, &mut unavailable, Arc::new(p), "ftp", &loc),
                    Err(err) => {
                        unavailable.push(unavail(&entry.id, &entry.name, "ftp", &loc, &err));
                    }
                }
            }
                    Err(_) => unavailable.push(needs_reauth(&entry.id, &entry.name, "ftp", &loc)),
                }
            }

    let mut rclone_daemons: std::collections::BTreeMap<
        Option<std::path::PathBuf>,
        SharedRcloneDaemon,
    > = std::collections::BTreeMap::new();
    for entry in &config.rclone_providers {
        let kind = format!("rclone:{}", entry.backend);
        let loc = if entry.root.is_empty() {
            format!("rclone://{}", entry.backend)
        } else {
            format!("rclone://{}/{}", entry.backend, entry.root)
        };
        let secret_options: std::collections::BTreeMap<String, SecretString> =
            if let Some(cid) = &entry.credential_ref {
                if let Ok(raw) = store.load(cid) {
                    if let Ok(map) = serde_json::from_str::<
                        std::collections::BTreeMap<String, String>,
                    >(raw.expose_secret())
                    {
                        map.into_iter()
                            .map(|(k, v)| (k, SecretString::from(v)))
                            .collect()
                    } else {
                        unavailable.push(unavail(
                            &entry.id,
                            &entry.name,
                            &kind,
                            &loc,
                            &DriveQuiltError::InvalidConfig {
                                reason: "stored rclone credential bundle could not be parsed"
                                    .to_owned(),
                            },
                        ));
                        continue;
                    }
                } else {
                    unavailable.push(needs_reauth(&entry.id, &entry.name, &kind, &loc));
                    continue;
                }
            } else {
                std::collections::BTreeMap::new()
            };
        let daemon = rclone_daemons
            .entry(entry.rclone_binary.clone())
            .or_insert_with(|| SharedRcloneDaemon::new(entry.rclone_binary.clone()))
            .clone();
        let runtime_cfg = RcloneProviderConfigRuntime {
            id: entry.id.clone(),
            display_name: entry.name.clone(),
            backend: entry.backend.clone(),
            root: entry.root.clone(),
            public_options: entry.options.clone(),
            secret_options,
            obscure_passwords: entry.obscure_passwords,
        };
        let p = RcloneStorageProvider::with_shared_daemon(runtime_cfg, daemon);
        try_register(&registry, &mut unavailable, Arc::new(p), &kind, &loc);
    }

    (registry, unavailable)
}

fn try_register(
    registry: &StorageRegistry,
    unavailable: &mut Vec<UnavailableProvider>,
    provider: Arc<dyn StorageProvider>,
    kind: &str,
    loc: &str,
) {
    let desc = provider.descriptor();
    if let Err(err) = registry.register(provider) {
        unavailable.push(unavail(&desc.id, &desc.display_name, kind, loc, &err));
    }
}

fn unavail(
    id: &ProviderId,
    name: &str,
    kind: &str,
    loc: &str,
    err: &DriveQuiltError,
) -> UnavailableProvider {
    UnavailableProvider {
        id: id.clone(),
        display_name: name.to_owned(),
        kind: kind.to_owned(),
        location: loc.to_owned(),
        health: ProviderHealth::Unavailable {
            reason: err.to_string(),
        },
    }
}

fn needs_reauth(id: &ProviderId, name: &str, kind: &str, loc: &str) -> UnavailableProvider {
    UnavailableProvider {
        id: id.clone(),
        display_name: name.to_owned(),
        kind: kind.to_owned(),
        location: loc.to_owned(),
        health: ProviderHealth::NeedsReauth,
    }
}
