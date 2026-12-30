# Security Policy

Alpha Nexus handles user credentials, OAuth tokens, encryption keys, and irreplaceable personal and business files. Security and data integrity are foundational priorities.

## Reporting a Vulnerability

Do **not** open a public GitHub issue for security vulnerabilities.

Once the public repository is live, please report vulnerabilities via **GitHub Private Vulnerability Reporting** (`Security -> Report a vulnerability`) or via the maintainer security contact published prior to Phase 10 public beta.

*(Note: A dedicated security email address must be configured by the project owner before public release; see `docs/security/INCIDENT_RESPONSE.md`.)*

## What to Include

- Affected version, commit hash, or crate name
- Reproduction steps or minimal proof of concept
- Potential impact (credential exposure, path traversal, data loss, local privilege escalation, etc.)
- Any suggested remediation

## Scope & Priorities

Critical areas include:
- OAuth token / refresh token storage and accidental logging
- Local loopback HTTP/streaming API authentication and binding
- Path traversal, symlink escape, and untrusted filename handling
- Client-side encryption (`XChaCha20-Poly1305` / `Argon2id`) and key handling
- Supply-chain and dependency vulnerabilities tracked via `cargo-audit` / RustSec

## Supported Versions

Alpha Nexus is currently in **Phase 0 (pre-release)**. No production binaries have been published.
