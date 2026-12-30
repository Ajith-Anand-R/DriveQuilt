//! Key derivation, key material wrappers, CSPRNG helpers, and DEK wrapping.
//!
//! All secret key material is stored inside [`zeroize::Zeroizing`] and wrapped
//! in [`KeyMaterial`], whose [`fmt::Debug`] implementation always redacts its
//! contents.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Key, Tag, XChaCha20Poly1305, XNonce};
use rand::TryRng;
use rand::rngs::SysRng;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{CryptoError, CryptoResult};

/// Length of symmetric encryption keys (256 bits).
pub const KEY_LEN: usize = 32;

/// Length of Argon2id salts (128 bits).
pub const SALT_LEN: usize = 16;

/// Length of `XChaCha20-Poly1305` nonces (192 bits).
pub const NONCE_LEN: usize = 24;

/// Length of `Poly1305` authentication tags (128 bits).
pub const TAG_LEN: usize = 16;

/// Length of a wrapped 256-bit DEK (`KEY_LEN + TAG_LEN`).
pub const WRAPPED_KEY_LEN: usize = KEY_LEN + TAG_LEN;

/// OWASP-recommended default Argon2id memory cost (19 MiB in KiB).
pub const DEFAULT_MEM_KIB: u32 = 19 * 1024;

/// OWASP-recommended default Argon2id iteration count.
pub const DEFAULT_ITERATIONS: u32 = 2;

/// OWASP-recommended default Argon2id parallelism.
pub const DEFAULT_PARALLELISM: u32 = 1;

/// Minimum allowed Argon2id memory cost for production parameters (19 MiB).
pub const MIN_PROD_MEM_KIB: u32 = 19 * 1024;

/// Minimum allowed Argon2id iterations for production parameters.
pub const MIN_PROD_ITERATIONS: u32 = 2;

/// Minimum allowed Argon2id parallelism for production parameters.
pub const MIN_PROD_PARALLELISM: u32 = 1;

/// Upper bound on Argon2id memory cost (4 GiB in KiB) to prevent header `DoS`.
pub const MAX_MEM_KIB: u32 = 4 * 1024 * 1024;

/// Upper bound on Argon2id iterations to prevent header `DoS`.
pub const MAX_ITERATIONS: u32 = 64;

/// Upper bound on Argon2id parallelism to prevent header `DoS`.
pub const MAX_PARALLELISM: u32 = 64;

/// Domain-separation context string for BLAKE3 per-file subkey derivation.
const FILE_KEY_CONTEXT: &str = "drivequilt v1 file-key";

/// Argon2id parameters stored inside a [`VaultHeader`](crate::header::VaultHeader).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Argon2Params {
    /// Memory size in KiB (`m_cost`).
    pub mem_kib: u32,
    /// Number of iterations (`t_cost`).
    pub iterations: u32,
    /// Degree of parallelism (`p_cost`).
    pub parallelism: u32,
}

impl Default for Argon2Params {
    fn default() -> Self {
        Self::owasp_default()
    }
}

impl Argon2Params {
    /// OWASP-recommended default Argon2id parameters (19 MiB, t=2, p=1).
    #[must_use]
    pub const fn owasp_default() -> Self {
        Self {
            mem_kib: DEFAULT_MEM_KIB,
            iterations: DEFAULT_ITERATIONS,
            parallelism: DEFAULT_PARALLELISM,
        }
    }

    /// Construct validated production Argon2id parameters enforcing OWASP
    /// minimum floors and upper `DoS` bounds.
    pub fn new(mem_kib: u32, iterations: u32, parallelism: u32) -> CryptoResult<Self> {
        let params = Self {
            mem_kib,
            iterations,
            parallelism,
        };
        params.validate_production()?;
        Ok(params)
    }

    /// Construct fast Argon2id parameters strictly intended for automated tests.
    ///
    /// Structural Argon2id invariants and `DoS` upper bounds are still enforced,
    /// but production minimum floors are intentionally bypassed.
    pub fn new_for_testing(mem_kib: u32, iterations: u32, parallelism: u32) -> CryptoResult<Self> {
        let params = Self {
            mem_kib,
            iterations,
            parallelism,
        };
        params.validate_structural()?;
        Ok(params)
    }

    /// Convenience preset for fast unit and integration tests (64 KiB, t=1, p=1).
    ///
    /// **Never use in production.**
    #[must_use]
    pub const fn fast_test() -> Self {
        Self {
            mem_kib: 64,
            iterations: 1,
            parallelism: 1,
        }
    }

    /// Returns `true` if these parameters meet production OWASP minimum floors
    /// and pass structural validation.
    #[must_use]
    pub fn is_production_grade(&self) -> bool {
        self.validate_production().is_ok()
    }

    /// Validate structural Argon2id invariants and upper `DoS` bounds.
    pub fn validate_structural(&self) -> CryptoResult<()> {
        if self.parallelism < 1 || self.parallelism > MAX_PARALLELISM {
            return Err(CryptoError::InvalidKdfParams(format!(
                "parallelism must be between 1 and {MAX_PARALLELISM}, got {}",
                self.parallelism
            )));
        }
        if self.iterations < 1 || self.iterations > MAX_ITERATIONS {
            return Err(CryptoError::InvalidKdfParams(format!(
                "iterations must be between 1 and {MAX_ITERATIONS}, got {}",
                self.iterations
            )));
        }
        let min_for_lanes = self
            .parallelism
            .checked_mul(8)
            .ok_or_else(|| CryptoError::InvalidKdfParams("parallelism overflow".to_owned()))?;
        if self.mem_kib < min_for_lanes || self.mem_kib > MAX_MEM_KIB {
            return Err(CryptoError::InvalidKdfParams(format!(
                "mem_kib must be between {min_for_lanes} and {MAX_MEM_KIB}, got {}",
                self.mem_kib
            )));
        }
        Ok(())
    }

    /// Validate that parameters satisfy both structural invariants and
    /// production OWASP minimum floors.
    pub fn validate_production(&self) -> CryptoResult<()> {
        self.validate_structural()?;
        if self.mem_kib < MIN_PROD_MEM_KIB {
            return Err(CryptoError::InvalidKdfParams(format!(
                "production mem_kib must be at least {MIN_PROD_MEM_KIB}, got {}",
                self.mem_kib
            )));
        }
        if self.iterations < MIN_PROD_ITERATIONS {
            return Err(CryptoError::InvalidKdfParams(format!(
                "production iterations must be at least {MIN_PROD_ITERATIONS}, got {}",
                self.iterations
            )));
        }
        if self.parallelism < MIN_PROD_PARALLELISM {
            return Err(CryptoError::InvalidKdfParams(format!(
                "production parallelism must be at least {MIN_PROD_PARALLELISM}, got {}",
                self.parallelism
            )));
        }
        Ok(())
    }

    fn to_argon2_params(self) -> CryptoResult<Params> {
        self.validate_structural()?;
        Params::new(
            self.mem_kib,
            self.iterations,
            self.parallelism,
            Some(KEY_LEN),
        )
        .map_err(|err| CryptoError::InvalidKdfParams(err.to_string()))
    }
}

/// Zeroized 256-bit cryptographic key material with redacted [`fmt::Debug`].
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct KeyMaterial(Zeroizing<[u8; KEY_LEN]>);

impl KeyMaterial {
    /// Wrap an existing zeroizing 32-byte key buffer.
    #[must_use]
    pub const fn from_zeroizing(bytes: Zeroizing<[u8; KEY_LEN]>) -> Self {
        Self(bytes)
    }

    /// Generate fresh 256-bit key material from the OS CSPRNG.
    pub fn generate() -> CryptoResult<Self> {
        let mut buf = Zeroizing::new([0u8; KEY_LEN]);
        fill_random(&mut *buf)?;
        Ok(Self(buf))
    }

    /// Copy raw key bytes into a new zeroizing wrapper.
    ///
    /// Prefer [`Self::from_zeroizing`] or [`Self::generate`] when possible so
    /// plaintext key bytes do not sit in non-zeroizing stack slots.
    #[must_use]
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        let mut raw = bytes;
        let out = Zeroizing::new(raw);
        raw.zeroize();
        Self(out)
    }

    /// Borrow the raw 32-byte key material.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl fmt::Debug for KeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyMaterial([REDACTED])")
    }
}

/// Fill `dest` with cryptographically secure random bytes from the OS CSPRNG.
pub(crate) fn fill_random(dest: &mut [u8]) -> CryptoResult<()> {
    SysRng
        .try_fill_bytes(dest)
        .map_err(|err| CryptoError::RandomnessFailure(err.to_string()))
}

/// Generate a fresh random 16-byte Argon2id salt.
pub fn generate_salt() -> CryptoResult<[u8; SALT_LEN]> {
    let mut salt = [0u8; SALT_LEN];
    fill_random(&mut salt)?;
    Ok(salt)
}

/// Generate a fresh random 24-byte `XChaCha20-Poly1305` nonce.
pub fn generate_nonce() -> CryptoResult<[u8; NONCE_LEN]> {
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce)?;
    Ok(nonce)
}

/// Derive a 256-bit Key Encryption Key (KEK) from a passphrase and salt using Argon2id.
pub fn derive_kek(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    params: &Argon2Params,
) -> CryptoResult<KeyMaterial> {
    let argon2_params = params.to_argon2_params()?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon2_params);
    let mut kek = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(passphrase, salt, &mut *kek)
        .map_err(|err| CryptoError::Kdf(err.to_string()))?;
    Ok(KeyMaterial::from_zeroizing(kek))
}

/// Derive a unique 256-bit per-file subkey from `(dek, file_id)` using BLAKE3-KDF.
#[must_use]
pub fn derive_file_key(dek: &KeyMaterial, file_id: &Uuid) -> KeyMaterial {
    let mut hasher = blake3::Hasher::new_derive_key(FILE_KEY_CONTEXT);
    hasher.update(dek.as_bytes());
    hasher.update(file_id.as_bytes());
    let mut subkey = Zeroizing::new([0u8; KEY_LEN]);
    let mut xof = hasher.finalize_xof();
    xof.fill(&mut *subkey);
    KeyMaterial::from_zeroizing(subkey)
}

/// Wrap a 256-bit DEK with a 256-bit KEK using `XChaCha20-Poly1305` and AAD.
///
/// Returns `(nonce, wrapped_ciphertext_and_tag)`.
pub(crate) fn wrap_key(
    kek: &KeyMaterial,
    dek: &KeyMaterial,
    aad: &[u8],
) -> CryptoResult<([u8; NONCE_LEN], [u8; WRAPPED_KEY_LEN])> {
    let nonce_bytes = generate_nonce()?;
    let key = Key::from(*kek.as_bytes());
    let nonce = XNonce::from(nonce_bytes);
    let cipher = XChaCha20Poly1305::new(&key);

    let mut buf = Zeroizing::new(*dek.as_bytes());
    let tag = cipher
        .encrypt_inout_detached(&nonce, aad, buf.as_mut_slice().into())
        .map_err(|_| CryptoError::AuthenticationFailed)?;

    let mut wrapped = [0u8; WRAPPED_KEY_LEN];
    wrapped[..KEY_LEN].copy_from_slice(&*buf);
    wrapped[KEY_LEN..].copy_from_slice(tag.as_slice());
    Ok((nonce_bytes, wrapped))
}

/// Unwrap a 256-bit DEK with a 256-bit KEK using `XChaCha20-Poly1305` and AAD.
pub(crate) fn unwrap_key(
    kek: &KeyMaterial,
    nonce_bytes: &[u8; NONCE_LEN],
    wrapped: &[u8; WRAPPED_KEY_LEN],
    aad: &[u8],
) -> CryptoResult<KeyMaterial> {
    let key = Key::from(*kek.as_bytes());
    let nonce = XNonce::from(*nonce_bytes);
    let cipher = XChaCha20Poly1305::new(&key);

    let mut buf = Zeroizing::new([0u8; KEY_LEN]);
    buf.copy_from_slice(&wrapped[..KEY_LEN]);
    let mut tag_bytes = [0u8; TAG_LEN];
    tag_bytes.copy_from_slice(&wrapped[KEY_LEN..]);
    let tag = Tag::from(tag_bytes);

    cipher
        .decrypt_inout_detached(&nonce, aad, buf.as_mut_slice().into(), &tag)
        .map_err(|_| CryptoError::AuthenticationFailed)?;

    Ok(KeyMaterial::from_zeroizing(buf))
}
