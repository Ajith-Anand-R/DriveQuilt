//! End-to-end CLI encryption vault workflow tests.
//!
//! Covers: vault initialization with recovery key, status, encrypt + verify,
//! original-file preservation, wrong-password rejection, corrupted-ciphertext
//! rejection without writing output, and recovery via offline recovery key.

#![allow(clippy::expect_used)]

use assert_cmd::Command;
use tempfile::TempDir;

#[test]
#[allow(clippy::too_many_lines)]
fn cli_vault_encrypt_decrypt_tamper_and_recovery_workflow() {
    let tmp = TempDir::new().expect("temp");
    let vault_dir = tmp.path().join("vault");
    let secret_file = tmp.path().join("secret.txt");
    let payload = b"DriveQuilt zero-knowledge XChaCha20-Poly1305 vault payload!";
    std::fs::write(&secret_file, payload).expect("write secret");

    // 1. Initialize vault with passphrase supplied via env var.
    let init_out = Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "correct-horse-battery-staple")
        .args([
            "--json",
            "vault",
            "init",
            vault_dir.to_str().expect("utf8"),
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let init_json: serde_json::Value = serde_json::from_slice(&init_out).expect("init json");
    let recovery_key = init_json["recovery_key"]
        .as_str()
        .expect("recovery key")
        .to_owned();

    // 2. Encrypt and verify; original file untouched; ciphertext != plaintext.
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "correct-horse-battery-staple")
        .args([
            "--json",
            "vault",
            "encrypt",
            vault_dir.to_str().expect("utf8"),
            secret_file.to_str().expect("utf8"),
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&secret_file).expect("orig"), payload);
    let enc_path = vault_dir.join("data").join("secret.txt.dqenc");
    assert!(enc_path.exists());
    let cipher = std::fs::read(&enc_path).expect("cipher");
    assert_ne!(cipher, payload);
    assert!(
        !String::from_utf8_lossy(&cipher).contains("zero-knowledge"),
        "ciphertext must not leak plaintext"
    );

    // 3. Status reports 1 encrypted file.
    let status_out = Command::cargo_bin("drivequilt")
        .expect("bin")
        .args([
            "--json",
            "vault",
            "status",
            vault_dir.to_str().expect("utf8"),
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let status_json: serde_json::Value = serde_json::from_slice(&status_out).expect("status json");
    assert_eq!(status_json["encrypted_file_count"], 1);

    // 4. Wrong password fails cleanly without creating output.
    let bad_out = tmp.path().join("bad.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "wrong-password")
        .args([
            "vault",
            "decrypt",
            vault_dir.to_str().expect("utf8"),
            "secret.txt.dqenc",
            bad_out.to_str().expect("utf8"),
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .failure();
    assert!(!bad_out.exists());

    // 5. Decrypt with correct passphrase matches byte-for-byte.
    let dec_out = tmp.path().join("decrypted.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "correct-horse-battery-staple")
        .args([
            "--json",
            "vault",
            "decrypt",
            vault_dir.to_str().expect("utf8"),
            "secret.txt.dqenc",
            dec_out.to_str().expect("utf8"),
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&dec_out).expect("dec"), payload);

    // 6. Recover using offline recovery key (without passphrase!).
    let rec_out = tmp.path().join("recovered.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_RK", &recovery_key)
        .args([
            "--json",
            "vault",
            "recover",
            vault_dir.to_str().expect("utf8"),
            "secret.txt.dqenc",
            rec_out.to_str().expect("utf8"),
            "--recovery-key-env",
            "DQ_TEST_RK",
        ])
        .assert()
        .success();
    assert_eq!(std::fs::read(&rec_out).expect("rec"), payload);

    // 7. Flip 1 byte in ciphertext -> verify & decrypt must FAIL and leave no output file.
    let mut tampered = cipher;
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    std::fs::write(&enc_path, &tampered).expect("write tampered");

    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "correct-horse-battery-staple")
        .args([
            "vault",
            "verify",
            vault_dir.to_str().expect("utf8"),
            "secret.txt.dqenc",
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .failure();

    let tamper_out = tmp.path().join("tampered.txt");
    Command::cargo_bin("drivequilt")
        .expect("bin")
        .env("DQ_TEST_PW", "correct-horse-battery-staple")
        .args([
            "vault",
            "decrypt",
            vault_dir.to_str().expect("utf8"),
            "secret.txt.dqenc",
            tamper_out.to_str().expect("utf8"),
            "--passphrase-env",
            "DQ_TEST_PW",
        ])
        .assert()
        .failure();
    assert!(!tamper_out.exists());
}
