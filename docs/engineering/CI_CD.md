# CI/CD Pipeline Architecture

Three GitHub Actions workflow files exist under `.github/workflows/`:

1. **`ci.yml`** (runs on push/PR to `main`):
   - `format-and-lint`: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`.
   - `test-matrix`: `ubuntu-latest`, `windows-latest`, `macos-latest` running `cargo check` and `cargo test --workspace`.
   - `msrv-check`: Verifies compilation on Rust `1.95` (MSRV floor from `opendal 0.60.0`).
2. **`security.yml`** (runs on dependency/manifest changes + weekly Monday cron):
   - Runs `cargo audit` (RustSec database) and `cargo deny check` (licenses, bans, sources, advisories).
3. **`release.yml`** (template — runs only on `v*.*.*` tags starting Phase 10):
   - Builds Windows MSVC, Linux, and macOS release binaries with `--locked`.
   - Generates SHA-256 checksums.
   - Attests build provenance via `actions/attest-build-provenance` (required for Rustyard **Verified Build** badge!).

## Supply-Chain Hardening
- Default `permissions: contents: read` at workflow level; write/attestation permissions scoped solely to release build job.
- `persist-credentials: false` on every `actions/checkout` step.
- Every third-party action is pinned to its verified **full 40-character Git commit SHA** (fetched live during Phase 0).
- Zero production secrets stored in repository during Phase 0.
