# Client-Side Encryption Design (Phase 9)

## Design Goals
- Optional per-folder / per-vault encryption before bytes leave the user's machine.
- Use audited, standard RustCrypto primitives—**never invent custom cryptography**.
- Support random-access range reads for media streaming without decrypting whole gigabyte files.

## Cryptographic Primitives (Verified on crates.io)
- **AEAD Cipher:** `XChaCha20-Poly1305` (`chacha20poly1305` `0.11.0`) — 256-bit key, 192-bit random nonce (eliminates practical nonce-collision risk across distributed uploads).
- **Key Derivation (Passphrase -> KEK):** `Argon2id` (`argon2` `0.6.0`) with random 16+ byte salt and documented OWASP memory/iteration parameters stored in vault header.
- **Key Hierarchy:** Master passphrase derives Key Encryption Key (KEK) -> unwraps random 256-bit Data Vault Key (DEK) -> HKDF/BLAKE3-KDF derives unique per-file subkey from `(DEK, file_id)`.

## Chunked Authenticated Format (Planned)
- File divided into fixed authenticated plaintext chunks (e.g., 64 KiB).
- Each chunk embeds its sequence index and final-chunk flag in the AEAD Associated Data (AAD) — preventing chunk reordering, truncation, or swapping attacks across files!
- Separate encrypted manifest maps encrypted remote object names to logical paths/metadata (filename encryption optional per vault).

## Key Recovery & Limitations (Honest User Disclosure)
- **Zero-knowledge means zero recovery by Alpha Innovations.** If a user loses both their passphrase and their offline recovery key, encrypted data is permanently unrecoverable.
- Enabling encryption requires an explicit recovery-key export & confirmation step.
- Encrypted files cannot be previewed natively inside Google Drive / OneDrive web interfaces.
