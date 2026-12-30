//! Optional client-side chunked `XChaCha20-Poly1305` + `Argon2id` encryption vault
//! with AAD-bound chunks and offline recovery key support for `DriveQuilt` (Phase 9).
//!
//! ## Zero-Knowledge Notice
//! Alpha Innovations cannot recover encrypted vault data. If both the vault
//! passphrase and the offline recovery key are lost, encrypted data is
//! permanently unrecoverable.

pub mod chunked;
pub mod error;
pub mod header;
pub mod kdf;
pub mod recovery;
pub mod vault;

pub use chunked::{
    CHUNK_FRAME_HEADER_LEN, CHUNK_OVERHEAD_LEN, DEFAULT_CHUNK_SIZE, DecryptedChunk,
    DecryptionSummary, EncryptedFileHeader, EncryptionSummary, FILE_FORMAT_VERSION,
    FILE_HEADER_LEN, FILE_MAGIC, MAX_CHUNK_SIZE, NONCE_PREFIX_LEN, decrypt_chunk, decrypt_stream,
    encrypt_stream, validate_chunk_size, verify_stream,
};
pub use error::{CryptoError, CryptoResult};
pub use header::{VAULT_FORMAT_VERSION, VAULT_HEADER_MAGIC, VaultHeader, WrappedKey};
pub use kdf::{
    Argon2Params, DEFAULT_ITERATIONS, DEFAULT_MEM_KIB, DEFAULT_PARALLELISM, KEY_LEN, KeyMaterial,
    MIN_PROD_ITERATIONS, MIN_PROD_MEM_KIB, MIN_PROD_PARALLELISM, NONCE_LEN, SALT_LEN, TAG_LEN,
    WRAPPED_KEY_LEN, derive_file_key, derive_kek, generate_nonce, generate_salt,
};
pub use recovery::{RecoveryKey, verify_recovery_key};
pub use secrecy::SecretString;
pub use vault::CryptoVault;
