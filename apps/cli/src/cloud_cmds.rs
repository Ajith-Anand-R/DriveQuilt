//! Cloud authentication, Google Drive, `WebDAV`, quota, and storage summary CLI handlers.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use drivequilt_auth::{
    AuthState, CredentialId, CredentialStore, DEFAULT_CALLBACK_TIMEOUT, GOOGLE_REVOKE_ENDPOINT,
    GoogleDriveScope, LoopbackListener, OAuthClientConfig, OsKeyringStore, PkceSession,
    TokenManager, build_authorization_url, exchange_authorization_code, open_system_browser,
    prompt_optional_secret, prompt_secret,
};
use drivequilt_core::{
    AccountId, DriveQuiltError, DriveQuiltResult, ProviderHealth, ProviderId, QuotaInfo,
    QuotaStatus,
};
use drivequilt_storage::{
    DriveQuiltConfig, GdriveAccountConfig, GoogleDriveConfig, GoogleDriveProvider, NetworkPolicy,
    StorageRegistry, WebDavConfig, WebDavProvider, WebdavAccountConfig,
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

/// Default vault key name for the BYO Google Desktop OAuth client configuration.
pub(crate) const DEFAULT_GOOGLE_CLIENT_NAME: &str = "google-desktop-default";

/// Writes a line to stdout safely without panicking on broken pipes.
pub(crate) fn write_stdout(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
}

/// Serializes `value` as pretty JSON to stdout.
pub(crate) fn write_json<T: Serialize>(value: &T) -> DriveQuiltResult<()> {
    let rendered = serde_json::to_string_pretty(value)
        .map_err(|err| DriveQuiltError::Internal(format!("json serialization failed: {err}")))?;
    write_stdout(&rendered);
    Ok(())
}

/// Parameters for registering an S3-compatible (S3, Cloudflare R2, Backblaze B2) provider.
pub(crate) struct AddS3Params<'a> {
    pub(crate) id: &'a str,
    pub(crate) flavor: drivequilt_storage::S3CompatFlavor,
    pub(crate) bucket: &'a str,
    pub(crate) region: &'a str,
    pub(crate) endpoint: Option<String>,
    pub(crate) root: &'a str,
    pub(crate) access_key_id: &'a str,
    pub(crate) path_style: bool,
    pub(crate) allow_insecure_http: bool,
    pub(crate) name: Option<String>,
}

/// Registers an S3 / R2 / B2 provider (prompts secret key securely into OS keyring).
pub(crate) fn cmd_add_s3(
    config_path: &Path,
    params: &AddS3Params<'_>,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(params.id)?;
    let display_name = params.name.clone().unwrap_or_else(|| pid.to_string());
    let account_id = AccountId::new();
    let cred_ref = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());

    let secret_key =
        prompt_secret("S3 Secret Access Key: ").map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;
    let session_tok =
        prompt_optional_secret("Session Token (optional, Enter to skip): ").map_err(|e| {
            DriveQuiltError::InvalidConfig {
                reason: e.to_string(),
            }
        })?;
    let bundle = serde_json::json!({
        "access_key_id": params.access_key_id,
        "secret_access_key": secrecy::ExposeSecret::expose_secret(&secret_key),
        "session_token": session_tok.as_ref().map(secrecy::ExposeSecret::expose_secret),
    });

    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    store
        .save(&cred_ref, &secrecy::SecretString::from(bundle.to_string()))
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: "keyring".to_owned(),
            reason: e.to_string(),
        })?;

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = drivequilt_storage::S3ProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        flavor: params.flavor,
        bucket: params.bucket.to_owned(),
        region: params.region.to_owned(),
        endpoint: params.endpoint.clone(),
        root: params.root.to_owned(),
        path_style: params.path_style,
        credential_ref: cred_ref,
        allow_insecure_http: params.allow_insecure_http,
    };
    cfg.add_s3(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Registered S3-compatible provider '{}' (bucket '{}', region '{}'). Secrets stored in OS keyring.",
            pid, params.bucket, params.region
        ));
        Ok(())
    }
}

/// Registers an SFTP provider (password prompted into OS keyring unless `key_path` is provided).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_add_sftp(
    config_path: &Path,
    id: &str,
    host: &str,
    port: u16,
    username: &str,
    root: &str,
    key_path: Option<std::path::PathBuf>,
    name: Option<String>,
    verify_host_key: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let display_name = name.unwrap_or_else(|| pid.to_string());
    let account_id = AccountId::new();
    let credential_ref = if key_path.is_none() {
        let cred_id = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let pw = prompt_secret("SFTP Password: ").map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store
            .save(&cred_id, &pw)
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: "keyring".to_owned(),
                reason: e.to_string(),
            })?;
        Some(cred_id)
    } else {
        None
    };

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = drivequilt_storage::SftpProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        root: root.to_owned(),
        key_path,
        credential_ref,
        verify_host_key,
    };
    cfg.add_sftp(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Registered SFTP provider '{pid}' ({host}:{port}{root})."
        ));
        Ok(())
    }
}

/// Registers a read-only HTTP(S) provider (optional bearer token saved in OS keyring).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_add_http(
    config_path: &Path,
    id: &str,
    endpoint: &str,
    root: &str,
    name: Option<String>,
    with_token: bool,
    allow_insecure_http: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let display_name = name.unwrap_or_else(|| pid.to_string());
    let account_id = AccountId::new();
    let credential_ref = if with_token {
        let cred_id = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
        let tok = prompt_secret("Bearer Token: ").map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;
        let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
        store
            .save(&cred_id, &tok)
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: "keyring".to_owned(),
                reason: e.to_string(),
            })?;
        Some(cred_id)
    } else {
        None
    };

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = drivequilt_storage::HttpProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        endpoint: endpoint.to_owned(),
        root: root.to_owned(),
        credential_ref,
        allow_insecure_http,
    };
    cfg.add_http(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Registered read-only HTTP provider '{pid}' ({endpoint})."
        ));
        Ok(())
    }
}

/// Registers an FTP / FTPS provider (password saved in OS keyring).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_add_ftp(
    config_path: &Path,
    id: &str,
    host: &str,
    port: u16,
    username: &str,
    root: &str,
    name: Option<String>,
    allow_insecure_plaintext: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let display_name = name.unwrap_or_else(|| pid.to_string());
    let account_id = AccountId::new();
    let cred_id = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
    let pw = prompt_secret("FTP Password: ").map_err(|e| DriveQuiltError::InvalidConfig {
        reason: e.to_string(),
    })?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    store
        .save(&cred_id, &pw)
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: "keyring".to_owned(),
            reason: e.to_string(),
        })?;

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = drivequilt_storage::FtpProviderConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        root: root.to_owned(),
        credential_ref: cred_id,
        allow_insecure_plaintext,
    };
    cfg.add_ftp(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        if allow_insecure_plaintext {
            write_stdout(drivequilt_storage::FTP_PLAINTEXT_WARNING);
        }
        write_stdout(&format!(
            "Registered FTP provider '{pid}' ({host}:{port}{root})."
        ));
        Ok(())
    }
}

/// Summary row for listing providers or running `doctor`.
#[derive(Serialize)]
pub(crate) struct ProviderListItem {
    /// Provider slug.
    pub id: String,
    /// Human-readable display label.
    pub display_name: String,
    /// Provider backend category.
    pub kind: String,
    /// Non-secret location description.
    pub location: String,
    /// Live health status.
    pub health: ProviderHealth,
}

/// Parameters for registering a `WebDAV` or Alpha Cloud provider.
pub(crate) struct AddWebdavParams<'a> {
    pub(crate) id: &'a str,
    pub(crate) endpoint: &'a str,
    pub(crate) username: &'a str,
    pub(crate) name: Option<String>,
    pub(crate) root: &'a str,
    pub(crate) allow_insecure_http: bool,
    pub(crate) is_alpha_cloud: bool,
}

#[derive(Serialize)]
struct AccountAuthStatus {
    id: String,
    kind: &'static str,
    scope: Option<String>,
    remote_email: Option<String>,
    auth_state: AuthState,
}

#[derive(Serialize)]
struct SummaryEntry {
    id: String,
    kind: String,
    quota: QuotaInfo,
    deduplicated_shared_account: bool,
}

/// Loads all configured storage providers into a [`StorageRegistry`] via the
/// canonical `drivequilt_storage::load_configured_registry` loader.
pub(crate) fn load_registry(
    config: &DriveQuiltConfig,
    store: &Arc<dyn CredentialStore>,
    http: &reqwest::Client,
) -> (StorageRegistry, Vec<ProviderListItem>) {
    let (registry, unavail) = drivequilt_storage::load_configured_registry(config, store, http);
    let items = unavail
        .into_iter()
        .map(|u| ProviderListItem {
            id: u.id.to_string(),
            display_name: u.display_name,
            kind: u.kind,
            location: u.location,
            health: u.health,
        })
        .collect();
    (registry, items)
}

/// Interactive BYO Google Desktop OAuth client configuration (saved in OS keyring).
pub(crate) fn cmd_auth_configure(client_name: &str, json: bool) -> DriveQuiltResult<()> {
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    store
        .is_available()
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: "keyring".to_owned(),
            reason: e.to_string(),
        })?;

    write_stdout("Configure Bring-Your-Own Google Desktop OAuth Client (stored in OS keyring).");
    write_stdout("Tip: Create a 'Desktop app' OAuth Client ID in Google Cloud Console.");
    let client_id_secret =
        prompt_secret("Google OAuth Client ID: ").map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;
    let client_id = secrecy::ExposeSecret::expose_secret(&client_id_secret)
        .trim()
        .to_owned();
    let client_secret = prompt_optional_secret(
        "Google OAuth Client Secret (optional, Enter to skip): ",
    )
    .map_err(|e| DriveQuiltError::InvalidConfig {
        reason: e.to_string(),
    })?;

    let cfg = OAuthClientConfig::google_desktop(client_id, client_secret);
    let cred_id = CredentialId::for_oauth_client(client_name);
    let tokens = TokenManager::new(store, reqwest::Client::new());
    tokens
        .save_client_config(&cred_id, &cfg)
        .map_err(|e| DriveQuiltError::InvalidConfig {
            reason: e.to_string(),
        })?;

    if json {
        write_json(&serde_json::json!({
            "client_name": client_name,
            "credential_ref": cred_id.as_str(),
            "saved": true
        }))
    } else {
        write_stdout(&format!(
            "Saved OAuth client configuration '{client_name}' securely in OS credential vault."
        ));
        Ok(())
    }
}

/// Reports OS keyring availability and non-secret authentication status of all cloud accounts.
pub(crate) fn cmd_auth_status(config_path: &Path, json: bool) -> DriveQuiltResult<()> {
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let vault_status = store.is_available();
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let tokens = TokenManager::new(Arc::clone(&store), reqwest::Client::new());

    let mut accounts = Vec::new();
    for g in &cfg.gdrive_providers {
        accounts.push(AccountAuthStatus {
            id: g.id.to_string(),
            kind: "google_drive",
            scope: Some(g.scope.as_uri().to_owned()),
            remote_email: g.remote_email.clone(),
            auth_state: tokens.auth_state(&g.credential_ref),
        });
    }
    for w in &cfg.webdav_providers {
        let state = match store.load(&w.credential_ref) {
            Ok(_) => AuthState::Authenticated { expires_at: None },
            Err(_) => AuthState::Unauthenticated,
        };
        accounts.push(AccountAuthStatus {
            id: w.id.to_string(),
            kind: if w.is_alpha_cloud {
                "alpha_cloud"
            } else {
                "webdav"
            },
            scope: None,
            remote_email: Some(w.username.clone()),
            auth_state: state,
        });
    }

    if json {
        write_json(&serde_json::json!({
            "vault_available": vault_status.is_ok(),
            "vault_error": vault_status.err().map(|e| e.to_string()),
            "accounts": accounts
        }))
    } else {
        write_stdout(&format!(
            "OS Credential Vault: {}",
            match &vault_status {
                Ok(()) => "available".to_owned(),
                Err(e) => format!("UNAVAILABLE ({e})"),
            }
        ));
        if accounts.is_empty() {
            write_stdout("No cloud or WebDAV accounts configured.");
        } else {
            for a in accounts {
                write_stdout(&format!("  {:<16} {:<12} {:?}", a.id, a.kind, a.auth_state));
            }
        }
        Ok(())
    }
}

/// Registers a new Google Drive account entry (run `provider login <id>` to authorize).
pub(crate) fn cmd_add_gdrive(
    config_path: &Path,
    id: &str,
    name: Option<String>,
    scope: GoogleDriveScope,
    drive_id: Option<String>,
    client_name: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let display_name = name.unwrap_or_else(|| pid.to_string());
    let account_id = AccountId::new();
    let credential_ref = CredentialId::for_provider_account(pid.as_str(), &account_id.to_string());
    let oauth_client_ref = CredentialId::for_oauth_client(client_name);

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = GdriveAccountConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        credential_ref,
        oauth_client_ref,
        scope,
        drive_id,
        remote_email: None,
        remote_permission_id: None,
    };
    cfg.add_gdrive(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Added Google Drive account '{pid}' ({})",
            scope.summary()
        ));
        if scope.is_restricted() {
            write_stdout(
                "WARNING: Full Access (drive) grants broad read/write access to all files in Google Drive.",
            );
        } else {
            write_stdout(
                "Note: Restricted mode (drive.file) only accesses files created or opened by DriveQuilt.",
            );
        }
        write_stdout(&format!(
            "Next step: run `drivequilt provider login {pid}` to sign in via your browser."
        ));
        Ok(())
    }
}

/// Registers a new `WebDAV` or Alpha Cloud provider, prompting interactively for password.
pub(crate) fn cmd_add_webdav(
    config_path: &Path,
    params: &AddWebdavParams<'_>,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(params.id)?;
    let display_name = params.name.clone().unwrap_or_else(|| pid.to_string());
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    store
        .is_available()
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: "keyring".to_owned(),
            reason: e.to_string(),
        })?;

    if params.endpoint.starts_with("http://") {
        if !params.allow_insecure_http {
            return Err(DriveQuiltError::InvalidConfig {
                reason: "plain http:// WebDAV endpoint rejected; use https:// or pass --allow-insecure-http explicitly".to_owned(),
            });
        }
        write_stdout(
            "WARNING: Using unencrypted http:// WebDAV — credentials and files travel in plaintext on the network.",
        );
    }

    let prompt = if params.is_alpha_cloud {
        "Alpha Cloud Password or App Password: "
    } else {
        "WebDAV Password or Token: "
    };
    let password = prompt_secret(prompt).map_err(|e| DriveQuiltError::InvalidConfig {
        reason: e.to_string(),
    })?;

    let _validated = WebDavProvider::new(WebDavConfig {
        id: pid.clone(),
        display_name: display_name.clone(),
        endpoint: params.endpoint.to_owned(),
        root: params.root.to_owned(),
        username: params.username.to_owned(),
        password: password.clone(),
        allow_insecure_http: params.allow_insecure_http,
        disable_depth_infinity: true,
        is_alpha_cloud: params.is_alpha_cloud,
        network: NetworkPolicy::default(),
    })?;

    let account_id = AccountId::new();
    let credential_ref = CredentialId::for_webdav_password(pid.as_str(), &account_id.to_string());
    store
        .save(&credential_ref, &password)
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: "keyring".to_owned(),
            reason: e.to_string(),
        })?;

    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = WebdavAccountConfig {
        id: pid.clone(),
        name: display_name,
        account_id,
        endpoint: params.endpoint.trim_end_matches('/').to_owned(),
        root: params.root.to_owned(),
        username: params.username.to_owned(),
        credential_ref,
        allow_insecure_http: params.allow_insecure_http,
        disable_depth_infinity: true,
        is_alpha_cloud: params.is_alpha_cloud,
    };
    cfg.add_webdav(entry.clone())?;
    cfg.save_to(config_path)?;

    if json {
        write_json(&entry)
    } else {
        write_stdout(&format!(
            "Registered {} provider '{pid}' -> {}",
            if params.is_alpha_cloud {
                "Alpha Cloud"
            } else {
                "WebDAV"
            },
            entry.endpoint
        ));
        Ok(())
    }
}

/// Runs the official desktop `OAuth2` PKCE (`S256`) loopback sign-in flow for a Google Drive account.
pub(crate) async fn cmd_provider_login(
    config_path: &Path,
    id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let mut cfg = DriveQuiltConfig::load_from(config_path)?;
    let entry = cfg
        .find_gdrive(&pid)
        .cloned()
        .ok_or_else(|| DriveQuiltError::UnknownProvider {
            provider: format!("{pid} (not a configured Google Drive provider)"),
        })?;

    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let tokens = TokenManager::new(store, http.clone());
    let client_cfg = tokens
        .load_client_config(&entry.oauth_client_ref)
        .map_err(|e| DriveQuiltError::InvalidConfig {
            reason: format!(
                "OAuth client not configured; run `drivequilt auth configure` first ({e})"
            ),
        })?;

    let pkce = PkceSession::generate();
    let listener =
        LoopbackListener::bind()
            .await
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: pid.to_string(),
                reason: e.to_string(),
            })?;
    let redirect_uri = listener.redirect_uri().to_owned();
    let auth_url =
        build_authorization_url(&client_cfg, &redirect_uri, &[entry.scope.as_uri()], &pkce)
            .map_err(|e| DriveQuiltError::InvalidConfig {
                reason: e.to_string(),
            })?;

    write_stdout("Opening your default browser to authorize DriveQuilt with Google...");
    write_stdout(&format!("Requested scope: {}", entry.scope.summary()));
    open_system_browser(&auth_url).map_err(|e| DriveQuiltError::ProviderUnavailable {
        provider: pid.to_string(),
        reason: format!("{e}; open this URL manually: {auth_url}"),
    })?;

    let cancel = CancellationToken::new();
    let code = listener
        .wait_for_code(&pkce, DEFAULT_CALLBACK_TIMEOUT, &cancel)
        .await
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: pid.to_string(),
            reason: e.to_string(),
        })?;

    let token_set =
        exchange_authorization_code(&http, &client_cfg, &code, &redirect_uri, &pkce.verifier)
            .await
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: pid.to_string(),
                reason: e.to_string(),
            })?;
    tokens
        .save_tokens(&entry.credential_ref, &token_set)
        .map_err(|e| DriveQuiltError::ProviderUnavailable {
            provider: pid.to_string(),
            reason: e.to_string(),
        })?;

    let gcfg = GoogleDriveConfig::production(
        entry.id.clone(),
        entry.name.clone(),
        entry.credential_ref.clone(),
        client_cfg,
        entry.scope,
    );
    let provider = GoogleDriveProvider::new(gcfg, http, tokens);
    let (identity, _quota) = provider.fetch_about().await?;

    // Warn on duplicate Google account connection without silently merging.
    let duplicate = identity.permission_id.as_deref().and_then(|perm| {
        cfg.gdrive_providers
            .iter()
            .find(|g| g.id != pid && g.remote_permission_id.as_deref() == Some(perm))
            .map(|g| g.id.to_string())
    });

    if let Some(m) = cfg.find_gdrive_mut(&pid) {
        m.remote_email.clone_from(&identity.email);
        m.remote_permission_id.clone_from(&identity.permission_id);
    }
    cfg.save_to(config_path)?;

    if json {
        write_json(&serde_json::json!({
            "id": pid.as_str(),
            "authenticated": true,
            "email": identity.email,
            "duplicate_of": duplicate,
        }))
    } else {
        write_stdout(&format!(
            "Signed in '{}' ({}).",
            pid,
            identity
                .email
                .as_deref()
                .unwrap_or("account email unavailable")
        ));
        if let Some(other) = duplicate {
            write_stdout(&format!(
                "NOTE: This Google account appears identical to already-connected provider '{other}'."
            ));
        }
        Ok(())
    }
}

/// Revokes and removes stored credentials for a provider without deleting remote files.
pub(crate) async fn cmd_provider_logout(
    config_path: &Path,
    id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let tokens = TokenManager::new(Arc::clone(&store), http);

    if let Some(gd) = cfg.find_gdrive(&pid) {
        tokens
            .logout(&gd.credential_ref, Some(GOOGLE_REVOKE_ENDPOINT))
            .await
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: pid.to_string(),
                reason: e.to_string(),
            })?;
    } else if let Some(wd) = cfg.find_webdav(&pid) {
        store
            .delete(&wd.credential_ref)
            .map_err(|e| DriveQuiltError::ProviderUnavailable {
                provider: pid.to_string(),
                reason: e.to_string(),
            })?;
    } else {
        return Err(DriveQuiltError::UnknownProvider {
            provider: pid.to_string(),
        });
    }

    if json {
        write_json(&serde_json::json!({ "id": pid.as_str(), "logged_out": true }))
    } else {
        write_stdout(&format!(
            "Logged out '{pid}' and deleted local vault credentials (remote files were untouched)."
        ));
        Ok(())
    }
}

/// Shows quota information for a single provider honestly.
pub(crate) async fn cmd_provider_quota(
    config_path: &Path,
    id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let (registry, _) = load_registry(&cfg, &store, &http);
    let quota = registry.get(&pid)?.quota().await?;

    if json {
        write_json(&serde_json::json!({ "id": pid.as_str(), "quota": quota }))
    } else {
        write_stdout(&format!("Quota for '{pid}': {:?}", quota.status));
        write_stdout(&format!(
            "  Total:     {}",
            fmt_opt_bytes(quota.total_bytes)
        ));
        write_stdout(&format!("  Used:      {}", fmt_opt_bytes(quota.used_bytes)));
        write_stdout(&format!(
            "  Available: {}",
            fmt_opt_bytes(quota.available_bytes)
        ));
        if quota.is_shared {
            write_stdout("  Note:      Shared quota (e.g., Google Drive + Gmail + Photos).");
        }
        Ok(())
    }
}

/// Shows health status for one provider or all providers.
pub(crate) async fn cmd_provider_health(
    config_path: &Path,
    id: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let (registry, mut items) = load_registry(&cfg, &store, &http);

    let mut active = Vec::new();
    for desc in registry.descriptors()? {
        if let Some(filter) = id
            && desc.id.as_str() != filter
        {
            continue;
        }
        let health = registry.get(&desc.id)?.health().await;
        active.push(ProviderListItem {
            id: desc.id.to_string(),
            display_name: desc.display_name,
            kind: desc.kind.to_string(),
            location: desc.location,
            health,
        });
    }
    if let Some(filter) = id {
        items.retain(|i| i.id == filter);
    }
    active.append(&mut items);
    active.sort_by(|a, b| a.id.cmp(&b.id));

    if active.is_empty()
        && let Some(filter) = id
    {
        return Err(DriveQuiltError::UnknownProvider {
            provider: filter.to_owned(),
        });
    }

    if json {
        write_json(&active)
    } else {
        for p in active {
            write_stdout(&format!("{:<16} {:<12} {:?}", p.id, p.kind, p.health));
        }
        Ok(())
    }
}

/// Reports combined storage summary honestly, avoiding double-counting shared remote identities.
pub(crate) async fn cmd_storage_summary(config_path: &Path, json: bool) -> DriveQuiltResult<()> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let (registry, unavailable) = load_registry(&cfg, &store, &http);

    let mut entries = Vec::new();
    let mut seen_drive_perms = BTreeSet::new();
    let mut est_total: u64 = 0;
    let mut est_used: u64 = 0;
    let mut est_avail: u64 = 0;
    let mut incomplete = !unavailable.is_empty();

    for desc in registry.descriptors()? {
        let provider = registry.get(&desc.id)?;
        let quota = provider.quota().await.unwrap_or_default();
        let mut dedup = false;
        if let Some(gd) = cfg.find_gdrive(&desc.id)
            && let Some(perm) = &gd.remote_permission_id
            && !seen_drive_perms.insert(perm.clone())
        {
            dedup = true;
        }
        if quota.status != QuotaStatus::Available {
            incomplete = true;
        } else if !dedup {
            est_total = est_total.saturating_add(quota.total_bytes.unwrap_or(0));
            est_used = est_used.saturating_add(quota.used_bytes.unwrap_or(0));
            est_avail = est_avail.saturating_add(quota.available_bytes.unwrap_or(0));
        }
        entries.push(SummaryEntry {
            id: desc.id.to_string(),
            kind: desc.kind.to_string(),
            quota,
            deduplicated_shared_account: dedup,
        });
    }

    if json {
        write_json(&serde_json::json!({
            "estimated_total_bytes": est_total,
            "estimated_used_bytes": est_used,
            "estimated_available_bytes": est_avail,
            "is_incomplete_estimate": incomplete,
            "providers": entries,
            "unavailable_count": unavailable.len(),
        }))
    } else {
        write_stdout(&format!(
            "Combined Storage Summary{}",
            if incomplete {
                " (incomplete estimate)"
            } else {
                ""
            }
        ));
        write_stdout(&format!("  Total:     {est_total} bytes"));
        write_stdout(&format!("  Used:      {est_used} bytes"));
        write_stdout(&format!("  Available: {est_avail} bytes"));
        for e in entries {
            let note = if e.deduplicated_shared_account {
                " [shared identity — excluded from sum]"
            } else if e.quota.status != QuotaStatus::Available {
                " [quota unknown/unlimited]"
            } else {
                ""
            };
            write_stdout(&format!(
                "  - {:<14} {:<12} total={} used={} avail={}{note}",
                e.id,
                e.kind,
                fmt_opt_bytes(e.quota.total_bytes),
                fmt_opt_bytes(e.quota.used_bytes),
                fmt_opt_bytes(e.quota.available_bytes)
            ));
        }
        Ok(())
    }
}

fn fmt_opt_bytes(val: Option<u64>) -> String {
    val.map_or_else(|| "unknown".to_owned(), |b| format!("{b} B"))
}
