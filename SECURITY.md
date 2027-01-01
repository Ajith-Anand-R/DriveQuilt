# Security Policy

DriveQuilt handles user credentials, OAuth tokens, encryption keys, and irreplaceable personal and business files. Security and data integrity are foundational priorities.

## Reporting a Vulnerability

Do **not** open a public GitHub issue for security vulnerabilities.

Report vulnerabilities through [GitHub Private Vulnerability Reporting](https://github.com/Ajith-Anand-R/DriveQuilt/security/advisories/new). This repository has private reporting enabled. Do not include secrets or personal file contents in the report.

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

`0.1.x` is an experimental public preview. Security reports for the latest published preview are welcome; production support guarantees are not offered.
