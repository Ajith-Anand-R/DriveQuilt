# GitHub Releases Specification

Each release tag `vX.Y.Z` publishes:
- Platform-specific archives with unambiguous naming (`drivequilt-vX.Y.Z-<target>.<ext>`).
- Per-artifact `.sha256` checksum files.
- GitHub Actions build provenance attestations (`actions/attest-build-provenance`).
- Release notes summarizing features, security fixes, breaking changes, and known limitations (derived from `CHANGELOG.md`).
- Bundled license files and generated third-party notice summary.

The Linux x86-64 archive is built on `ubuntu-24.04`, the oldest Linux runtime currently verified by the release workflow. Before attestation, the workflow extracts the finished archive, checks dynamic loading of both packaged executables, and runs the packaged CLI version command. This prevents a build made on a newer runner from silently requiring newer GLIBC symbols than Ubuntu 24.04 provides. It does not prove compatibility with older distributions or every desktop session.
