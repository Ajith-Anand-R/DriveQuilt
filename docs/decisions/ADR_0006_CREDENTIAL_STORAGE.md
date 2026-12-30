# ADR-0006: OS Credential Vaults via `keyring`

- **Status:** Accepted (compile-verified in Phase 0 `compat_core`)
- **Context:** Alpha Nexus stores sensitive OAuth refresh tokens, S3 keys, and WebDAV/SFTP passwords for multiple accounts per user.
- **Alternatives:** Plaintext config TOML (unacceptable security risk), custom encrypted file with hardcoded key (security theater), mandatory passphrase vault on every startup (poor consumer UX).
- **Selected Approach:** Native OS vaults via `keyring 4.2.0` / `keyring-core 1.1.1` (Windows Credential Manager, macOS Keychain, Linux Secret Service) with `secrecy` + `zeroize` in memory.
- **Tradeoffs:** Windows Credential Manager entry size limits require compact payloads; headless Linux without D-Bus Secret Service needs explicit error messaging (optional encrypted file vault considered in Phase 9).
- **Consequences:** Zero plaintext credentials on disk, seamless consumer UX.
- **Reconsider If:** Platform vault limits block specific multi-token flows without clean chunking.
