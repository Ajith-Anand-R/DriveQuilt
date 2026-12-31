//! CLI handlers for `rclone` status, backend discovery, and adding any of the
//! 70+ `rclone`-backed cloud providers with secrets stored strictly in the OS keyring.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use drivequilt_auth::{CredentialId, CredentialStore, OsKeyringStore};
use drivequilt_core::{AccountId, DriveQuiltError, DriveQuiltResult, ProviderId};
use drivequilt_storage::{
    DriveQuiltConfig, RcloneAvailability, RcloneDaemon, RcloneProviderConfig, detect_rclone,
};
use secrecy::{ExposeSecret, SecretString};

use crate::cloud_cmds::{write_json, write_stdout};

/// Prints detected `rclone` binary metadata and zero-plaintext-config status.
pub(crate) async fn cmd_rclone_status(
    binary_override: Option<&Path>,
    json: bool,
) -> DriveQuiltResult<()> {
    let status = detect_rclone(binary_override).await;
    if json {
        return write_json(&status);
    }
    match status {
        RcloneAvailability::Available(info) => {
            write_stdout(&format!("rclone:      available ({})", info.version));
            write_stdout(&format!("binary:      {}", info.binary_path.display()));
            if let Some(os_arch) = info.os_arch {
                write_stdout(&format!("os/arch:     {os_arch}"));
            }
            if let Some(go_ver) = info.go_version {
                write_stdout(&format!("go runtime:  {go_ver}"));
            }
            write_stdout(&format!("config mode: {}", info.config_mode));
        }
        RcloneAvailability::Missing { hint } => {
            write_stdout(&format!("rclone: missing — {hint}"));
        }
        RcloneAvailability::Invalid {
            binary_path,
            reason,
        } => {
            write_stdout(&format!(
                "rclone: invalid binary at {} — {reason}",
                binary_path.display()
            ));
        }
    }
    Ok(())
}

/// Lists all storage backends compiled into the detected `rclone` binary.
pub(crate) async fn cmd_rclone_backends(
    binary_override: Option<&Path>,
    filter: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let daemon = RcloneDaemon::start(binary_override).await?;
    let res = daemon.list_backends().await;
    daemon.shutdown().await;
    let mut backends = res?;
    if let Some(q) = filter.map(|s| s.trim().to_ascii_lowercase())
        && !q.is_empty()
    {
        backends.retain(|b| {
            b.name.to_ascii_lowercase().contains(&q)
                || b.description.to_ascii_lowercase().contains(&q)
        });
    }
    backends.sort_by(|a, b| a.name.cmp(&b.name));

    if json {
        return write_json(&backends);
    }
    if backends.is_empty() {
        write_stdout("No matching rclone backends found.");
        return Ok(());
    }
    for b in &backends {
        write_stdout(&format!("{:<20} {}", b.name, b.description));
    }
    write_stdout(&format!("\nTotal backends: {}", backends.len()));
    Ok(())
}

/// Parameters for `provider add-rclone`.
pub(crate) struct AddRcloneParams<'a> {
    pub(crate) config_path: &'a Path,
    pub(crate) id: &'a str,
    pub(crate) backend: &'a str,
    pub(crate) root: &'a str,
    pub(crate) name: Option<&'a str>,
    pub(crate) options: &'a [String],
    pub(crate) secret_keys: &'a [String],
    pub(crate) no_obscure: bool,
    pub(crate) rclone_binary: Option<PathBuf>,
    pub(crate) json: bool,
}

/// Registers an `rclone`-backed provider with non-secret options in `config.toml`
/// and secret options stored strictly in the OS keyring (`CredentialStore`).
pub(crate) fn cmd_add_rclone(params: &AddRcloneParams<'_>) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(params.id)?;
    let mut public_options = BTreeMap::new();
    for raw in params.options {
        let Some((k, v)) = raw.split_once('=') else {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("invalid --option '{raw}'; expected key=value"),
            });
        };
        let key = k.trim();
        if key.is_empty() {
            return Err(DriveQuiltError::InvalidConfig {
                reason: format!("invalid --option '{raw}'; key cannot be empty"),
            });
        }
        public_options.insert(key.to_owned(), v.to_owned());
    }

    let account_id = AccountId::new();
    let credential_ref = if params.secret_keys.is_empty() {
        None
    } else {
        let mut secrets: BTreeMap<String, String> = BTreeMap::new();
        for key in params.secret_keys {
            let trimmed = key.trim();
            if trimmed.is_empty() {
                continue;
            }
            let prompt = format!("Enter secret value for rclone option '{trimmed}': ");
            let secret: SecretString = drivequilt_auth::prompt_secret(&prompt).map_err(|err| {
                DriveQuiltError::Internal(format!("failed to read secret: {err}"))
            })?;
            secrets.insert(trimmed.to_owned(), secret.expose_secret().to_owned());
        }
        let cid = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let json_payload = serde_json::to_string(&secrets).map_err(|err| {
            DriveQuiltError::Internal(format!("failed to serialize rclone secret bundle: {err}"))
        })?;
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store
            .save(&cid, &SecretString::from(json_payload))
            .map_err(|err| {
                DriveQuiltError::Internal(format!("failed to save secret to OS keyring: {err}"))
            })?;
        Some(cid)
    };

    let mut cfg = DriveQuiltConfig::load_from(params.config_path)?;
    let display_name = params.name.map_or_else(
        || format!("{} ({})", pid, params.backend),
        ToOwned::to_owned,
    );
    let entry = RcloneProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        backend: params.backend.trim().to_owned(),
        root: params.root.trim().to_owned(),
        options: public_options,
        credential_ref,
        obscure_passwords: !params.no_obscure,
        rclone_binary: params.rclone_binary.clone(),
    };
    cfg.add_rclone(entry.clone())?;
    cfg.save_to(params.config_path)?;

    if params.json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Added rclone provider '{}' (backend='{}', secrets={}). Config contains zero plaintext secrets.",
            entry.id,
            entry.backend,
            if entry.credential_ref.is_some() {
                "os-keyring"
            } else {
                "none"
            }
        ));
        Ok(())
    }
}
