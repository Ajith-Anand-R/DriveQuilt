//! Error types for `drivequilt_crypto`.
//!
//! Error messages are intentionally free of passphrases, raw keys, recovery
//! keys, and plaintext payloads so errors are safe to log and display.

use thiserror::Error;

/// Result alias for cryptographic vault operations.
pub type CryptoResult<T> = Result<T, CryptoError>;

/// Errors returned by vault header parsing, key derivation, recovery, and
/// authenticated chunked encryption/decryption operations.
#[derive(Debug, Error)]
pub enum CryptoError {
    /// Header or file magic bytes did not match the expected format.
    #[error("invalid vault or encrypted file magic bytes")]
    InvalidMagic,

    /// Format version is not supported by this build of `drivequilt_crypto`.
    #[error("unsupported format version {version} (supported: {supported})")]
    UnsupportedVersion {
        /// Version encoded in the input.
        version: u16,
        /// Version supported by this implementation.
        supported: u16,
    },

    /// Structural validation error in a vault header.
    #[error("invalid vault header: {0}")]
    InvalidHeader(String),

    /// Invalid or insufficiently strong Argon2id parameters.
    #[error("invalid KDF parameters: {0}")]
    InvalidKdfParams(String),

    /// Underlying Argon2id key derivation failure.
    #[error("key derivation failed: {0}")]
    Kdf(String),

    /// Passphrase was empty where a non-empty passphrase is required.
    #[error("passphrase must not be empty")]
    EmptyPassphrase,

    /// Passphrase did not unwrap the vault DEK.
    #[error("invalid passphrase")]
    InvalidPassphrase,

    /// Recovery key was malformed or did not unwrap the vault DEK.
    #[error("invalid recovery key")]
    InvalidRecoveryKey,

    /// Operation required a recovery-wrapped DEK, but none is configured.
    #[error("recovery key is not configured for this vault")]
    RecoveryNotConfigured,

    /// AEAD authentication tag verification failed.
    #[error("authentication failed: ciphertext or associated data was modified")]
    AuthenticationFailed,

    /// Encrypted stream failed structural integrity verification.
    #[error("corrupted encrypted stream: {0}")]
    CorruptedStream(String),

    /// Requested chunk index was invalid or overflowed stream offset math.
    #[error("invalid chunk index {chunk_index}")]
    InvalidChunkIndex {
        /// Requested chunk index.
        chunk_index: u64,
    },

    /// Configured plaintext chunk size was out of supported bounds.
    #[error("invalid chunk size {chunk_size} bytes")]
    InvalidChunkSize {
        /// Requested chunk size.
        chunk_size: u32,
    },

    /// OS CSPRNG failed to generate cryptographic randomness.
    #[error("random number generation failed: {0}")]
    RandomnessFailure(String),

    /// Serialization or deserialization error.
    #[error("serialization error: {0}")]
    Serialization(String),

    /// Underlying I/O error while reading or writing encrypted streams.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
