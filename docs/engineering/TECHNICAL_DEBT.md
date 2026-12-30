# Technical Debt Register

| ID | Area | Description | Severity | Resolution Phase |
| --- | --- | --- | --- | --- |
| TD-01 | Licensing | Root `LICENSE` is a pending-approval notice, not finalized MIT/Apache-2.0 text | High (blocks release) | Before public GitHub repo / Phase 10 |
| TD-02 | Toolchain | WSL Ubuntu 24.04 lacks `rustup`/desktop dev libraries for local Linux builds | Low | Install when testing Linux GUI locally |
| TD-03 | Unused Workspace Deps | Planned crates (`serde_json`, `toml`, `reqwest`, `rusqlite`, etc.) kept out of root `Cargo.toml` until consumed to avoid Rust 1.100 warnings | Low (intentional) | Add in target phase per `DEPENDENCY_MATRIX.md` |
| TD-04 | Iced UI Probe | `iced 0.14.0` not yet compile-tested in an isolated GUI probe (last updated 2025-12-07) | Medium | Verify at start of Phase 5 (fallback: `egui` / `gpui` reassessment) |
| TD-05 | Google OAuth Verification | Public production `drive` vs `drive.file` scope choice requires owner decision + verification lead time | High (blocks public Drive users) | Decide prior to Phase 2 / submit before Phase 10 |
| TD-06 | Alpha Cloud Protocol | Exact Alpha Cloud server API spec (REST/WebDAV/auth) needs formal documentation inside `docs/providers/ALPHA_CLOUD.md` | Medium | Confirm before Phase 2 implementation |
