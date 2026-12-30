# Credential Storage

## Storage Backend (`keyring` `4.2.0` / `keyring-core` `1.1.1`)
| Platform | Native Vault | Notes |
| --- | --- | --- |
| Windows | Windows Credential Manager | Per-user DPAPI-protected store; watch entry size limits (~2560 bytes UTF-16 per blob — store compact JSON or split large token blobs cleanly!) |
| macOS | macOS Keychain | Per-user login keychain |
| Linux | Secret Service API (GNOME Keyring / KWallet) | Requires D-Bus Secret Service daemon; warn clearly on headless Linux |

## Hard Prohibitions
- **Never** write OAuth refresh tokens, S3 secret keys, passwords, or private keys in plaintext `config.toml`, SQLite, `.env`, crash dumps, or logs.
- **Never** include credentials in config export files (`export` explicitly omits secret fields and validates with a unit test).
- **Never** store a hardcoded master key inside the binary or repository.

## Headless / Vault-Unavailable Fallback
On headless Linux servers without Secret Service, fail loudly with actionable setup instructions rather than silently falling back to plaintext disk storage. An explicit opt-in encrypted local vault file unlocked via user passphrase (`Argon2id` + `XChaCha20-Poly1305`) may be evaluated in Phase 9 for CLI automation.

## In-Memory Hygiene
Wrap in-memory tokens and keys in `secrecy::SecretString` / `Zeroizing<Vec<u8>>` so `Drop` zeroes sensitive buffers and `Debug` prints `[REDACTED]`.
