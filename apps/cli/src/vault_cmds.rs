//! Client-side encrypted vault CLI handlers backed by `drivequilt_crypto`
//! (`XChaCha20-Poly1305` chunked AEAD + `Argon2id` + offline recovery key).
//!
//! Original files are never modified or deleted on encrypt/decrypt failures.
//! Passphrases and recovery keys are never written to disk or logged.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use drivequilt_auth::prompt_secret;
use drivequilt_core::{DriveQuiltError, DriveQuiltResult};
use drivequilt_crypto::{Argon2Params, CryptoVault, RecoveryKey, SecretString, VaultHeader};
use serde::Serialize;

const HEADER_FILENAME: &str = "vault.dqvault.json";
const DATA_DIRNAME: &str = "data";
const ENCRYPTED_EXT: &str = ".dqenc";

#[derive(Serialize)]
struct VaultInitReport {
    vault_dir: String,
    vault_id: String,
    header_path: String,
    recovery_enabled: bool,
    recovery_key: Option<String>,
    warning: &'static str,
}

#[derive(Serialize)]
struct VaultStatusReport {
    vault_dir: String,
    vault_id: String,
    version: u16,
    recovery_enabled: bool,
    kdf_mem_kib: u32,
    kdf_iterations: u32,
    kdf_parallelism: u32,
    encrypted_file_count: usize,
    encrypted_total_bytes: u64,
}

#[derive(Serialize)]
struct VaultFileEntry {
    name: String,
    path: String,
    size_bytes: u64,
}

#[derive(Serialize)]
struct VaultOpReport {
    operation: &'static str,
    vault_id: String,
    source: String,
    destination: Option<String>,
    plaintext_bytes: u64,
    ciphertext_bytes: u64,
    chunks: u64,
    verified: bool,
}

fn crypto_err(err: &drivequilt_crypto::CryptoError) -> DriveQuiltError {
    DriveQuiltError::Internal(err.to_string())
}

fn header_path_for(vault_dir: &Path) -> PathBuf {
    vault_dir.join(HEADER_FILENAME)
}

fn data_dir_for(vault_dir: &Path) -> PathBuf {
    vault_dir.join(DATA_DIRNAME)
}

fn load_header(vault_dir: &Path) -> DriveQuiltResult<VaultHeader> {
    let hp = header_path_for(vault_dir);
    let raw =
        std::fs::read_to_string(&hp).map_err(|e| DriveQuiltError::io("read vault header", &e))?;
    VaultHeader::from_json(&raw).map_err(|e| crypto_err(&e))
}

fn read_secret_from_env_or_prompt(
    env_name: Option<&str>,
    prompt: &str,
) -> DriveQuiltResult<SecretString> {
    if let Some(var) = env_name {
        let val = std::env::var(var).map_err(|_| DriveQuiltError::InvalidConfig {
            reason: format!("environment variable '{var}' is not set"),
        })?;
        return Ok(SecretString::from(val));
    }
    prompt_secret(prompt).map_err(|e| DriveQuiltError::Internal(e.to_string()))
}

fn resolve_encrypted_path(vault_dir: &Path, input: &str) -> PathBuf {
    let p = Path::new(input);
    if p.is_absolute() || p.exists() {
        return p.to_path_buf();
    }
    let direct = data_dir_for(vault_dir).join(input);
    if direct.exists() {
        return direct;
    }
    data_dir_for(vault_dir).join(format!("{input}{ENCRYPTED_EXT}"))
}

fn list_encrypted_files(vault_dir: &Path) -> DriveQuiltResult<Vec<VaultFileEntry>> {
    let dd = data_dir_for(vault_dir);
    if !dd.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let rd = std::fs::read_dir(&dd).map_err(|e| DriveQuiltError::io("list vault data", &e))?;
    for entry in rd {
        let entry = entry.map_err(|e| DriveQuiltError::io("read vault dir entry", &e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(ENCRYPTED_EXT) {
            continue;
        }
        let size_bytes = entry.metadata().map_or(0, |m| m.len());
        out.push(VaultFileEntry {
            name,
            path: path.display().to_string(),
            size_bytes,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub(crate) fn cmd_vault_init(
    vault_dir: &Path,
    passphrase_env: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let hp = header_path_for(vault_dir);
    if hp.exists() {
        return Err(DriveQuiltError::AlreadyExists {
            path: hp.display().to_string(),
        });
    }
    std::fs::create_dir_all(data_dir_for(vault_dir))
        .map_err(|e| DriveQuiltError::io("create vault directory", &e))?;

    let passphrase = read_secret_from_env_or_prompt(passphrase_env, "New vault passphrase: ")?;
    let (vault, header, recovery_key) =
        CryptoVault::init_with_recovery(&passphrase, Argon2Params::owasp_default())
            .map_err(|e| crypto_err(&e))?;
    let json_hdr = header.to_json().map_err(|e| crypto_err(&e))?;
    std::fs::write(&hp, json_hdr).map_err(|e| DriveQuiltError::io("write vault header", &e))?;

    let grouped_recovery = {
        use secrecy::ExposeSecret;
        recovery_key.export_grouped().expose_secret().to_owned()
    };
    let report = VaultInitReport {
        vault_dir: vault_dir.display().to_string(),
        vault_id: vault.vault_id().to_string(),
        header_path: hp.display().to_string(),
        recovery_enabled: true,
        recovery_key: Some(grouped_recovery),
        warning: "Save this offline recovery key now. It cannot be retrieved later.",
    };
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Created vault {} at {}\nOffline Recovery Key: {}\n{}",
            report.vault_id,
            report.header_path,
            report.recovery_key.as_deref().unwrap_or(""),
            report.warning
        ));
        Ok(())
    }
}

pub(crate) fn cmd_vault_status(vault_dir: &Path, json: bool) -> DriveQuiltResult<()> {
    let header = load_header(vault_dir)?;
    let files = list_encrypted_files(vault_dir)?;
    let total_bytes: u64 = files.iter().map(|f| f.size_bytes).sum();
    let report = VaultStatusReport {
        vault_dir: vault_dir.display().to_string(),
        vault_id: header.vault_id.to_string(),
        version: header.version,
        recovery_enabled: header.recovery_wrapped_dek.is_some(),
        kdf_mem_kib: header.kdf.mem_kib,
        kdf_iterations: header.kdf.iterations,
        kdf_parallelism: header.kdf.parallelism,
        encrypted_file_count: files.len(),
        encrypted_total_bytes: total_bytes,
    };
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Vault {} (v{}) — {} encrypted file(s), {} bytes, recovery={}",
            report.vault_id,
            report.version,
            report.encrypted_file_count,
            report.encrypted_total_bytes,
            report.recovery_enabled
        ));
        Ok(())
    }
}

pub(crate) fn cmd_vault_list(vault_dir: &Path, json: bool) -> DriveQuiltResult<()> {
    let _ = load_header(vault_dir)?;
    let files = list_encrypted_files(vault_dir)?;
    if json {
        return crate::cloud_cmds::write_json(&files);
    }
    if files.is_empty() {
        crate::cloud_cmds::write_stdout("Vault contains no encrypted files yet.");
        return Ok(());
    }
    for f in files {
        crate::cloud_cmds::write_stdout(&format!("{} ({} bytes)", f.name, f.size_bytes));
    }
    Ok(())
}

pub(crate) fn cmd_vault_encrypt(
    vault_dir: &Path,
    input_file: &Path,
    name_override: Option<&str>,
    passphrase_env: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let header = load_header(vault_dir)?;
    let passphrase = read_secret_from_env_or_prompt(passphrase_env, "Vault passphrase: ")?;
    let vault = CryptoVault::unlock(&header, &passphrase).map_err(|e| crypto_err(&e))?;

    let base_name = name_override.map_or_else(
        || {
            input_file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file.bin")
                .to_owned()
        },
        str::to_owned,
    );
    let data_dir = data_dir_for(vault_dir);
    std::fs::create_dir_all(&data_dir).map_err(|e| DriveQuiltError::io("create vault data", &e))?;
    let dst = data_dir.join(format!("{base_name}{ENCRYPTED_EXT}"));
    if dst.exists() {
        return Err(DriveQuiltError::AlreadyExists {
            path: dst.display().to_string(),
        });
    }
    let stage = data_dir.join(format!("{base_name}.dqenc.part"));

    let enc_summary = (|| -> DriveQuiltResult<_> {
        let mut reader = BufReader::new(
            File::open(input_file).map_err(|e| DriveQuiltError::io("open plaintext input", &e))?,
        );
        let mut writer = BufWriter::new(
            File::create(&stage).map_err(|e| DriveQuiltError::io("create encrypted stage", &e))?,
        );
        let file_id = drivequilt_core::AccountId::new();
        let file_uuid =
            uuid::Uuid::parse_str(&file_id.to_string()).unwrap_or_else(|_| uuid::Uuid::new_v4());
        let sum = vault
            .encrypt_reader_to_writer(file_uuid, &mut reader, &mut writer)
            .map_err(|e| crypto_err(&e))?;
        writer
            .flush()
            .map_err(|e| DriveQuiltError::io("flush encrypted stage", &e))?;
        drop(writer);

        // Verify the staged ciphertext completely before committing.
        let mut vr = BufReader::new(
            File::open(&stage).map_err(|e| DriveQuiltError::io("reopen encrypted stage", &e))?,
        );
        let _ = vault
            .verify_encrypted_stream(&mut vr)
            .map_err(|e| crypto_err(&e))?;
        std::fs::rename(&stage, &dst)
            .map_err(|e| DriveQuiltError::io("commit encrypted file", &e))?;
        Ok(sum)
    })();

    let summary = match enc_summary {
        Ok(s) => s,
        Err(err) => {
            if stage.exists()
                && let Err(rm_err) = std::fs::remove_file(&stage)
            {
                tracing::warn!(error = %rm_err, "failed to clean up encryption stage");
            }
            return Err(err);
        }
    };

    let report = VaultOpReport {
        operation: "encrypt",
        vault_id: vault.vault_id().to_string(),
        source: input_file.display().to_string(),
        destination: Some(dst.display().to_string()),
        plaintext_bytes: summary.plaintext_bytes,
        ciphertext_bytes: summary.ciphertext_bytes,
        chunks: summary.chunk_count,
        verified: true,
    };
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Encrypted and verified {} -> {} ({} bytes -> {} bytes, {} chunk(s))",
            report.source,
            dst.display(),
            report.plaintext_bytes,
            report.ciphertext_bytes,
            report.chunks
        ));
        Ok(())
    }
}

pub(crate) fn cmd_vault_decrypt(
    vault_dir: &Path,
    encrypted_input: &str,
    output_file: &Path,
    passphrase_env: Option<&str>,
    recovery_key_env: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let header = load_header(vault_dir)?;
    let vault = if let Some(rk_var) = recovery_key_env {
        let raw = std::env::var(rk_var).map_err(|_| DriveQuiltError::InvalidConfig {
            reason: format!("environment variable '{rk_var}' is not set"),
        })?;
        let rk = RecoveryKey::parse(&raw).map_err(|e| crypto_err(&e))?;
        CryptoVault::unlock_with_recovery(&header, &rk).map_err(|e| crypto_err(&e))?
    } else {
        let passphrase = read_secret_from_env_or_prompt(passphrase_env, "Vault passphrase: ")?;
        CryptoVault::unlock(&header, &passphrase).map_err(|e| crypto_err(&e))?
    };

    if output_file.exists() {
        return Err(DriveQuiltError::AlreadyExists {
            path: output_file.display().to_string(),
        });
    }
    let src_path = resolve_encrypted_path(vault_dir, encrypted_input);
    if let Some(parent) = output_file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| DriveQuiltError::io("create decrypt output parent", &e))?;
    }
    let stage = output_file.with_file_name(format!(
        "{}.dqdec-part",
        output_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("output")
    ));

    let dec_res = (|| -> DriveQuiltResult<_> {
        let mut reader = BufReader::new(
            File::open(&src_path).map_err(|e| DriveQuiltError::io("open encrypted file", &e))?,
        );
        let mut writer = BufWriter::new(
            File::create(&stage).map_err(|e| DriveQuiltError::io("create decrypt stage", &e))?,
        );
        let sum = vault
            .decrypt_reader_to_writer(&mut reader, &mut writer)
            .map_err(|e| crypto_err(&e))?;
        writer
            .flush()
            .map_err(|e| DriveQuiltError::io("flush decrypt stage", &e))?;
        drop(writer);
        std::fs::rename(&stage, output_file)
            .map_err(|e| DriveQuiltError::io("commit decrypted file", &e))?;
        Ok(sum)
    })();

    let summary = match dec_res {
        Ok(s) => s,
        Err(err) => {
            if stage.exists()
                && let Err(rm_err) = std::fs::remove_file(&stage)
            {
                tracing::warn!(error = %rm_err, "failed to clean up decryption stage");
            }
            return Err(err);
        }
    };

    let report = VaultOpReport {
        operation: if recovery_key_env.is_some() {
            "recover"
        } else {
            "decrypt"
        },
        vault_id: vault.vault_id().to_string(),
        source: src_path.display().to_string(),
        destination: Some(output_file.display().to_string()),
        plaintext_bytes: summary.plaintext_bytes,
        ciphertext_bytes: summary.ciphertext_bytes,
        chunks: summary.chunk_count,
        verified: true,
    };
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Decrypted and verified {} -> {} ({} bytes)",
            src_path.display(),
            output_file.display(),
            report.plaintext_bytes
        ));
        Ok(())
    }
}

pub(crate) fn cmd_vault_verify(
    vault_dir: &Path,
    encrypted_input: &str,
    passphrase_env: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let header = load_header(vault_dir)?;
    let passphrase = read_secret_from_env_or_prompt(passphrase_env, "Vault passphrase: ")?;
    let vault = CryptoVault::unlock(&header, &passphrase).map_err(|e| crypto_err(&e))?;
    let src_path = resolve_encrypted_path(vault_dir, encrypted_input);
    let mut reader = BufReader::new(
        File::open(&src_path).map_err(|e| DriveQuiltError::io("open encrypted file", &e))?,
    );
    let summary = vault
        .verify_encrypted_stream(&mut reader)
        .map_err(|e| crypto_err(&e))?;
    let report = VaultOpReport {
        operation: "verify",
        vault_id: vault.vault_id().to_string(),
        source: src_path.display().to_string(),
        destination: None,
        plaintext_bytes: summary.plaintext_bytes,
        ciphertext_bytes: summary.ciphertext_bytes,
        chunks: summary.chunk_count,
        verified: true,
    };
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Verified intact ciphertext: {} ({} bytes plaintext, {} chunk(s))",
            src_path.display(),
            report.plaintext_bytes,
            report.chunks
        ));
        Ok(())
    }
}

/// Rotates a vault's passphrase atomically without re-encrypting stored files.
pub(crate) fn cmd_vault_rotate_passphrase(
    vault_dir: &Path,
    old_passphrase_env: Option<&str>,
    new_passphrase_env: Option<&str>,
    json: bool,
) -> DriveQuiltResult<()> {
    let hp = header_path_for(vault_dir);
    let header = load_header(vault_dir)?;
    let old_pw = read_secret_from_env_or_prompt(old_passphrase_env, "Current vault passphrase: ")?;
    let new_pw = read_secret_from_env_or_prompt(new_passphrase_env, "New vault passphrase: ")?;
    let mut vault = CryptoVault::unlock(&header, &old_pw).map_err(|e| crypto_err(&e))?;
    let new_header = vault
        .change_passphrase(&old_pw, &new_pw)
        .map_err(|e| crypto_err(&e))?;
    let serialized = new_header.to_json().map_err(|e| crypto_err(&e))?;
    let stage = vault_dir.join(format!("{HEADER_FILENAME}.part"));
    std::fs::write(&stage, serialized)
        .map_err(|e| DriveQuiltError::io("write rotated vault header", &e))?;
    std::fs::rename(&stage, &hp)
        .map_err(|e| DriveQuiltError::io("commit rotated vault header", &e))?;
    let report = serde_json::json!({
        "vault_id": vault.vault_id().to_string(),
        "passphrase_rotated": true,
        "files_reencrypted": false,
    });
    if json {
        crate::cloud_cmds::write_json(&report)
    } else {
        crate::cloud_cmds::write_stdout(&format!(
            "Rotated passphrase for vault {} (existing encrypted files did not need re-encryption).",
            vault.vault_id()
        ));
        Ok(())
    }
}
