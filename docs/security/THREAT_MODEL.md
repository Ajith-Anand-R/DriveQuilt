# Threat Model

## Assets Protected
1. OAuth access/refresh tokens, S3 secret keys, WebDAV/SFTP passwords, SSH private keys.
2. User files (confidentiality, integrity, availability) across local and remote providers.
3. Encryption master keys and file recovery manifests (Phase 9).
4. Local metadata catalog (filenames, folder structures, sizes, hashes).

## Trust Boundaries
- User machine <-> Remote cloud/object/protocol APIs (untrusted responses, malicious filenames, MITM attempts).
- User OS process <-> Loopback HTTP streaming server (`127.0.0.1` — accessible to other local processes/browser tabs if unauthenticated!).
- Alpha Nexus <-> Local filesystem & external drives (symlinks, race conditions, path traversal).
- Alpha Nexus <-> Cargo dependency graph & GitHub Actions CI supply chain.

## Threat Matrix & Mitigations

| Threat | Mitigation | Verification |
| --- | --- | --- |
| Credential theft from config files | Store secrets exclusively in OS credential vault (`keyring`); config export strips secrets | Unit + grep/snapshot tests on export |
| OAuth CSRF / interception on desktop | RFC 7636 PKCE (`S256`), random `state`, loopback ephemeral redirect, strict timeout | OAuth state-mismatch tests |
| Path traversal (`../`, `..\\`, NUL, `CON`) | Strict `VirtualPath` parser + canonicalized root containment check on local writes | Property tests (`proptest`) & fuzzing |
| Symlink escape on local backup/copy | Never follow symlinks escaping configured root by default; explicit opt-in flag with warnings | Symlink integration tests |
| Unsafe archive extraction | Do not auto-extract archives; if added later, enforce path validation + size/ratio zip-bomb limits | N/A until feature added |
| Untrusted provider filenames | Separate `display_name` from sanitized OS target names; reject control chars | Edge-case filename tests |
| Sensitive data in logs/errors | `secrecy::SecretString`, custom `Debug` redactors, tracing scrub discipline | Log-capture assertion tests |
| Supply-chain compromise | `cargo-deny`, `cargo-audit`, SHA-pinned CI actions, `actions/attest-build-provenance` | Weekly CI security job |
| Malicious/corrupted provider responses | Bounded HTTP body sizes, strict TLS (`rustls`), JSON schema parsing, content-length & checksum verification | `wiremock` malformed response tests |
| Accidental/silent file deletion | No silent overwrites; verify dst before src delete on move; sync deletion-percentage guard; trash preference | Fault-injection & dry-run tests |
| Unauthorized local loopback access | Bind `127.0.0.1`/`[::1]` only; per-session cryptographic token; strict `Host` check | Unauthorized curl/HTTP tests |
| Key loss for encrypted files | Clear user warning + forced offline recovery key acknowledgment before enabling encryption | UX & recovery drill tests |
