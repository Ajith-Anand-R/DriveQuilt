//! Versioned, secret-redacting vault header with JSON and binary serialization.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{CryptoError, CryptoResult};
use crate::kdf::{Argon2Params, NONCE_LEN, SALT_LEN, WRAPPED_KEY_LEN};

/// Magic bytes identifying a `DriveQuilt` vault header.
pub const VAULT_HEADER_MAGIC: [u8; 8] = *b"DQVAULT\0";

/// Current `DriveQuilt` vault header format version.
pub const VAULT_FORMAT_VERSION: u16 = 1;

/// Fixed binary size of a vault header without a recovery-wrapped DEK.
const BASE_BINARY_LEN: usize =
    8 + 2 + 16 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN + 16 + 1;

/// Binary size of an encoded recovery-wrapped DEK block.
const RECOVERY_BINARY_LEN: usize = NONCE_LEN + WRAPPED_KEY_LEN;

/// Domain tag for passphrase-wrapped DEK associated data.
const PASS_WRAP_DOMAIN: &[u8] = b"dek-wrap-passphrase";

/// Domain tag for recovery-wrapped DEK associated data.
const RECOVERY_WRAP_DOMAIN: &[u8] = b"dek-wrap-recovery";

/// An `XChaCha20-Poly1305` wrapped 256-bit DEK and its 192-bit nonce.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedKey {
    /// 192-bit random nonce used to wrap the DEK.
    #[serde(with = "b64_array")]
    pub nonce: [u8; NONCE_LEN],
    /// Ciphertext (32 bytes) concatenated with `Poly1305` tag (16 bytes).
    #[serde(with = "b64_array")]
    pub ciphertext: [u8; WRAPPED_KEY_LEN],
}

impl fmt::Debug for WrappedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WrappedKey")
            .field("nonce", &"[REDACTED]")
            .field("ciphertext", &"[REDACTED]")
            .finish()
    }
}

/// Versioned vault header persisted alongside encrypted vault data.
///
/// Contains only public parameters, random salt, and AEAD-wrapped DEKs.
/// [`fmt::Debug`] and [`fmt::Display`] redact wrapped key material and salt bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultHeader {
    /// Format magic bytes (must equal [`VAULT_HEADER_MAGIC`]).
    #[serde(with = "b64_array")]
    pub magic: [u8; 8],
    /// Format version (must equal [`VAULT_FORMAT_VERSION`]).
    pub version: u16,
    /// Unique vault identifier bound into DEK-wrap associated data.
    pub vault_id: Uuid,
    /// Argon2id parameters used to derive the passphrase KEK.
    pub kdf: Argon2Params,
    /// Random 16-byte Argon2id salt.
    #[serde(with = "b64_array")]
    pub salt: [u8; SALT_LEN],
    /// DEK wrapped under the passphrase-derived KEK.
    pub wrapped_dek: WrappedKey,
    /// Optional DEK wrapped under an independent offline recovery key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_wrapped_dek: Option<WrappedKey>,
    /// Timestamp when the vault header was created (UTC RFC 3339 in JSON).
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for VaultHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultHeader")
            .field("magic", &"[VALID]")
            .field("version", &self.version)
            .field("vault_id", &self.vault_id)
            .field("kdf", &self.kdf)
            .field("salt", &"[REDACTED]")
            .field("wrapped_dek", &self.wrapped_dek)
            .field("has_recovery_key", &self.recovery_wrapped_dek.is_some())
            .field("created_at", &self.created_at)
            .finish()
    }
}

impl fmt::Display for VaultHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "VaultHeader(v{}, id={}, argon2id={}KiB/t={}/p={}, recovery={}, created={})",
            self.version,
            self.vault_id,
            self.kdf.mem_kib,
            self.kdf.iterations,
            self.kdf.parallelism,
            self.recovery_wrapped_dek.is_some(),
            self.created_at
        )
    }
}

impl VaultHeader {
    /// Construct a new validated [`VaultHeader`].
    #[must_use]
    pub fn new(
        vault_id: Uuid,
        kdf: Argon2Params,
        salt: [u8; SALT_LEN],
        wrapped_dek: WrappedKey,
        recovery_wrapped_dek: Option<WrappedKey>,
        created_at: OffsetDateTime,
    ) -> Self {
        Self {
            magic: VAULT_HEADER_MAGIC,
            version: VAULT_FORMAT_VERSION,
            vault_id,
            kdf,
            salt,
            wrapped_dek,
            recovery_wrapped_dek,
            created_at,
        }
    }

    /// Validate magic bytes, format version, and structural KDF parameters.
    pub fn validate_structural(&self) -> CryptoResult<()> {
        if self.magic != VAULT_HEADER_MAGIC {
            return Err(CryptoError::InvalidMagic);
        }
        if self.version != VAULT_FORMAT_VERSION {
            return Err(CryptoError::UnsupportedVersion {
                version: self.version,
                supported: VAULT_FORMAT_VERSION,
            });
        }
        self.kdf.validate_structural()?;
        Ok(())
    }

    /// Validate magic bytes, version, and production OWASP KDF parameter floors.
    pub fn validate_production(&self) -> CryptoResult<()> {
        self.validate_structural()?;
        self.kdf.validate_production()?;
        Ok(())
    }

    /// Returns `true` if this header contains a recovery-wrapped DEK.
    #[must_use]
    pub const fn has_recovery_key(&self) -> bool {
        self.recovery_wrapped_dek.is_some()
    }

    /// Build AEAD Associated Data binding the passphrase-wrapped DEK to this header.
    #[must_use]
    pub fn passphrase_wrap_aad(&self) -> Vec<u8> {
        build_passphrase_wrap_aad(self.version, &self.vault_id, &self.kdf, &self.salt)
    }

    /// Build AEAD Associated Data binding the recovery-wrapped DEK to this vault.
    #[must_use]
    pub fn recovery_wrap_aad(&self) -> Vec<u8> {
        build_recovery_wrap_aad(self.version, &self.vault_id)
    }

    /// Serialize this header to pretty-free canonical JSON.
    pub fn to_json(&self) -> CryptoResult<String> {
        self.validate_structural()?;
        serde_json::to_string(self).map_err(|err| CryptoError::Serialization(err.to_string()))
    }

    /// Deserialize and structurally validate a vault header from JSON.
    pub fn from_json(json: &str) -> CryptoResult<Self> {
        let header: Self = serde_json::from_str(json)
            .map_err(|err| CryptoError::InvalidHeader(err.to_string()))?;
        header.validate_structural()?;
        Ok(header)
    }

    /// Serialize this header into its compact little-endian binary representation.
    pub fn to_bytes(&self) -> CryptoResult<Vec<u8>> {
        self.validate_structural()?;
        let capacity = if self.recovery_wrapped_dek.is_some() {
            BASE_BINARY_LEN + RECOVERY_BINARY_LEN
        } else {
            BASE_BINARY_LEN
        };
        let mut out = Vec::with_capacity(capacity);
        out.extend_from_slice(&self.magic);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(self.vault_id.as_bytes());
        out.extend_from_slice(&self.kdf.mem_kib.to_le_bytes());
        out.extend_from_slice(&self.kdf.iterations.to_le_bytes());
        out.extend_from_slice(&self.kdf.parallelism.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.wrapped_dek.nonce);
        out.extend_from_slice(&self.wrapped_dek.ciphertext);
        out.extend_from_slice(&self.created_at.unix_timestamp_nanos().to_le_bytes());
        if let Some(recovery) = &self.recovery_wrapped_dek {
            out.push(1);
            out.extend_from_slice(&recovery.nonce);
            out.extend_from_slice(&recovery.ciphertext);
        } else {
            out.push(0);
        }
        Ok(out)
    }

    /// Deserialize and structurally validate a vault header from binary bytes.
    pub fn from_bytes(bytes: &[u8]) -> CryptoResult<Self> {
        if bytes.len() < BASE_BINARY_LEN {
            return Err(CryptoError::InvalidHeader(format!(
                "binary header too short: expected at least {BASE_BINARY_LEN} bytes, got {}",
                bytes.len()
            )));
        }

        let mut cursor = ByteCursor::new(bytes);
        let magic: [u8; 8] = cursor.take_array()?;
        if magic != VAULT_HEADER_MAGIC {
            return Err(CryptoError::InvalidMagic);
        }
        let version = u16::from_le_bytes(cursor.take_array()?);
        if version != VAULT_FORMAT_VERSION {
            return Err(CryptoError::UnsupportedVersion {
                version,
                supported: VAULT_FORMAT_VERSION,
            });
        }
        let vault_id = Uuid::from_bytes(cursor.take_array()?);
        let mem_kib = u32::from_le_bytes(cursor.take_array()?);
        let iterations = u32::from_le_bytes(cursor.take_array()?);
        let parallelism = u32::from_le_bytes(cursor.take_array()?);
        let kdf = Argon2Params {
            mem_kib,
            iterations,
            parallelism,
        };
        kdf.validate_structural()?;

        let salt: [u8; SALT_LEN] = cursor.take_array()?;
        let wrapped_dek = WrappedKey {
            nonce: cursor.take_array()?,
            ciphertext: cursor.take_array()?,
        };
        let created_nanos = i128::from_le_bytes(cursor.take_array()?);
        let created_at = OffsetDateTime::from_unix_timestamp_nanos(created_nanos)
            .map_err(|err| CryptoError::InvalidHeader(format!("invalid created_at: {err}")))?;

        let has_recovery = cursor.take_u8()?;
        let recovery_wrapped_dek = match has_recovery {
            0 => None,
            1 => {
                if cursor.remaining() < RECOVERY_BINARY_LEN {
                    return Err(CryptoError::InvalidHeader(
                        "truncated recovery-wrapped DEK section".to_owned(),
                    ));
                }
                Some(WrappedKey {
                    nonce: cursor.take_array()?,
                    ciphertext: cursor.take_array()?,
                })
            }
            other => {
                return Err(CryptoError::InvalidHeader(format!(
                    "invalid recovery flag byte: {other}"
                )));
            }
        };

        if cursor.remaining() != 0 {
            return Err(CryptoError::InvalidHeader(format!(
                "unexpected trailing bytes in binary header: {}",
                cursor.remaining()
            )));
        }

        Ok(Self {
            magic,
            version,
            vault_id,
            kdf,
            salt,
            wrapped_dek,
            recovery_wrapped_dek,
            created_at,
        })
    }
}

/// Build AEAD AAD for passphrase-wrapped DEK operations.
pub(crate) fn build_passphrase_wrap_aad(
    version: u16,
    vault_id: &Uuid,
    kdf: &Argon2Params,
    salt: &[u8; SALT_LEN],
) -> Vec<u8> {
    let mut aad = Vec::with_capacity(
        VAULT_HEADER_MAGIC.len() + 2 + 16 + PASS_WRAP_DOMAIN.len() + 12 + SALT_LEN,
    );
    aad.extend_from_slice(&VAULT_HEADER_MAGIC);
    aad.extend_from_slice(&version.to_le_bytes());
    aad.extend_from_slice(vault_id.as_bytes());
    aad.extend_from_slice(PASS_WRAP_DOMAIN);
    aad.extend_from_slice(&kdf.mem_kib.to_le_bytes());
    aad.extend_from_slice(&kdf.iterations.to_le_bytes());
    aad.extend_from_slice(&kdf.parallelism.to_le_bytes());
    aad.extend_from_slice(salt);
    aad
}

/// Build AEAD AAD for recovery-wrapped DEK operations.
///
/// Intentionally excludes passphrase KDF parameters and salt so rotating the
/// vault passphrase does not invalidate an existing offline recovery key.
pub(crate) fn build_recovery_wrap_aad(version: u16, vault_id: &Uuid) -> Vec<u8> {
    let mut aad =
        Vec::with_capacity(VAULT_HEADER_MAGIC.len() + 2 + 16 + RECOVERY_WRAP_DOMAIN.len());
    aad.extend_from_slice(&VAULT_HEADER_MAGIC);
    aad.extend_from_slice(&version.to_le_bytes());
    aad.extend_from_slice(vault_id.as_bytes());
    aad.extend_from_slice(RECOVERY_WRAP_DOMAIN);
    aad
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteCursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    const fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn take_u8(&mut self) -> CryptoResult<u8> {
        let byte = *self
            .bytes
            .get(self.offset)
            .ok_or_else(|| CryptoError::InvalidHeader("unexpected end of header".to_owned()))?;
        self.offset += 1;
        Ok(byte)
    }

    fn take_array<const N: usize>(&mut self) -> CryptoResult<[u8; N]> {
        let end = self
            .offset
            .checked_add(N)
            .ok_or_else(|| CryptoError::InvalidHeader("header offset overflow".to_owned()))?;
        let slice = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| CryptoError::InvalidHeader("unexpected end of header".to_owned()))?;
        let array: [u8; N] = slice
            .try_into()
            .map_err(|_| CryptoError::InvalidHeader("slice conversion failed".to_owned()))?;
        self.offset = end;
        Ok(array)
    }
}

mod b64_array {
    use super::*;

    pub(crate) fn serialize<S, const N: usize>(
        bytes: &[u8; N],
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let encoded = BASE64_STANDARD.encode(bytes);
        serializer.serialize_str(&encoded)
    }

    pub(crate) fn deserialize<'de, D, const N: usize>(deserializer: D) -> Result<[u8; N], D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        let decoded = BASE64_STANDARD
            .decode(encoded.as_bytes())
            .map_err(serde::de::Error::custom)?;
        if decoded.len() != N {
            return Err(serde::de::Error::custom(format!(
                "expected {N} decoded bytes, got {}",
                decoded.len()
            )));
        }
        decoded
            .try_into()
            .map_err(|_| serde::de::Error::custom("unexpected byte length"))
    }
}
