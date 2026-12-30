# Release Strategy

- **Pre-release track:** `0.1.0-alpha.N` (Phases 1–9 internal/community testing) -> `0.1.0-beta.N` (Phase 10 public beta).
- **Stable track:** `0.1.0` -> `1.0.0` once storage pooling, transfer recovery, desktop UI, and real-world OAuth flows are proven reliable.
- **Distribution channels (Phase 10+):**
  1. **GitHub Releases** (primary source of truth with SHA-256 checksums and build provenance attestation).
  2. **Rustyard** (`registry/apps/alpha-nexus.toml` PR once public release + license exist).
  3. **Package managers (post-v0.1):** WinGet, Scoop, Homebrew, Flatpak / AppImage, Cargo (`cargo-binstall`).
