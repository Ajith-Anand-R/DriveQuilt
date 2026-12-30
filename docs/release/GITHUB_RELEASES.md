# GitHub Releases Specification

Each release tag `vX.Y.Z` publishes:
- Platform-specific archives with unambiguous naming (`alpha-nexus-vX.Y.Z-<target>.<ext>`).
- Per-artifact `.sha256` checksum files.
- GitHub Actions build provenance attestations (`actions/attest-build-provenance`).
- Release notes summarizing features, security fixes, breaking changes, and known limitations (derived from `CHANGELOG.md`).
- Bundled license files and generated third-party notice summary.
