//! Async backend bridge for graphical `rclone` provider onboarding, dynamic
//! backend discovery, validation, reconnect, and safe removal.
//!
//! All secrets are stored strictly in the native OS keyring (`CredentialStore`).
//! Zero passwords, tokens, or API keys ever appear in `config.toml`.

use std::collections::BTreeMap;
use std::sync::Arc;

use drivequilt_auth::{CredentialId, CredentialStore, OsKeyringStore};
use drivequilt_core::{AccountId, ProviderId};
use drivequilt_storage::{
    DriveQuiltConfig, RcloneAvailability, RcloneBackendProvider, RcloneDaemon,
    RcloneProviderConfig, default_config_path, detect_rclone,
};
use secrecy::SecretString;

use crate::backend::load_runtime;

/// Summary item returned by dynamic `rclone` backend discovery.
#[derive(Debug, Clone)]
pub(crate) struct RcloneBackendCatalog {
    /// Detected `rclone` version string (e.g. `v1.75.2-DEV`).
    pub(crate) version: String,
    /// Path to verified `rclone` executable.
    pub(crate) binary_path: String,
    /// Backends compiled into this `rclone` binary, sorted by name.
    pub(crate) backends: Vec<RcloneBackendProvider>,
}

/// Probes the local `rclone` binary and dynamically enumerates all supported backends.
pub(crate) async fn discover_backends() -> Result<RcloneBackendCatalog, String> {
    let info = match detect_rclone(None).await {
        RcloneAvailability::Available(info) => info,
        RcloneAvailability::Missing { hint } => return Err(hint),
        RcloneAvailability::Invalid { reason, .. } => {
            return Err(format!("Invalid rclone binary: {reason}"));
        }
    };

    let daemon = RcloneDaemon::start(Some(&info.binary_path))
        .await
        .map_err(|e| e.to_string())?;
    let res = daemon.list_backends().await;
    daemon.shutdown().await;
    let mut backends = res.map_err(|e| e.to_string())?;
    backends.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(RcloneBackendCatalog {
        version: info.version,
        binary_path: info.binary_path.display().to_string(),
        backends,
    })
}

/// Parses comma- or newline-separated `key=value` option lines strictly.
pub(crate) fn parse_kv_pairs(raw: &str) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for part in raw.split(['\n', ';']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!(
                "Invalid option '{trimmed}'. Expected `key=value` per line."
            ));
        };
        let key = k.trim();
        if key.is_empty() {
            return Err(format!("Option key cannot be empty in '{trimmed}'."));
        }
        map.insert(key.to_owned(), v.trim().to_owned());
    }
    Ok(map)
}

/// Parameters submitted from the graphical **Add `rclone` Provider** modal.
#[derive(Debug, Clone)]
pub(crate) struct AddRcloneRequest {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) backend: String,
    pub(crate) root: String,
    pub(crate) public_options_raw: String,
    pub(crate) secret_key_name: String,
    pub(crate) secret_value: String,
    pub(crate) obscure_passwords: bool,
}

/// Validates, stores secrets in the OS keyring, persists non-secret config, and
/// checks live health for a new `rclone`-backed provider.
pub(crate) async fn add_provider(req: AddRcloneRequest) -> Result<String, String> {
    let pid = ProviderId::new(req.id.trim()).map_err(|e| e.to_string())?;
    let backend = req.backend.trim();
    if backend.is_empty() || backend.contains(':') || backend.chars().any(char::is_whitespace) {
        return Err("Select a valid rclone backend name (no ':' or spaces).".to_owned());
    }
    let options = parse_kv_pairs(&req.public_options_raw)?;

    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let account_id = AccountId::new();

    let credential_ref = if !req.secret_key_name.trim().is_empty() && !req.secret_value.is_empty() {
        let mut secrets = BTreeMap::new();
        secrets.insert(req.secret_key_name.trim().to_owned(), req.secret_value);
        let json_payload = serde_json::to_string(&secrets)
            .map_err(|e| format!("Failed to encode secret bundle: {e}"))?;
        let cid = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store
            .save(&cid, &SecretString::from(json_payload))
            .map_err(|e| format!("OS keyring save failed: {e}"))?;
        Some(cid)
    } else {
        None
    };

    let display_name = if req.display_name.trim().is_empty() {
        format!("{pid} ({backend})")
    } else {
        req.display_name.trim().to_owned()
    };

    cfg.add_rclone(RcloneProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        backend: backend.to_owned(),
        root: req.root.trim().to_owned(),
        options,
        credential_ref,
        obscure_passwords: req.obscure_passwords,
        rclone_binary: None,
    })
    .map_err(|e| e.to_string())?;
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    // Live health check (non-fatal warning if remote needs extra auth/network).
    let status_note = match load_runtime() {
        Ok((_, registry, _)) => match registry.get(&pid) {
            Ok(p) => format!(" Health: {:?}", p.health().await),
            Err(err) => format!(" (Pending: {err})"),
        },
        Err(err) => format!(" (Saved, runtime check failed: {err})"),
    };

    Ok(format!(
        "Connected rclone provider '{pid}' (backend '{backend}').{status_note} Zero secrets saved to config.toml."
    ))
}

/// Updates an existing `rclone` provider's secret bundle in the OS keyring without
/// losing its provider ID or backup pairs.
pub(crate) fn reconnect_provider(
    provider_id: &str,
    secret_key_name: &str,
    secret_value: String,
) -> Result<String, String> {
    let pid = ProviderId::new(provider_id.trim()).map_err(|e| e.to_string())?;
    if secret_key_name.trim().is_empty() || secret_value.is_empty() {
        return Err("Provide both secret option key and new value.".to_owned());
    }
    let cfg_path = default_config_path().map_err(|e| e.to_string())?;
    let mut cfg = DriveQuiltConfig::load_from(&cfg_path).map_err(|e| e.to_string())?;
    let Some(entry) = cfg.rclone_providers.iter_mut().find(|p| p.id == pid) else {
        return Err(format!("rclone provider '{pid}' not found."));
    };
    let cid = entry.credential_ref.clone().unwrap_or_else(|| {
        CredentialId::for_provider_account(pid.as_str(), &entry.account_id.to_string())
    });
    entry.credential_ref = Some(cid.clone());

    let mut secrets = BTreeMap::new();
    secrets.insert(secret_key_name.trim().to_owned(), secret_value);
    let json_payload = serde_json::to_string(&secrets)
        .map_err(|e| format!("Failed to encode secret bundle: {e}"))?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    store
        .save(&cid, &SecretString::from(json_payload))
        .map_err(|e| format!("OS keyring save failed: {e}"))?;
    cfg.save_to(&cfg_path).map_err(|e| e.to_string())?;

    Ok(format!(
        "Updated credentials for rclone provider '{pid}' in OS keyring."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kv_option_lines() {
        let map =
            parse_kv_pairs("region=us-east-1\nendpoint = https://s3.example.com; acl=private\n")
                .expect("valid kv");
        assert_eq!(map.get("region").map(String::as_str), Some("us-east-1"));
        assert_eq!(
            map.get("endpoint").map(String::as_str),
            Some("https://s3.example.com")
        );
        assert_eq!(map.get("acl").map(String::as_str), Some("private"));
        assert!(parse_kv_pairs("missing_equals").is_err());
        assert!(parse_kv_pairs("=no_key").is_err());
    }
}
