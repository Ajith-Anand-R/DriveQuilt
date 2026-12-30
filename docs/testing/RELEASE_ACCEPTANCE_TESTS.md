# Release Acceptance Tests (Phase 10 Gate)

Before cutting any public release tag (`v0.x.y` or `v1.0.0`):

1. All CI workflows green across Windows, Linux, and macOS (including MSRV `1.95`).
2. `cargo-audit` and `cargo-deny` pass with zero unexplained high/critical vulnerabilities.
3. Clean-machine install test (no Rust toolchain installed) verifies launch, local folder add, index, search, copy, move, and uninstall.
4. No plaintext tokens/credentials found anywhere in config, DB, or logs after live smoke test.
5. SHA-256 checksums and GitHub Actions `attest-build-provenance` verification pass.
6. Rustyard registry dry-run check passes locally against the published GitHub tag.
7. License files, privacy policy URL, `CHANGELOG.md`, and third-party notices match the release tag.
