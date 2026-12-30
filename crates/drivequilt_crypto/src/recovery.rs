//! Offline 256-bit recovery key generation, grouped base64 encoding, and DEK wrapping.
//!
//! Recovery keys are independent of the vault passphrase: rotating a passphrase
//! leaves an existing recovery key valid, and losing both the passphrase and
//! recovery key renders encrypted data permanently unrecoverable.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD as BASE64_NO_PAD;
use secrecy::SecretString;
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{CryptoError, CryptoResult};
use crate::header::{VaultHeader, WrappedKey, build_recovery_wrap_aad};
use crate::kdf::{KEY_LEN, KeyMaterial, unwrap_key, wrap_key};

/// Number of characters per visual group in an exported recovery key string.
const GROUP_SIZE: usize = 4;

/// Expected length of an unpadded standard base64 encoding of 32 bytes.
const ENCODED_KEY_LEN: usize = 43;

/// Offline 256-bit recovery key wrapped in zeroized memory with redacted `Debug`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey(KeyMaterial);

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey([REDACTED])")
    }
}

impl RecoveryKey {
    /// Generate a fresh random 256-bit recovery key from the OS CSPRNG.
    pub fn generate() -> CryptoResult<Self> {
        Ok(Self(KeyMaterial::generate()?))
    }

    /// Parse a recovery key from its grouped or ungrouped unpadded base64 representation.
    ///
    /// ASCII whitespace and `-` group separators are stripped before decoding.
    pub fn parse(encoded: &str) -> CryptoResult<Self> {
        let mut stripped = Zeroizing::new(String::with_capacity(encoded.len()));
        for ch in encoded.chars() {
            if ch == '-' || ch.is_ascii_whitespace() {
                continue;
            }
            if !ch.is_ascii() {
                return Err(CryptoError::InvalidRecoveryKey);
            }
            stripped.push(ch);
        }

        if stripped.len() != ENCODED_KEY_LEN {
            return Err(CryptoError::InvalidRecoveryKey);
        }

        let mut decoded = Zeroizing::new([0u8; KEY_LEN]);
        let written = BASE64_NO_PAD
            .decode_slice(stripped.as_bytes(), &mut *decoded)
            .map_err(|_| CryptoError::InvalidRecoveryKey)?;
        if written != KEY_LEN {
            return Err(CryptoError::InvalidRecoveryKey);
        }

        Ok(Self(KeyMaterial::from_zeroizing(decoded)))
    }

    /// Export this recovery key as a grouped base64 [`SecretString`] for offline backup.
    ///
    /// Standard unpadded base64 uses `A-Z`, `a-z`, `0-9`, `+`, and `/`, so `-`
    /// unambiguously separates groups of 4 characters.
    #[must_use]
    pub fn export_grouped(&self) -> SecretString {
        let mut raw_b64 = Zeroizing::new(String::with_capacity(ENCODED_KEY_LEN));
        BASE64_NO_PAD.encode_string(self.0.as_bytes(), &mut raw_b64);

        let mut grouped = Zeroizing::new(String::with_capacity(
            ENCODED_KEY_LEN + ENCODED_KEY_LEN / GROUP_SIZE,
        ));
        for (idx, ch) in raw_b64.chars().enumerate() {
            if idx > 0 && idx % GROUP_SIZE == 0 {
                grouped.push('-');
            }
            grouped.push(ch);
        }

        SecretString::from(std::mem::take(&mut *grouped))
    }

    /// Wrap a vault DEK independently of the passphrase.
    pub(crate) fn wrap_dek(
        &self,
        dek: &KeyMaterial,
        vault_id: &Uuid,
        version: u16,
    ) -> CryptoResult<WrappedKey> {
        let aad = build_recovery_wrap_aad(version, vault_id);
        let (nonce, ciphertext) = wrap_key(&self.0, dek, &aad)?;
        Ok(WrappedKey { nonce, ciphertext })
    }

    /// Unwrap a vault DEK using this recovery key.
    pub(crate) fn unwrap_dek(
        &self,
        wrapped: &WrappedKey,
        vault_id: &Uuid,
        version: u16,
    ) -> CryptoResult<KeyMaterial> {
        let aad = build_recovery_wrap_aad(version, vault_id);
        unwrap_key(&self.0, &wrapped.nonce, &wrapped.ciphertext, &aad)
            .map_err(|_| CryptoError::InvalidRecoveryKey)
    }
}

/// Verify that `recovery_key` matches the recovery-wrapped DEK in `header`
/// without exposing or returning the DEK.
pub fn verify_recovery_key(header: &VaultHeader, recovery_key: &RecoveryKey) -> CryptoResult<bool> {
    header.validate_structural()?;
    let wrapped = header
        .recovery_wrapped_dek
        .as_ref()
        .ok_or(CryptoError::RecoveryNotConfigured)?;
    match recovery_key.unwrap_dek(wrapped, &header.vault_id, header.version) {
        Ok(_dek) => Ok(true),
        Err(CryptoError::InvalidRecoveryKey) => Ok(false),
        Err(err) => Err(err),
    }
}
