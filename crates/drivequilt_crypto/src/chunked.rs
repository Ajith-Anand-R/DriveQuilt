//! Authenticated chunked file format using `XChaCha20-Poly1305`.
//!
//! ## Format Layout (Version 1)
//!
//! **File header (`48` bytes):**
//! - `magic`: `b"DQFILE\0\0"` (8 bytes)
//! - `version`: `u16` LE (`1`, 2 bytes)
//! - `chunk_size`: `u32` LE plaintext chunk size in bytes (default 64 KiB, 4 bytes)
//! - `reserved`: `u16` LE (`0`, 2 bytes)
//! - `file_id`: `Uuid` bytes (16 bytes)
//! - `base_nonce_prefix`: random 128-bit prefix (16 bytes)
//!
//! **Chunk frames (repeated sequentially, at least 1 frame):**
//! - `flags`: `u8` (`0x00` = non-final, `0x01` = final, 1 byte)
//! - `plaintext_len`: `u32` LE (must equal `chunk_size` for non-final chunks;
//!   `<= chunk_size` for final chunk, 4 bytes)
//! - `ciphertext`: `plaintext_len` bytes
//! - `tag`: `Poly1305` tag (16 bytes)
//!
//! Each chunk uses:
//! - Key: `BLAKE3-KDF(DEK, file_id)`
//! - Nonce (192 bits): `base_nonce_prefix (16 bytes) || chunk_index (u64 LE)`
//! - AAD (31 bytes): `version (u16 LE) || chunk_size (u32 LE) || file_id (16 bytes)
//!   || chunk_index (u64 LE) || is_final (u8)`

use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};

use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Key, Tag, XChaCha20Poly1305, XNonce};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{CryptoError, CryptoResult};
use crate::kdf::{KeyMaterial, NONCE_LEN, TAG_LEN, derive_file_key, fill_random};

/// Magic bytes identifying an encrypted `DriveQuilt` chunked file.
pub const FILE_MAGIC: [u8; 8] = *b"DQFILE\0\0";

/// Current chunked encrypted file format version.
pub const FILE_FORMAT_VERSION: u16 = 1;

/// Default plaintext chunk size (64 KiB).
pub const DEFAULT_CHUNK_SIZE: u32 = 64 * 1024;

/// Maximum permitted plaintext chunk size (16 MiB).
pub const MAX_CHUNK_SIZE: u32 = 16 * 1024 * 1024;

/// Length of the random per-file nonce prefix (128 bits).
pub const NONCE_PREFIX_LEN: usize = 16;

/// Encoded byte length of [`EncryptedFileHeader`].
pub const FILE_HEADER_LEN: usize = 8 + 2 + 4 + 2 + 16 + NONCE_PREFIX_LEN;

/// Encoded byte length of a chunk frame prefix (`flags: u8` + `plaintext_len: u32`).
pub const CHUNK_FRAME_HEADER_LEN: usize = 1 + 4;

/// Total framing overhead added to each chunk (`flags + len + Poly1305 tag`).
pub const CHUNK_OVERHEAD_LEN: usize = CHUNK_FRAME_HEADER_LEN + TAG_LEN;

/// Flag byte indicating a non-final chunk.
const FLAG_NON_FINAL: u8 = 0x00;

/// Flag byte indicating the final chunk of an encrypted file.
const FLAG_FINAL: u8 = 0x01;

/// Byte length of chunk AEAD Associated Data.
const CHUNK_AAD_LEN: usize = 2 + 4 + 16 + 8 + 1;

/// Self-describing header placed at the start of every encrypted file stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedFileHeader {
    /// File format version (must equal [`FILE_FORMAT_VERSION`]).
    pub version: u16,
    /// Plaintext chunk size in bytes.
    pub chunk_size: u32,
    /// Unique identifier for this encrypted file (binds subkey and AAD).
    pub file_id: Uuid,
    /// Random 128-bit nonce prefix combined with `chunk_index` for every chunk.
    pub base_nonce_prefix: [u8; NONCE_PREFIX_LEN],
}

impl EncryptedFileHeader {
    /// Create a new file header with a fresh random 128-bit nonce prefix.
    pub fn generate(file_id: Uuid, chunk_size: u32) -> CryptoResult<Self> {
        validate_chunk_size(chunk_size)?;
        let mut base_nonce_prefix = [0u8; NONCE_PREFIX_LEN];
        fill_random(&mut base_nonce_prefix)?;
        Ok(Self {
            version: FILE_FORMAT_VERSION,
            chunk_size,
            file_id,
            base_nonce_prefix,
        })
    }

    /// Encode this header into its fixed 48-byte binary representation.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; FILE_HEADER_LEN] {
        let mut buf = [0u8; FILE_HEADER_LEN];
        buf[0..8].copy_from_slice(&FILE_MAGIC);
        buf[8..10].copy_from_slice(&self.version.to_le_bytes());
        buf[10..14].copy_from_slice(&self.chunk_size.to_le_bytes());
        buf[14..16].copy_from_slice(&0u16.to_le_bytes());
        buf[16..32].copy_from_slice(self.file_id.as_bytes());
        buf[32..48].copy_from_slice(&self.base_nonce_prefix);
        buf
    }

    /// Decode and validate a file header from its fixed 48-byte binary form.
    pub fn from_bytes(buf: &[u8; FILE_HEADER_LEN]) -> CryptoResult<Self> {
        if buf[0..8] != FILE_MAGIC {
            return Err(CryptoError::InvalidMagic);
        }
        let version = u16::from_le_bytes([buf[8], buf[9]]);
        if version != FILE_FORMAT_VERSION {
            return Err(CryptoError::UnsupportedVersion {
                version,
                supported: FILE_FORMAT_VERSION,
            });
        }
        let chunk_size = u32::from_le_bytes([buf[10], buf[11], buf[12], buf[13]]);
        validate_chunk_size(chunk_size)?;
        let reserved = u16::from_le_bytes([buf[14], buf[15]]);
        if reserved != 0 {
            return Err(CryptoError::CorruptedStream(format!(
                "non-zero reserved header bytes: {reserved}"
            )));
        }
        let mut file_id_bytes = [0u8; 16];
        file_id_bytes.copy_from_slice(&buf[16..32]);
        let mut base_nonce_prefix = [0u8; NONCE_PREFIX_LEN];
        base_nonce_prefix.copy_from_slice(&buf[32..48]);

        Ok(Self {
            version,
            chunk_size,
            file_id: Uuid::from_bytes(file_id_bytes),
            base_nonce_prefix,
        })
    }

    /// Read and validate an [`EncryptedFileHeader`] from a reader.
    pub fn read_from<R: Read>(reader: &mut R) -> CryptoResult<Self> {
        let mut buf = [0u8; FILE_HEADER_LEN];
        reader.read_exact(&mut buf).map_err(|err| {
            if err.kind() == ErrorKind::UnexpectedEof {
                CryptoError::CorruptedStream("truncated encrypted file header".to_owned())
            } else {
                CryptoError::Io(err)
            }
        })?;
        Self::from_bytes(&buf)
    }

    /// Compute the exact byte offset of `chunk_index` in the encrypted stream.
    pub fn chunk_offset(&self, chunk_index: u64) -> CryptoResult<u64> {
        let stride = u64::from(self.chunk_size)
            .checked_add(CHUNK_OVERHEAD_LEN as u64)
            .ok_or(CryptoError::InvalidChunkIndex { chunk_index })?;
        let rel = chunk_index
            .checked_mul(stride)
            .ok_or(CryptoError::InvalidChunkIndex { chunk_index })?;
        (FILE_HEADER_LEN as u64)
            .checked_add(rel)
            .ok_or(CryptoError::InvalidChunkIndex { chunk_index })
    }

    fn chunk_nonce(&self, chunk_index: u64) -> XNonce {
        let mut nonce = [0u8; NONCE_LEN];
        nonce[..NONCE_PREFIX_LEN].copy_from_slice(&self.base_nonce_prefix);
        nonce[NONCE_PREFIX_LEN..].copy_from_slice(&chunk_index.to_le_bytes());
        XNonce::from(nonce)
    }

    fn chunk_aad(&self, chunk_index: u64, is_final: bool) -> [u8; CHUNK_AAD_LEN] {
        let mut aad = [0u8; CHUNK_AAD_LEN];
        aad[0..2].copy_from_slice(&self.version.to_le_bytes());
        aad[2..6].copy_from_slice(&self.chunk_size.to_le_bytes());
        aad[6..22].copy_from_slice(self.file_id.as_bytes());
        aad[22..30].copy_from_slice(&chunk_index.to_le_bytes());
        aad[30] = u8::from(is_final);
        aad
    }
}

/// Summary returned after encrypting a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptionSummary {
    /// File identifier encoded in the encrypted file header and AAD.
    pub file_id: Uuid,
    /// Plaintext chunk size in bytes.
    pub chunk_size: u32,
    /// Total number of authenticated chunks emitted (always `>= 1`).
    pub chunk_count: u64,
    /// Total plaintext bytes consumed.
    pub plaintext_bytes: u64,
    /// Total ciphertext stream bytes written (header + chunk frames).
    pub ciphertext_bytes: u64,
}

/// Summary returned after decrypting or verifying an encrypted stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecryptionSummary {
    /// File identifier decoded from the encrypted file header.
    pub file_id: Uuid,
    /// Plaintext chunk size in bytes.
    pub chunk_size: u32,
    /// Total number of authenticated chunks processed.
    pub chunk_count: u64,
    /// Total authenticated plaintext bytes produced.
    pub plaintext_bytes: u64,
    /// Total ciphertext stream bytes read (header + chunk frames).
    pub ciphertext_bytes: u64,
}

/// Result of authenticating and decrypting a single random-access chunk.
#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedChunk {
    /// Decrypted plaintext bytes for this chunk.
    pub plaintext: Vec<u8>,
    /// Zero-based index of the decrypted chunk.
    pub chunk_index: u64,
    /// Whether this chunk carries the authenticated final-chunk flag.
    pub is_final: bool,
}

impl std::fmt::Debug for DecryptedChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecryptedChunk")
            .field("chunk_index", &self.chunk_index)
            .field("is_final", &self.is_final)
            .field("plaintext_len", &self.plaintext.len())
            .finish()
    }
}

/// Validate that a plaintext chunk size is within supported bounds.
pub fn validate_chunk_size(chunk_size: u32) -> CryptoResult<()> {
    if chunk_size == 0 || chunk_size > MAX_CHUNK_SIZE {
        return Err(CryptoError::InvalidChunkSize { chunk_size });
    }
    Ok(())
}

/// Encrypt all bytes from `reader` to `writer` using the chunked authenticated format.
pub fn encrypt_stream<R: Read, W: Write>(
    dek: &KeyMaterial,
    file_id: Uuid,
    chunk_size: u32,
    reader: &mut R,
    writer: &mut W,
) -> CryptoResult<EncryptionSummary> {
    let header = EncryptedFileHeader::generate(file_id, chunk_size)?;
    let file_key = derive_file_key(dek, &file_id);
    let cipher = XChaCha20Poly1305::new(&Key::from(*file_key.as_bytes()));

    writer.write_all(&header.to_bytes())?;
    let mut ciphertext_bytes = FILE_HEADER_LEN as u64;
    let mut plaintext_bytes = 0u64;
    let mut chunk_count = 0u64;

    let chunk_cap = chunk_size as usize;
    let mut current = Zeroizing::new(Vec::with_capacity(chunk_cap));
    let mut next = Zeroizing::new(Vec::with_capacity(chunk_cap));

    read_up_to(reader, &mut current, chunk_cap)?;

    loop {
        read_up_to(reader, &mut next, chunk_cap)?;
        let is_final = next.is_empty();
        let pt_len = current.len();
        let pt_len_u32 =
            u32::try_from(pt_len).map_err(|_| CryptoError::InvalidChunkSize { chunk_size })?;

        let nonce = header.chunk_nonce(chunk_count);
        let aad = header.chunk_aad(chunk_count, is_final);
        let tag = cipher
            .encrypt_inout_detached(&nonce, &aad, current.as_mut_slice().into())
            .map_err(|_| CryptoError::AuthenticationFailed)?;

        let mut frame_header = [0u8; CHUNK_FRAME_HEADER_LEN];
        frame_header[0] = if is_final { FLAG_FINAL } else { FLAG_NON_FINAL };
        frame_header[1..5].copy_from_slice(&pt_len_u32.to_le_bytes());

        writer.write_all(&frame_header)?;
        writer.write_all(&current)?;
        writer.write_all(tag.as_slice())?;

        plaintext_bytes = plaintext_bytes
            .checked_add(pt_len as u64)
            .ok_or_else(|| CryptoError::CorruptedStream("plaintext length overflow".to_owned()))?;
        ciphertext_bytes = ciphertext_bytes
            .checked_add(CHUNK_OVERHEAD_LEN as u64 + pt_len as u64)
            .ok_or_else(|| CryptoError::CorruptedStream("ciphertext length overflow".to_owned()))?;
        chunk_count = chunk_count
            .checked_add(1)
            .ok_or_else(|| CryptoError::CorruptedStream("chunk count overflow".to_owned()))?;

        current.clear();
        if is_final {
            break;
        }
        std::mem::swap(&mut current, &mut next);
    }

    Ok(EncryptionSummary {
        file_id,
        chunk_size,
        chunk_count,
        plaintext_bytes,
        ciphertext_bytes,
    })
}

/// Authenticate and decrypt an entire encrypted stream, emitting plaintext only
/// after each chunk's `Poly1305` tag is verified.
pub fn decrypt_stream<R: Read, W: Write>(
    dek: &KeyMaterial,
    expected_file_id: Option<Uuid>,
    reader: &mut R,
    writer: &mut W,
) -> CryptoResult<DecryptionSummary> {
    process_stream(dek, expected_file_id, reader, Some(writer))
}

/// Authenticate an entire encrypted stream without emitting plaintext bytes.
pub fn verify_stream<R: Read>(
    dek: &KeyMaterial,
    expected_file_id: Option<Uuid>,
    reader: &mut R,
) -> CryptoResult<DecryptionSummary> {
    process_stream(dek, expected_file_id, reader, None::<&mut Vec<u8>>)
}

/// Seek directly to `chunk_index` in a seekable encrypted stream and decrypt
/// only that authenticated chunk.
pub fn decrypt_chunk<R: Read + Seek>(
    dek: &KeyMaterial,
    expected_file_id: Option<Uuid>,
    reader: &mut R,
    chunk_index: u64,
) -> CryptoResult<DecryptedChunk> {
    reader.seek(SeekFrom::Start(0))?;
    let header = EncryptedFileHeader::read_from(reader)?;
    verify_expected_file_id(expected_file_id, header.file_id)?;

    let offset = header.chunk_offset(chunk_index)?;
    reader.seek(SeekFrom::Start(offset))?;

    let file_key = derive_file_key(dek, &header.file_id);
    let cipher = XChaCha20Poly1305::new(&Key::from(*file_key.as_bytes()));

    let mut frame_header = [0u8; CHUNK_FRAME_HEADER_LEN];
    if !read_exact_or_eof(reader, &mut frame_header)? {
        return Err(CryptoError::InvalidChunkIndex { chunk_index });
    }

    let (is_final, pt_len) = parse_chunk_frame_header(frame_header, header.chunk_size)?;
    let mut buf = Zeroizing::new(vec![0u8; pt_len]);
    read_exact_or_corrupt(reader, &mut buf, "truncated chunk ciphertext")?;
    let mut tag_bytes = [0u8; TAG_LEN];
    read_exact_or_corrupt(reader, &mut tag_bytes, "truncated chunk authentication tag")?;

    let nonce = header.chunk_nonce(chunk_index);
    let aad = header.chunk_aad(chunk_index, is_final);
    cipher
        .decrypt_inout_detached(
            &nonce,
            &aad,
            buf.as_mut_slice().into(),
            &Tag::from(tag_bytes),
        )
        .map_err(|_| CryptoError::AuthenticationFailed)?;

    let plaintext = std::mem::take(&mut *buf);
    Ok(DecryptedChunk {
        plaintext,
        chunk_index,
        is_final,
    })
}

fn process_stream<R: Read, W: Write>(
    dek: &KeyMaterial,
    expected_file_id: Option<Uuid>,
    reader: &mut R,
    mut writer: Option<&mut W>,
) -> CryptoResult<DecryptionSummary> {
    let header = EncryptedFileHeader::read_from(reader)?;
    verify_expected_file_id(expected_file_id, header.file_id)?;

    let file_key = derive_file_key(dek, &header.file_id);
    let cipher = XChaCha20Poly1305::new(&Key::from(*file_key.as_bytes()));

    let mut chunk_index = 0u64;
    let mut plaintext_bytes = 0u64;
    let mut ciphertext_bytes = FILE_HEADER_LEN as u64;
    let mut buf = Zeroizing::new(Vec::with_capacity(header.chunk_size as usize));
    let mut frame_header = [0u8; CHUNK_FRAME_HEADER_LEN];
    let mut tag_bytes = [0u8; TAG_LEN];

    loop {
        if !read_exact_or_eof(reader, &mut frame_header)? {
            return Err(CryptoError::CorruptedStream(
                "truncated stream: missing final chunk".to_owned(),
            ));
        }

        let (is_final, pt_len) = parse_chunk_frame_header(frame_header, header.chunk_size)?;
        buf.resize(pt_len, 0);
        read_exact_or_corrupt(reader, &mut buf, "truncated chunk ciphertext")?;
        read_exact_or_corrupt(reader, &mut tag_bytes, "truncated chunk authentication tag")?;

        let nonce = header.chunk_nonce(chunk_index);
        let aad = header.chunk_aad(chunk_index, is_final);
        cipher
            .decrypt_inout_detached(
                &nonce,
                &aad,
                buf.as_mut_slice().into(),
                &Tag::from(tag_bytes),
            )
            .map_err(|_| CryptoError::AuthenticationFailed)?;

        if let Some(w) = writer.as_deref_mut() {
            w.write_all(&buf)?;
        }
        buf.clear();

        plaintext_bytes = plaintext_bytes
            .checked_add(pt_len as u64)
            .ok_or_else(|| CryptoError::CorruptedStream("plaintext length overflow".to_owned()))?;
        ciphertext_bytes = ciphertext_bytes
            .checked_add(CHUNK_OVERHEAD_LEN as u64 + pt_len as u64)
            .ok_or_else(|| CryptoError::CorruptedStream("ciphertext length overflow".to_owned()))?;
        chunk_index = chunk_index
            .checked_add(1)
            .ok_or_else(|| CryptoError::CorruptedStream("chunk count overflow".to_owned()))?;

        if is_final {
            let mut trailing = [0u8; 1];
            if read_exact_or_eof(reader, &mut trailing)? {
                return Err(CryptoError::CorruptedStream(
                    "unexpected trailing bytes after final chunk".to_owned(),
                ));
            }
            break;
        }
    }

    Ok(DecryptionSummary {
        file_id: header.file_id,
        chunk_size: header.chunk_size,
        chunk_count: chunk_index,
        plaintext_bytes,
        ciphertext_bytes,
    })
}

fn verify_expected_file_id(expected: Option<Uuid>, actual: Uuid) -> CryptoResult<()> {
    if let Some(exp) = expected
        && exp != actual
    {
        return Err(CryptoError::AuthenticationFailed);
    }
    Ok(())
}

fn parse_chunk_frame_header(
    frame_header: [u8; CHUNK_FRAME_HEADER_LEN],
    max_chunk_size: u32,
) -> CryptoResult<(bool, usize)> {
    let is_final = match frame_header[0] {
        FLAG_NON_FINAL => false,
        FLAG_FINAL => true,
        other => {
            return Err(CryptoError::CorruptedStream(format!(
                "invalid chunk flags byte: {other:#04x}"
            )));
        }
    };
    let pt_len = u32::from_le_bytes([
        frame_header[1],
        frame_header[2],
        frame_header[3],
        frame_header[4],
    ]);
    if pt_len > max_chunk_size {
        return Err(CryptoError::CorruptedStream(format!(
            "chunk length {pt_len} exceeds header chunk_size {max_chunk_size}"
        )));
    }
    if !is_final && pt_len != max_chunk_size {
        return Err(CryptoError::CorruptedStream(format!(
            "non-final chunk length {pt_len} does not equal chunk_size {max_chunk_size}"
        )));
    }
    Ok((is_final, pt_len as usize))
}

fn read_up_to<R: Read>(reader: &mut R, dest: &mut Vec<u8>, limit: usize) -> CryptoResult<()> {
    dest.clear();
    dest.resize(limit, 0);
    let mut filled = 0usize;
    while filled < limit {
        match reader.read(&mut dest[filled..limit]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(CryptoError::Io(err)),
        }
    }
    dest.truncate(filled);
    Ok(())
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> CryptoResult<bool> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => {
                return Err(CryptoError::CorruptedStream(
                    "unexpected EOF inside chunk frame header".to_owned(),
                ));
            }
            Ok(n) => filled += n,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(CryptoError::Io(err)),
        }
    }
    Ok(true)
}

fn read_exact_or_corrupt<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    message: &str,
) -> CryptoResult<()> {
    reader.read_exact(buf).map_err(|err| {
        if err.kind() == ErrorKind::UnexpectedEof {
            CryptoError::CorruptedStream(message.to_owned())
        } else {
            CryptoError::Io(err)
        }
    })
}
