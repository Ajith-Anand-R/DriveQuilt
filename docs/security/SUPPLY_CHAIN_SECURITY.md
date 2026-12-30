# Supply Chain Security

## Controls Active in Phase 0
1. **Lockfile Enforcement:** `Cargo.lock` committed for reproducible binary builds; release workflow uses `--locked`.
2. **`cargo-deny` (`deny.toml`):** Enforces explicit license allowlist, denies yanked crates, wildcard versions, unknown registries, and unapproved git sources.
3. **`cargo-audit`:** Weekly + PR scans against the official RustSec advisory database.
4. **GitHub Actions Pinning:** All external actions pinned to verified full 40-char commit SHAs; `persist-credentials: false`; default `permissions: contents: read`.
5. **Release Provenance (`release.yml`):** Uses `actions/attest-build-provenance` (`v4.2.2`) so Rustyard and end users can cryptographically verify binaries originated from this repository's CI.

## Ongoing Controls (Phase 1+)
- Evaluate every new crate's maintenance activity, unsafe surface, native build scripts (`build.rs`), and license before adding.
- Generate SBOM / third-party license notices (`cargo-cyclonedx` / `cargo-about`) for Phase 10 public releases.
- Keep dependencies current to stay clear of Rustyard's **Vulnerable dependencies** label (serious network-reachable advisories with fixes ≥ 3 months old).
