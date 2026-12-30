//! Async backend bridge for Client-Side Encryption Vaults (`drivequilt_crypto`).
//!
//! Unlocked vault keys live strictly in memory inside `Arc<CryptoVault>` and are
//! automatically zeroized when locked or dropped. Original files are never altered.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write as _};
use std::path::PathBuf;
use std::sync::Arc;

use drivequilt_crypto::{Argon2Params, CryptoVault, RecoveryKey, SecretString, VaultHeader};
use secrecy::ExposeSecret;

const HEADER_FILENAME: &str = "vault.dqvault.json";
const DATA_DIRNAME: &str = "data";
const ENCRYPTED_EXT: &str = ".dqenc";

/// View model describing one encrypted file inside the vault directory.
#[derive(Debug, Clone)]
pub(crate) struct VaultEntryView {
    /// Filename ending in `.dqenc`.
    pub(crate) name: String,
    /// Full local path.
    pub(crate) path: PathBuf,
    /// Ciphertext size on disk.
    pub(crate) size_bytes: u64,
}

/// Non-secret vault status snapshot.
#[derive(Debug, Clone)]
pub(crate) struct VaultStatusView {
    /// Vault directory path.
    pub(crate) vault_dir: PathBuf,
    /// Unique vault ID.
    pub(crate) vault_id: String,
    /// Whether an offline recovery key is enabled.
    pub(crate) recovery_enabled: bool,
    /// Encrypted files inside `<vault_dir>/data`.
    pub(crate) files: Vec<VaultEntryView>,
}

/// Result of unlocking or creating a vault.
#[derive(Debug, Clone)]
pub(crate) struct VaultUnlockResult {
    /// In-memory unlocked vault handle (zeroized on drop).
    pub(crate) vault: Arc<CryptoVault>,
    /// Public non-secret vault status.
    pub(crate) status: VaultStatusView,
    /// One-time offline recovery key (only populated immediately after creation).
    pub(crate) recovery_key_once: Option<String>,
}

fn load_header(vault_dir: &std::path::Path) -> Result<VaultHeader, String> {
    let raw = std::fs::read_to_string(vault_dir.join(HEADER_FILENAME))
        .map_err(|e| format!("Could not read vault header: {e}"))?;
    VaultHeader::from_json(&raw).map_err(|e| format!("Invalid vault header: {e}"))
}

fn list_entries(vault_dir: &std::path::Path) -> Vec<VaultEntryView> {
    let dd = vault_dir.join(DATA_DIRNAME);
    let Ok(rd) = std::fs::read_dir(&dd) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(ENCRYPTED_EXT) {
            out.push(VaultEntryView {
                name,
                size_bytes: entry.metadata().map_or(0, |m| m.len()),
                path: p,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Creates a brand new encrypted vault inside `vault_dir` with an offline recovery key.
pub(crate) async fn create_vault(
    vault_dir: PathBuf,
    passphrase: String,
) -> Result<VaultUnlockResult, String> {
    tokio::task::spawn_blocking(move || {
        let hp = vault_dir.join(HEADER_FILENAME);
        if hp.exists() {
            return Err("A vault already exists in this folder.".to_owned());
        }
        std::fs::create_dir_all(vault_dir.join(DATA_DIRNAME))
            .map_err(|e| format!("Could not create vault folder: {e}"))?;
        let secret = SecretString::from(passphrase);
        let (vault, header, rk) =
            CryptoVault::init_with_recovery(&secret, Argon2Params::owasp_default())
                .map_err(|e| e.to_string())?;
        let json = header.to_json().map_err(|e| e.to_string())?;
        std::fs::write(&hp, json).map_err(|e| format!("Could not save vault header: {e}"))?;
        let recovery_key_once = rk.export_grouped().expose_secret().to_owned();
        let status = VaultStatusView {
            vault_id: vault.vault_id().to_string(),
            recovery_enabled: true,
            files: Vec::new(),
            vault_dir,
        };
        Ok(VaultUnlockResult {
            vault: Arc::new(vault),
            status,
            recovery_key_once: Some(recovery_key_once),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Unlocks an existing vault using either a passphrase or an offline recovery key.
pub(crate) async fn unlock_vault(
    vault_dir: PathBuf,
    secret_input: String,
    use_recovery_key: bool,
) -> Result<VaultUnlockResult, String> {
    tokio::task::spawn_blocking(move || {
        let header = load_header(&vault_dir)?;
        let vault = if use_recovery_key {
            let rk = RecoveryKey::parse(&secret_input).map_err(|e| e.to_string())?;
            CryptoVault::unlock_with_recovery(&header, &rk).map_err(|e| e.to_string())?
        } else {
            let secret = SecretString::from(secret_input);
            CryptoVault::unlock(&header, &secret).map_err(|e| e.to_string())?
        };
        let status = VaultStatusView {
            vault_id: vault.vault_id().to_string(),
            recovery_enabled: header.recovery_wrapped_dek.is_some(),
            files: list_entries(&vault_dir),
            vault_dir,
        };
        Ok(VaultUnlockResult {
            vault: Arc::new(vault),
            status,
            recovery_key_once: None,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Encrypts `input_file` into the unlocked vault and verifies full AEAD integrity before commit.
pub(crate) async fn encrypt_file_into_vault(
    vault: Arc<CryptoVault>,
    vault_dir: PathBuf,
    input_file: PathBuf,
) -> Result<(String, VaultStatusView), String> {
    tokio::task::spawn_blocking(move || {
        let name = input_file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid filename.".to_owned())?
            .to_owned();
        let data_dir = vault_dir.join(DATA_DIRNAME);
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let dst = data_dir.join(format!("{name}{ENCRYPTED_EXT}"));
        if dst.exists() {
            return Err(format!("'{name}{ENCRYPTED_EXT}' already exists in vault."));
        }
        let stage = data_dir.join(format!("{name}.dqenc.part"));

        let res = (|| -> Result<_, String> {
            let mut reader = BufReader::new(File::open(&input_file).map_err(|e| e.to_string())?);
            let mut writer = BufWriter::new(File::create(&stage).map_err(|e| e.to_string())?);
            let fid = drivequilt_core::AccountId::new();
            let file_uuid = fid.to_string().parse().map_err(|e: _| format!("{e}"))?;
            let sum = vault
                .encrypt_reader_to_writer(file_uuid, &mut reader, &mut writer)
                .map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
            drop(writer);
            let mut vr = BufReader::new(File::open(&stage).map_err(|e| e.to_string())?);
            let _ = vault
                .verify_encrypted_stream(&mut vr)
                .map_err(|e| e.to_string())?;
            std::fs::rename(&stage, &dst).map_err(|e| e.to_string())?;
            Ok(sum)
        })();

        match res {
            Ok(sum) => {
                let status = VaultStatusView {
                    vault_id: vault.vault_id().to_string(),
                    recovery_enabled: vault.header().recovery_wrapped_dek.is_some(),
                    files: list_entries(&vault_dir),
                    vault_dir,
                };
                Ok((
                    format!(
                        "Encrypted & verified '{name}' ({} B → {} B). Original file untouched.",
                        sum.plaintext_bytes, sum.ciphertext_bytes
                    ),
                    status,
                ))
            }
            Err(err) => {
                let _ = std::fs::remove_file(&stage);
                Err(err)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Authenticates and decrypts an encrypted vault file to `output_file`.
pub(crate) async fn decrypt_vault_file(
    vault: Arc<CryptoVault>,
    encrypted_path: PathBuf,
    output_file: PathBuf,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        if output_file.exists() {
            return Err("Output file already exists; choose a different path.".to_owned());
        }
        let stage = output_file.with_file_name(format!(
            "{}.dqdec-part",
            output_file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("out")
        ));
        let res = (|| -> Result<_, String> {
            let mut reader =
                BufReader::new(File::open(&encrypted_path).map_err(|e| e.to_string())?);
            let mut writer = BufWriter::new(File::create(&stage).map_err(|e| e.to_string())?);
            let sum = vault
                .decrypt_reader_to_writer(&mut reader, &mut writer)
                .map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
            drop(writer);
            std::fs::rename(&stage, &output_file).map_err(|e| e.to_string())?;
            Ok(sum)
        })();
        match res {
            Ok(sum) => Ok(format!(
                "Decrypted & verified {} bytes → {}",
                sum.plaintext_bytes,
                output_file.display()
            )),
            Err(err) => {
                let _ = std::fs::remove_file(&stage);
                Err(format!("Decryption failed (file preserved): {err}"))
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Verifies integrity of an encrypted file without emitting plaintext.
pub(crate) async fn verify_vault_file(
    vault: Arc<CryptoVault>,
    encrypted_path: PathBuf,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let mut reader = BufReader::new(File::open(&encrypted_path).map_err(|e| e.to_string())?);
        let sum = vault
            .verify_encrypted_stream(&mut reader)
            .map_err(|e| format!("Integrity check failed: {e}"))?;
        Ok(format!(
            "Verified intact: {} bytes plaintext across {} chunk(s).",
            sum.plaintext_bytes, sum.chunk_count
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Rotates the vault passphrase by re-wrapping the existing DEK without re-encrypting files.
pub(crate) async fn change_vault_passphrase(
    vault_dir: PathBuf,
    old_passphrase: String,
    new_passphrase: String,
) -> Result<VaultUnlockResult, String> {
    tokio::task::spawn_blocking(move || {
        let hp = vault_dir.join(HEADER_FILENAME);
        let header = load_header(&vault_dir)?;
        let old_secret = SecretString::from(old_passphrase);
        let new_secret = SecretString::from(new_passphrase);
        let mut vault = CryptoVault::unlock(&header, &old_secret).map_err(|e| e.to_string())?;
        let new_header = vault
            .change_passphrase(&old_secret, &new_secret)
            .map_err(|e| e.to_string())?;
        let json = new_header.to_json().map_err(|e| e.to_string())?;
        let stage = vault_dir.join(format!("{HEADER_FILENAME}.part"));
        std::fs::write(&stage, json).map_err(|e| format!("Could not write new header: {e}"))?;
        std::fs::rename(&stage, &hp).map_err(|e| format!("Could not commit new header: {e}"))?;
        let status = VaultStatusView {
            vault_id: vault.vault_id().to_string(),
            recovery_enabled: new_header.recovery_wrapped_dek.is_some(),
            files: list_entries(&vault_dir),
            vault_dir,
        };
        Ok(VaultUnlockResult {
            vault: Arc::new(vault),
            status,
            recovery_key_once: None,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Uploads an already-encrypted `.dqenc` vault file straight to any connected storage provider.
pub(crate) async fn upload_encrypted_to_provider(
    encrypted_path: PathBuf,
    provider_id: String,
) -> Result<String, String> {
    let pid = drivequilt_core::ProviderId::new(provider_id.trim()).map_err(|e| e.to_string())?;
    let name = encrypted_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Invalid encrypted filename.".to_owned())?
        .to_owned();
    let rel = drivequilt_core::ProviderPath::parse(&name).map_err(|e| e.to_string())?;
    let (_cfg, registry, _) = crate::backend::load_runtime()?;
    let provider = registry.get(&pid).map_err(|e| e.to_string())?;
    let vp = drivequilt_core::VirtualPath::from_parts(&pid, &rel);
    let summary = drivequilt_storage::upload_local_file(
        &encrypted_path,
        drivequilt_storage::TransferEndpoint {
            provider: provider.as_ref(),
            path: &rel,
            label: &vp,
        },
        &drivequilt_core::TransferOptions {
            overwrite: drivequilt_core::OverwritePolicy::Fail,
            ..drivequilt_core::TransferOptions::default()
        },
        &tokio_util::sync::CancellationToken::new(),
        None,
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(format!(
        "Uploaded encrypted '{}' ({} bytes) → {}.",
        name, summary.bytes_transferred, vp
    ))
}
