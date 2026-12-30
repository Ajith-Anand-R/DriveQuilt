//! High-level client-side authenticated encryption vault API.

use std::fmt;
use std::io::{Read, Seek, Write};

use secrecy::{ExposeSecret, SecretString};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::chunked::{
    DEFAULT_CHUNK_SIZE, DecryptedChunk, DecryptionSummary, EncryptionSummary, decrypt_chunk,
    decrypt_stream, encrypt_stream, verify_stream,
};
use crate::error::{CryptoError, CryptoResult};
use crate::header::{VaultHeader, WrappedKey, build_passphrase_wrap_aad};
use crate::kdf::{Argon2Params, KeyMaterial, derive_kek, generate_salt, unwrap_key, wrap_key};
use crate::recovery::{RecoveryKey, verify_recovery_key};

/// Unlocked client-side encryption vault holding the zeroized 256-bit DEK.
///
/// Dropping [`CryptoVault`] automatically zeroizes the DEK from memory.
pub struct CryptoVault {
    header: VaultHeader,
    dek: KeyMaterial,
}

impl fmt::Debug for CryptoVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CryptoVault")
            .field("header", &self.header)
            .field("dek", &"[REDACTED]")
            .finish()
    }
}

impl CryptoVault {
    /// Initialize a new vault using OWASP-recommended default Argon2id parameters.
    pub fn init(passphrase: &SecretString) -> CryptoResult<(Self, VaultHeader)> {
        Self::init_with_params(passphrase, Argon2Params::owasp_default())
    }

    /// Initialize a new vault using explicit Argon2id parameters.
    pub fn init_with_params(
        passphrase: &SecretString,
        params: Argon2Params,
    ) -> CryptoResult<(Self, VaultHeader)> {
        ensure_non_empty_passphrase(passphrase)?;
        params.validate_structural()?;

        let vault_id = Uuid::new_v4();
        let salt = generate_salt()?;
        let dek = KeyMaterial::generate()?;
        let kek = derive_kek(passphrase.expose_secret().as_bytes(), &salt, &params)?;
        let aad = build_passphrase_wrap_aad(
            crate::header::VAULT_FORMAT_VERSION,
            &vault_id,
            &params,
            &salt,
        );
        let (nonce, ciphertext) = wrap_key(&kek, &dek, &aad)?;

        let header = VaultHeader::new(
            vault_id,
            params,
            salt,
            WrappedKey { nonce, ciphertext },
            None,
            OffsetDateTime::now_utc(),
        );
        Ok((
            Self {
                header: header.clone(),
                dek,
            },
            header,
        ))
    }

    /// Initialize a new vault together with an independent offline recovery key.
    pub fn init_with_recovery(
        passphrase: &SecretString,
        params: Argon2Params,
    ) -> CryptoResult<(Self, VaultHeader, RecoveryKey)> {
        let (mut vault, _header) = Self::init_with_params(passphrase, params)?;
        let (recovery_key, header) = vault.enable_recovery_key()?;
        Ok((vault, header, recovery_key))
    }

    /// Unlock an existing vault using its header and user passphrase.
    pub fn unlock(header: &VaultHeader, passphrase: &SecretString) -> CryptoResult<Self> {
        header.validate_structural()?;
        let kek = derive_kek(
            passphrase.expose_secret().as_bytes(),
            &header.salt,
            &header.kdf,
        )?;
        let aad = header.passphrase_wrap_aad();
        let dek = unwrap_key(
            &kek,
            &header.wrapped_dek.nonce,
            &header.wrapped_dek.ciphertext,
            &aad,
        )
        .map_err(|_| CryptoError::InvalidPassphrase)?;

        Ok(Self {
            header: header.clone(),
            dek,
        })
    }

    /// Unlock an existing vault using its header and offline recovery key.
    pub fn unlock_with_recovery(
        header: &VaultHeader,
        recovery_key: &RecoveryKey,
    ) -> CryptoResult<Self> {
        header.validate_structural()?;
        let wrapped = header
            .recovery_wrapped_dek
            .as_ref()
            .ok_or(CryptoError::RecoveryNotConfigured)?;
        let dek = recovery_key.unwrap_dek(wrapped, &header.vault_id, header.version)?;

        Ok(Self {
            header: header.clone(),
            dek,
        })
    }

    /// Verify that `passphrase` unlocks `header` without returning or exposing the DEK.
    pub fn verify_header(header: &VaultHeader, passphrase: &SecretString) -> CryptoResult<bool> {
        header.validate_structural()?;
        let kek = derive_kek(
            passphrase.expose_secret().as_bytes(),
            &header.salt,
            &header.kdf,
        )?;
        let aad = header.passphrase_wrap_aad();
        match unwrap_key(
            &kek,
            &header.wrapped_dek.nonce,
            &header.wrapped_dek.ciphertext,
            &aad,
        ) {
            Ok(_dek) => Ok(true),
            Err(CryptoError::AuthenticationFailed) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Verify that `recovery_key` unlocks `header` without returning or exposing the DEK.
    pub fn verify_recovery_key(
        header: &VaultHeader,
        recovery_key: &RecoveryKey,
    ) -> CryptoResult<bool> {
        verify_recovery_key(header, recovery_key)
    }

    /// Return the current vault header snapshot.
    #[must_use]
    pub const fn header(&self) -> &VaultHeader {
        &self.header
    }

    /// Return the unique vault identifier.
    #[must_use]
    pub const fn vault_id(&self) -> Uuid {
        self.header.vault_id
    }

    /// Generate and attach an offline recovery key, returning it for mandatory
    /// user backup along with the updated header.
    pub fn enable_recovery_key(&mut self) -> CryptoResult<(RecoveryKey, VaultHeader)> {
        let recovery_key = RecoveryKey::generate()?;
        let wrapped =
            recovery_key.wrap_dek(&self.dek, &self.header.vault_id, self.header.version)?;
        self.header.recovery_wrapped_dek = Some(wrapped);
        Ok((recovery_key, self.header.clone()))
    }

    /// Replace the vault passphrase by re-wrapping the existing DEK with a fresh
    /// salt and nonce. Existing encrypted files do not need to be re-encrypted.
    ///
    /// An existing offline recovery key remains valid across passphrase rotation.
    pub fn change_passphrase(
        &mut self,
        old_passphrase: &SecretString,
        new_passphrase: &SecretString,
    ) -> CryptoResult<VaultHeader> {
        self.change_passphrase_with_params(old_passphrase, new_passphrase, self.header.kdf)
    }

    /// Replace the vault passphrase and update Argon2id parameters by re-wrapping
    /// the existing DEK without re-encrypting stored files.
    pub fn change_passphrase_with_params(
        &mut self,
        old_passphrase: &SecretString,
        new_passphrase: &SecretString,
        new_params: Argon2Params,
    ) -> CryptoResult<VaultHeader> {
        if !Self::verify_header(&self.header, old_passphrase)? {
            return Err(CryptoError::InvalidPassphrase);
        }
        ensure_non_empty_passphrase(new_passphrase)?;
        new_params.validate_structural()?;

        let new_salt = generate_salt()?;
        let new_kek = derive_kek(
            new_passphrase.expose_secret().as_bytes(),
            &new_salt,
            &new_params,
        )?;
        let new_aad = build_passphrase_wrap_aad(
            self.header.version,
            &self.header.vault_id,
            &new_params,
            &new_salt,
        );
        let (nonce, ciphertext) = wrap_key(&new_kek, &self.dek, &new_aad)?;

        self.header.kdf = new_params;
        self.header.salt = new_salt;
        self.header.wrapped_dek = WrappedKey { nonce, ciphertext };
        Ok(self.header.clone())
    }

    /// Encrypt a stream from `reader` into `writer` using the default 64 KiB chunk size.
    pub fn encrypt_reader_to_writer<R: Read, W: Write>(
        &self,
        file_id: Uuid,
        reader: &mut R,
        writer: &mut W,
    ) -> CryptoResult<EncryptionSummary> {
        self.encrypt_reader_to_writer_with_chunk_size(file_id, DEFAULT_CHUNK_SIZE, reader, writer)
    }

    /// Encrypt a stream from `reader` into `writer` using an explicit plaintext chunk size.
    pub fn encrypt_reader_to_writer_with_chunk_size<R: Read, W: Write>(
        &self,
        file_id: Uuid,
        chunk_size: u32,
        reader: &mut R,
        writer: &mut W,
    ) -> CryptoResult<EncryptionSummary> {
        encrypt_stream(&self.dek, file_id, chunk_size, reader, writer)
    }

    /// Authenticate and decrypt an encrypted stream from `reader` into `writer`.
    pub fn decrypt_reader_to_writer<R: Read, W: Write>(
        &self,
        reader: &mut R,
        writer: &mut W,
    ) -> CryptoResult<DecryptionSummary> {
        decrypt_stream(&self.dek, None, reader, writer)
    }

    /// Authenticate and decrypt an encrypted stream, additionally asserting
    /// that its header `file_id` matches `expected_file_id`.
    pub fn decrypt_reader_to_writer_for_file<R: Read, W: Write>(
        &self,
        expected_file_id: Uuid,
        reader: &mut R,
        writer: &mut W,
    ) -> CryptoResult<DecryptionSummary> {
        decrypt_stream(&self.dek, Some(expected_file_id), reader, writer)
    }

    /// Verify authenticity and structural completeness of an encrypted stream
    /// without emitting plaintext bytes.
    pub fn verify_encrypted_stream<R: Read>(
        &self,
        reader: &mut R,
    ) -> CryptoResult<DecryptionSummary> {
        verify_stream(&self.dek, None, reader)
    }

    /// Seek directly to `chunk_index` and decrypt a single authenticated chunk.
    pub fn decrypt_chunk<R: Read + Seek>(
        &self,
        reader: &mut R,
        chunk_index: u64,
    ) -> CryptoResult<DecryptedChunk> {
        decrypt_chunk(&self.dek, None, reader, chunk_index)
    }

    /// Seek directly to `chunk_index`, assert `expected_file_id`, and decrypt a
    /// single authenticated chunk.
    pub fn decrypt_chunk_for_file<R: Read + Seek>(
        &self,
        expected_file_id: Uuid,
        reader: &mut R,
        chunk_index: u64,
    ) -> CryptoResult<DecryptedChunk> {
        decrypt_chunk(&self.dek, Some(expected_file_id), reader, chunk_index)
    }
}

fn ensure_non_empty_passphrase(passphrase: &SecretString) -> CryptoResult<()> {
    if passphrase.expose_secret().is_empty() {
        return Err(CryptoError::EmptyPassphrase);
    }
    Ok(())
}
