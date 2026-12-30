//! Integration tests for `drivequilt_crypto` vault headers, KDF validation,
//! offline recovery keys, chunked authenticated encryption, random-access
//! decryption, tamper resistance, and secret redaction.

use std::io::{self, Cursor, Read};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use drivequilt_crypto::{
    Argon2Params, CHUNK_OVERHEAD_LEN, CryptoError, CryptoVault, DEFAULT_CHUNK_SIZE,
    FILE_HEADER_LEN, KeyMaterial, RecoveryKey, SecretString, VAULT_FORMAT_VERSION, VaultHeader,
    verify_recovery_key,
};
use secrecy::ExposeSecret;
use uuid::Uuid;

fn test_passphrase(value: &str) -> SecretString {
    SecretString::from(value.to_owned())
}

fn deterministic_bytes(len: usize, seed: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut state = seed;
    for i in 0..len {
        state = state
            .wrapping_mul(31)
            .wrapping_add(u8::try_from(i % 251).unwrap_or(0))
            .wrapping_add(7);
        out.push(state);
    }
    out
}

fn chunk_frame_stride(chunk_size: u32) -> usize {
    chunk_size as usize + CHUNK_OVERHEAD_LEN
}

struct TinyReader<'a> {
    data: &'a [u8],
    offset: usize,
    max_step: usize,
}

impl<'a> TinyReader<'a> {
    fn new(data: &'a [u8], max_step: usize) -> Self {
        Self {
            data,
            offset: 0,
            max_step,
        }
    }
}

impl Read for TinyReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.data.len().saturating_sub(self.offset);
        if remaining == 0 {
            return Ok(0);
        }
        let n = buf.len().min(self.max_step).min(remaining);
        buf[..n].copy_from_slice(&self.data[self.offset..self.offset + n]);
        self.offset += n;
        Ok(n)
    }
}

#[test]
fn round_trip_boundary_sizes() {
    let pass = test_passphrase("correct horse battery staple");
    let (vault, header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let unlocked = CryptoVault::unlock(&header, &pass).expect("unlock");

    let chunk_size = DEFAULT_CHUNK_SIZE as usize;
    let cases = [
        (0usize, 1u64),
        (1, 1),
        (chunk_size, 1),
        (chunk_size + 1, 2),
        (300 * 1024, 5),
    ];

    for (len, expected_chunks) in cases {
        let plaintext = deterministic_bytes(len, u8::try_from(len % 255).unwrap_or(1));
        let file_id = Uuid::new_v4();

        let mut ciphertext = Vec::new();
        let enc = vault
            .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
            .expect("encrypt");
        assert_eq!(enc.file_id, file_id);
        assert_eq!(enc.chunk_size, DEFAULT_CHUNK_SIZE);
        assert_eq!(enc.chunk_count, expected_chunks);
        assert_eq!(enc.plaintext_bytes, len as u64);
        assert_eq!(enc.ciphertext_bytes, ciphertext.len() as u64);

        let verify = unlocked
            .verify_encrypted_stream(&mut Cursor::new(&ciphertext))
            .expect("verify");
        assert_eq!(verify.file_id, file_id);
        assert_eq!(verify.chunk_count, expected_chunks);
        assert_eq!(verify.plaintext_bytes, len as u64);

        let mut decrypted = Vec::new();
        let dec = unlocked
            .decrypt_reader_to_writer(&mut Cursor::new(&ciphertext), &mut decrypted)
            .expect("decrypt");
        assert_eq!(dec.plaintext_bytes, len as u64);
        assert_eq!(dec.chunk_count, expected_chunks);
        assert_eq!(decrypted, plaintext);
    }
}

#[test]
fn round_trip_handles_short_reads() {
    let pass = test_passphrase("short-read-pass");
    let (vault, _header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let plaintext = deterministic_bytes(150 * 1024 + 37, 0xA5);
    let file_id = Uuid::new_v4();

    let mut ciphertext = Vec::new();
    let enc = vault
        .encrypt_reader_to_writer(
            file_id,
            &mut TinyReader::new(&plaintext, 13),
            &mut ciphertext,
        )
        .expect("encrypt with tiny reads");
    assert_eq!(enc.chunk_count, 3);

    let mut decrypted = Vec::new();
    vault
        .decrypt_reader_to_writer(&mut TinyReader::new(&ciphertext, 19), &mut decrypted)
        .expect("decrypt with tiny reads");
    assert_eq!(decrypted, plaintext);
}

#[test]
fn random_access_decrypt_chunk() {
    let pass = test_passphrase("stream-pass");
    let (vault, _header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let plaintext = deterministic_bytes(300 * 1024, 0x42);
    let file_id = Uuid::new_v4();
    let chunk_size = DEFAULT_CHUNK_SIZE as usize;

    let mut ciphertext = Vec::new();
    let summary = vault
        .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
        .expect("encrypt");
    assert_eq!(summary.chunk_count, 5);

    let mut cursor = Cursor::new(ciphertext.as_slice());

    let first = vault.decrypt_chunk(&mut cursor, 0).expect("chunk 0");
    assert_eq!(first.chunk_index, 0);
    assert!(!first.is_final);
    assert_eq!(first.plaintext, plaintext[..chunk_size]);

    let mid = vault.decrypt_chunk(&mut cursor, 2).expect("chunk 2");
    assert_eq!(mid.chunk_index, 2);
    assert!(!mid.is_final);
    assert_eq!(mid.plaintext, plaintext[2 * chunk_size..3 * chunk_size]);

    let last = vault.decrypt_chunk(&mut cursor, 4).expect("chunk 4");
    assert_eq!(last.chunk_index, 4);
    assert!(last.is_final);
    assert_eq!(last.plaintext, plaintext[4 * chunk_size..]);

    let oob = vault.decrypt_chunk(&mut cursor, 5);
    assert!(matches!(
        oob,
        Err(CryptoError::InvalidChunkIndex { chunk_index: 5 })
    ));

    let wrong_file = vault.decrypt_chunk_for_file(Uuid::new_v4(), &mut cursor, 0);
    assert!(matches!(wrong_file, Err(CryptoError::AuthenticationFailed)));
}

#[test]
fn wrong_passphrase_and_empty_passphrase_rejected() {
    let pass = test_passphrase("right-passphrase");
    let wrong = test_passphrase("wrong-passphrase");
    let empty = test_passphrase("");

    assert!(matches!(
        CryptoVault::init_with_params(&empty, Argon2Params::fast_test()),
        Err(CryptoError::EmptyPassphrase)
    ));

    let (mut vault, header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");

    assert!(CryptoVault::verify_header(&header, &pass).expect("verify ok"));
    assert!(!CryptoVault::verify_header(&header, &wrong).expect("verify wrong"));
    assert!(matches!(
        CryptoVault::unlock(&header, &wrong),
        Err(CryptoError::InvalidPassphrase)
    ));
    assert!(matches!(
        vault.change_passphrase(&wrong, &test_passphrase("new-pass")),
        Err(CryptoError::InvalidPassphrase)
    ));
    assert!(matches!(
        vault.change_passphrase(&pass, &empty),
        Err(CryptoError::EmptyPassphrase)
    ));
}

#[test]
fn recovery_key_unlock_verify_and_passphrase_rotation() {
    let old_pass = test_passphrase("initial-passphrase-123");
    let new_pass = test_passphrase("rotated-passphrase-456");

    let (mut vault, header_without_recovery) =
        CryptoVault::init_with_params(&old_pass, Argon2Params::fast_test()).expect("init");
    let random_recovery = RecoveryKey::generate().expect("gen recovery");
    assert!(matches!(
        verify_recovery_key(&header_without_recovery, &random_recovery),
        Err(CryptoError::RecoveryNotConfigured)
    ));
    assert!(matches!(
        CryptoVault::unlock_with_recovery(&header_without_recovery, &random_recovery),
        Err(CryptoError::RecoveryNotConfigured)
    ));

    let (vault_with_rec, initial_header, recovery_key) =
        CryptoVault::init_with_recovery(&old_pass, Argon2Params::fast_test())
            .expect("init_with_recovery");
    let _ = vault;
    vault = vault_with_rec;

    // Export grouped string and parse it back with extra whitespace.
    let exported = recovery_key.export_grouped();
    assert!(exported.expose_secret().contains('-'));
    let parsed_recovery =
        RecoveryKey::parse(&format!("  {}\n ", exported.expose_secret())).expect("parse");
    let ungrouped = exported.expose_secret().replace('-', "");
    let parsed_ungrouped = RecoveryKey::parse(&ungrouped).expect("parse ungrouped");

    assert!(verify_recovery_key(&initial_header, &parsed_recovery).expect("verify recovery"));
    assert!(verify_recovery_key(&initial_header, &parsed_ungrouped).expect("verify ungrouped"));
    assert!(!verify_recovery_key(&initial_header, &random_recovery).expect("verify wrong"));

    // Encrypt a file under the initial passphrase.
    let file_id = Uuid::new_v4();
    let plaintext = deterministic_bytes(140 * 1024, 0x77);
    let mut ciphertext = Vec::new();
    vault
        .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
        .expect("encrypt");

    // Rotate passphrase without re-encrypting the file.
    let rotated_header = vault
        .change_passphrase(&old_pass, &new_pass)
        .expect("change passphrase");
    assert_eq!(rotated_header.vault_id, initial_header.vault_id);
    assert_eq!(rotated_header.created_at, initial_header.created_at);
    assert_ne!(rotated_header.salt, initial_header.salt);
    assert_ne!(
        rotated_header.wrapped_dek.nonce,
        initial_header.wrapped_dek.nonce
    );

    // Old passphrase fails, new passphrase unlocks and decrypts existing file.
    assert!(matches!(
        CryptoVault::unlock(&rotated_header, &old_pass),
        Err(CryptoError::InvalidPassphrase)
    ));
    let reopened = CryptoVault::unlock(&rotated_header, &new_pass).expect("unlock with new");
    let mut out_new = Vec::new();
    reopened
        .decrypt_reader_to_writer_for_file(file_id, &mut Cursor::new(&ciphertext), &mut out_new)
        .expect("decrypt with new");
    assert_eq!(out_new, plaintext);

    // Recovery key STILL unlocks after passphrase rotation!
    let recovered =
        CryptoVault::unlock_with_recovery(&rotated_header, &parsed_recovery).expect("recover");
    let mut out_rec = Vec::new();
    recovered
        .decrypt_reader_to_writer(&mut Cursor::new(&ciphertext), &mut out_rec)
        .expect("decrypt via recovery");
    assert_eq!(out_rec, plaintext);

    // Malformed recovery keys rejected.
    for bad in ["", "not-base64!!!", "AAAA", "éééé"] {
        assert!(matches!(
            RecoveryKey::parse(bad),
            Err(CryptoError::InvalidRecoveryKey)
        ));
    }
}

#[test]
fn one_bit_ciphertext_tag_flags_and_header_tamper_rejected() {
    let pass = test_passphrase("tamper-pass");
    let (vault, header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let plaintext = deterministic_bytes(200 * 1024, 0x19);
    let file_id = Uuid::new_v4();

    let mut ciphertext = Vec::new();
    vault
        .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
        .expect("encrypt");

    // Flip 1 bit inside chunk 0 ciphertext body.
    let mut ct_tampered = ciphertext.clone();
    ct_tampered[FILE_HEADER_LEN + 10] ^= 0x01;
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&ct_tampered)),
        Err(CryptoError::AuthenticationFailed)
    ));
    assert!(matches!(
        vault.decrypt_reader_to_writer(&mut Cursor::new(&ct_tampered), &mut Vec::new()),
        Err(CryptoError::AuthenticationFailed)
    ));
    assert!(matches!(
        vault.decrypt_chunk(&mut Cursor::new(ct_tampered.as_slice()), 0),
        Err(CryptoError::AuthenticationFailed)
    ));

    // Flip 1 bit inside chunk 0 Poly1305 tag.
    let mut tag_tampered = ciphertext.clone();
    let tag_pos = FILE_HEADER_LEN + chunk_frame_stride(DEFAULT_CHUNK_SIZE) - 1;
    tag_tampered[tag_pos] ^= 0x80;
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&tag_tampered)),
        Err(CryptoError::AuthenticationFailed)
    ));

    // Flip chunk 0 flags byte from non-final (0x00) to final (0x01).
    let mut flag_tampered = ciphertext.clone();
    flag_tampered[FILE_HEADER_LEN] = 0x01;
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&flag_tampered)),
        Err(CryptoError::AuthenticationFailed)
    ));

    // Tamper VaultHeader wrapped DEK, salt, and vault_id (AAD binding).
    let mut bad_dek = header.clone();
    bad_dek.wrapped_dek.ciphertext[0] ^= 0x01;
    assert!(matches!(
        CryptoVault::unlock(&bad_dek, &pass),
        Err(CryptoError::InvalidPassphrase)
    ));

    let mut bad_salt = header.clone();
    bad_salt.salt[0] ^= 0x01;
    assert!(matches!(
        CryptoVault::unlock(&bad_salt, &pass),
        Err(CryptoError::InvalidPassphrase)
    ));

    let mut bad_id = header;
    bad_id.vault_id = Uuid::new_v4();
    assert!(matches!(
        CryptoVault::unlock(&bad_id, &pass),
        Err(CryptoError::InvalidPassphrase)
    ));
}

#[test]
fn chunk_swap_rejected() {
    let pass = test_passphrase("swap-pass");
    let (vault, _header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let plaintext = deterministic_bytes(300 * 1024, 0x33);
    let file_id = Uuid::new_v4();

    let mut ciphertext = Vec::new();
    vault
        .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
        .expect("encrypt");

    let stride = chunk_frame_stride(DEFAULT_CHUNK_SIZE);
    let c0_start = FILE_HEADER_LEN;
    let c1_start = c0_start + stride;
    let c2_start = c1_start + stride;

    let mut swapped = ciphertext.clone();
    let chunk0 = ciphertext[c0_start..c1_start].to_vec();
    let chunk1 = ciphertext[c1_start..c2_start].to_vec();
    swapped[c0_start..c1_start].copy_from_slice(&chunk1);
    swapped[c1_start..c2_start].copy_from_slice(&chunk0);

    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&swapped)),
        Err(CryptoError::AuthenticationFailed)
    ));
    assert!(matches!(
        vault.decrypt_chunk(&mut Cursor::new(swapped.as_slice()), 0),
        Err(CryptoError::AuthenticationFailed)
    ));
    assert!(matches!(
        vault.decrypt_chunk(&mut Cursor::new(swapped.as_slice()), 1),
        Err(CryptoError::AuthenticationFailed)
    ));
}

#[test]
fn truncation_and_trailing_bytes_rejected() {
    let pass = test_passphrase("truncate-pass");
    let (vault, _header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let plaintext = deterministic_bytes(300 * 1024, 0x55);
    let file_id = Uuid::new_v4();

    let mut ciphertext = Vec::new();
    vault
        .encrypt_reader_to_writer(file_id, &mut Cursor::new(&plaintext), &mut ciphertext)
        .expect("encrypt");

    let stride = chunk_frame_stride(DEFAULT_CHUNK_SIZE);

    // Drop the final chunk completely (4 valid non-final chunks remain).
    let missing_final = &ciphertext[..FILE_HEADER_LEN + 4 * stride];
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(missing_final)),
        Err(CryptoError::CorruptedStream(_))
    ));
    assert!(matches!(
        vault.decrypt_reader_to_writer(&mut Cursor::new(missing_final), &mut Vec::new()),
        Err(CryptoError::CorruptedStream(_))
    ));

    // Truncate mid-tag.
    let mid_tag = &ciphertext[..ciphertext.len() - 5];
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(mid_tag)),
        Err(CryptoError::CorruptedStream(_))
    ));

    // Truncate 0-byte encrypted stream to header only.
    let mut empty_ct = Vec::new();
    vault
        .encrypt_reader_to_writer(Uuid::new_v4(), &mut Cursor::new(&[]), &mut empty_ct)
        .expect("encrypt empty");
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&empty_ct[..FILE_HEADER_LEN])),
        Err(CryptoError::CorruptedStream(_))
    ));

    // Append trailing garbage after the final chunk.
    let mut extended = ciphertext;
    extended.push(0x00);
    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&extended)),
        Err(CryptoError::CorruptedStream(_))
    ));
}

#[test]
fn cross_file_chunk_swap_rejected() {
    let pass = test_passphrase("cross-file-pass");
    let (vault, _header) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");

    let plain_a = deterministic_bytes(200 * 1024, 0x11);
    let plain_b = deterministic_bytes(200 * 1024, 0x22);
    let file_a = Uuid::new_v4();
    let file_b = Uuid::new_v4();

    let mut ct_a = Vec::new();
    let mut ct_b = Vec::new();
    vault
        .encrypt_reader_to_writer(file_a, &mut Cursor::new(&plain_a), &mut ct_a)
        .expect("encrypt A");
    vault
        .encrypt_reader_to_writer(file_b, &mut Cursor::new(&plain_b), &mut ct_b)
        .expect("encrypt B");

    let stride = chunk_frame_stride(DEFAULT_CHUNK_SIZE);
    let mut mixed = ct_a.clone();
    mixed[FILE_HEADER_LEN..FILE_HEADER_LEN + stride]
        .copy_from_slice(&ct_b[FILE_HEADER_LEN..FILE_HEADER_LEN + stride]);

    assert!(matches!(
        vault.verify_encrypted_stream(&mut Cursor::new(&mixed)),
        Err(CryptoError::AuthenticationFailed)
    ));
    assert!(matches!(
        vault.decrypt_chunk(&mut Cursor::new(mixed.as_slice()), 0),
        Err(CryptoError::AuthenticationFailed)
    ));

    // Replacing entire file A with file B is caught when expected file_id is checked.
    assert!(matches!(
        vault.decrypt_reader_to_writer_for_file(file_a, &mut Cursor::new(&ct_b), &mut Vec::new()),
        Err(CryptoError::AuthenticationFailed)
    ));
}

#[test]
fn debug_and_display_redact_all_secrets() {
    let pass_text = "ultra-secret-passphrase-98765";
    let pass = test_passphrase(pass_text);
    let (vault, header, recovery_key) =
        CryptoVault::init_with_recovery(&pass, Argon2Params::fast_test()).expect("init");

    let recovery_b64 = recovery_key.export_grouped();
    let recovery_fragment = &recovery_b64.expose_secret()[..9];
    let wrapped_b64 = BASE64_STANDARD.encode(header.wrapped_dek.ciphertext);
    let salt_b64 = BASE64_STANDARD.encode(header.salt);
    let key_mat = KeyMaterial::generate().expect("key material");
    let key_byte_marker = format!("{:?}", key_mat.as_bytes());

    let outputs = [
        format!("{header:?}"),
        format!("{header}"),
        format!("{:?}", header.wrapped_dek),
        format!("{vault:?}"),
        format!("{recovery_key:?}"),
        format!("{key_mat:?}"),
    ];

    for rendered in &outputs {
        assert!(
            !rendered.contains(pass_text),
            "leaked passphrase in {rendered}"
        );
        assert!(
            !rendered.contains(recovery_fragment),
            "leaked recovery key in {rendered}"
        );
        assert!(
            !rendered.contains(&wrapped_b64),
            "leaked wrapped DEK in {rendered}"
        );
        assert!(!rendered.contains(&salt_b64), "leaked salt in {rendered}");
        assert!(
            !rendered.contains(&key_byte_marker),
            "leaked raw key bytes in {rendered}"
        );
    }

    assert!(format!("{vault:?}").contains("[REDACTED]"));
    assert!(format!("{recovery_key:?}").contains("[REDACTED]"));
    assert!(format!("{key_mat:?}").contains("[REDACTED]"));
}

#[test]
fn vault_header_json_and_binary_round_trip_and_validation() {
    let pass = test_passphrase("header-rt-pass");
    let (_v1, header_no_rec) =
        CryptoVault::init_with_params(&pass, Argon2Params::fast_test()).expect("init");
    let (_v2, header_with_rec, _rec) =
        CryptoVault::init_with_recovery(&pass, Argon2Params::fast_test()).expect("init rec");

    for header in [header_no_rec, header_with_rec] {
        let json = header.to_json().expect("to_json");
        let from_json = VaultHeader::from_json(&json).expect("from_json");
        assert_eq!(from_json, header);

        let bytes = header.to_bytes().expect("to_bytes");
        let from_bytes = VaultHeader::from_bytes(&bytes).expect("from_bytes");
        assert_eq!(from_bytes, header);

        // Trailing bytes rejected.
        let mut with_trailing = bytes.clone();
        with_trailing.push(0x42);
        assert!(matches!(
            VaultHeader::from_bytes(&with_trailing),
            Err(CryptoError::InvalidHeader(_))
        ));

        // Bad magic rejected.
        let mut bad_magic = bytes.clone();
        bad_magic[0] ^= 0xFF;
        assert!(matches!(
            VaultHeader::from_bytes(&bad_magic),
            Err(CryptoError::InvalidMagic)
        ));

        // Unsupported version rejected.
        let mut bad_ver = bytes;
        bad_ver[8..10].copy_from_slice(&(VAULT_FORMAT_VERSION + 1).to_le_bytes());
        assert!(matches!(
            VaultHeader::from_bytes(&bad_ver),
            Err(CryptoError::UnsupportedVersion { .. })
        ));
    }
}

#[test]
fn argon2_param_validation_enforces_production_floors() {
    let owasp = Argon2Params::owasp_default();
    assert!(owasp.is_production_grade());
    assert!(owasp.validate_production().is_ok());

    let fast = Argon2Params::fast_test();
    assert!(!fast.is_production_grade());
    assert!(fast.validate_production().is_err());
    assert!(fast.validate_structural().is_ok());

    assert!(Argon2Params::new(64, 1, 1).is_err());
    assert!(Argon2Params::new(owasp.mem_kib, 1, 1).is_err());
    assert!(Argon2Params::new(owasp.mem_kib, 2, 0).is_err());
    assert!(Argon2Params::new_for_testing(4, 1, 1).is_err());
    assert!(Argon2Params::new_for_testing(64, 0, 1).is_err());
    assert!(Argon2Params::new_for_testing(64, 1, 1).is_ok());
}

#[test]
fn owasp_default_init_and_unlock_smoke_test() {
    let pass = test_passphrase("owasp-default-passphrase");
    let (vault, header) = CryptoVault::init(&pass).expect("owasp init");
    assert!(header.kdf.is_production_grade());

    let mut ct = Vec::new();
    vault
        .encrypt_reader_to_writer(Uuid::new_v4(), &mut Cursor::new(b"hello vault"), &mut ct)
        .expect("encrypt");

    let unlocked = CryptoVault::unlock(&header, &pass).expect("owasp unlock");
    let mut pt = Vec::new();
    unlocked
        .decrypt_reader_to_writer(&mut Cursor::new(&ct), &mut pt)
        .expect("decrypt");
    assert_eq!(pt, b"hello vault");
}
