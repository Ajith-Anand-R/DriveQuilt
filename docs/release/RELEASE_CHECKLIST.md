# Release Checklist (Phase 10)

- [ ] Owner has finalized open-source license (`LICENSE-MIT` / `LICENSE-APACHE`).
- [ ] All acceptance tests in `RELEASE_ACCEPTANCE_TESTS.md` pass.
- [ ] `CHANGELOG.md` and workspace version updated consistently.
- [ ] `cargo deny check` and `cargo audit` pass cleanly.
- [ ] Third-party notices / SBOM generated.
- [ ] Privacy Policy & Terms URLs live and verified.
- [ ] Tag `vX.Y.Z` pushed to public repo -> `release.yml` produces attested binaries + SHA-256 checksums.
- [ ] Clean-machine install/smoke test completed on Windows (and Linux/macOS where packaged).
- [ ] Rustyard registry PR opened and CI passes (`✅ Ready`).
