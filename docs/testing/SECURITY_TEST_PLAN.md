# Security Test Plan

- **Path Traversal & Smuggling:** Property tests throwing arbitrary `..`, mixed slashes, URL-encoded `%2e%2e`, NUL, and Windows device names at `VirtualPath` and local FS writers.
- **Symlink Escape:** Tests confirming local copy/backup refuses symlinks targeting outside configured root by default.
- **OAuth State & PKCE:** Negative tests confirming mismatched `state`, missing `code`, or expired callback port are rejected cleanly.
- **Credential & Log Redaction:** Capture `tracing` output during auth/error flows and assert zero appearance of synthetic secret tokens.
- **Config Export Cleanliness:** Export populated config with mock accounts and assert zero secrets/tokens appear anywhere in output.
- **Loopback Server Hardening:** Verify non-loopback bind is rejected; unauthorized requests receive `401`/`403`; invalid `Host` headers rejected.
- **Continuous Supply Chain:** `cargo-audit` + `cargo-deny` in CI.
