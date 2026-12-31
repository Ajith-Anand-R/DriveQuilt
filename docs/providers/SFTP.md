# SFTP Provider Design (Phase 8)

## Integration Strategy
- Backend: Apache OpenDAL `services-sftp` (`0.60.0`).
- Ideal for Linux servers, Raspberry Pi, home NAS boxes, and Termux/Android personal servers.

## Security & Capability Notes
- **Strict Host-Key Verification:** Verify server host keys against `known_hosts` or explicit user TOFU confirmation; **reject silently changed host keys** to prevent MITM attacks.
- **Auth:** Prefer Ed25519/ECDSA SSH keys (passphrase/agent) over passwords; never persist plaintext passwords.
- **Capabilities:** No native server-side `copy` or `presign`; copies stream through the transfer engine. Supports range reads and offset writes.
- **Conditional create:** Legacy `Fail`/`Skip` streaming writers fail fast on existing targets and pass OpenDAL `if_not_exists` (`OpenFlags::EXCLUDE`). `create_no_replace` remains `false` until live SSH/SFTP server compliance is validated.
