# Security Architecture

## Defense-in-Depth Layers

1. **Memory & Language Safety:** `unsafe_code = "forbid"` workspace-wide; checked arithmetic on sizes/offsets; bounded buffers prevent memory exhaustion.
2. **Transport Security:** TLS 1.2/1.3 via `rustls` (`0.23.49`) with verified system/bundled CA roots. Plaintext FTP disabled by default and gated behind explicit `--allow-insecure-ftp` / UI warning.
3. **Credential Isolation:** Secrets exist only inside `drivequilt_auth` using `secrecy` + `zeroize` wrappers and native OS credential vaults (`keyring`).
4. **Input & Path Sandboxing:** All external identifiers, paths, URLs, and redirect targets pass strict validation parsers before reaching filesystem or OpenDAL calls.
5. **Local Endpoint Hardening:** Loopback-only (`127.0.0.1` / `[::1]`) streaming server with ephemeral session tokens and DNS-rebinding protections.
6. **Integrity & Recovery:** Streaming BLAKE3 hashing, non-destructive moves, durable SQLite WAL journal, and portable manifests.
7. **Supply-Chain Hygiene:** Locked builds (`--locked`), `cargo-deny` allowlists, `cargo-audit` RustSec checks, and SHA-pinned GitHub Actions.
