# Adding a New Storage Provider

Step-by-step guide for contributors adding a provider without redesigning DriveQuilt:

1. **Check OpenDAL first:** Verify whether `opendal 0.60+` already ships a `services-<name>` feature.
2. **Verify API Terms & Auth:** Confirm official API availability, OAuth/IAM flows, rate limits, and TOS compliance. (Never scrape private endpoints.)
3. **Document first:** Add `docs/providers/<PROVIDER>.md` and update `CAPABILITY_MATRIX.md`.
4. **Add gated Cargo feature:** Add the OpenDAL service feature behind an optional Cargo feature if it pulls heavy transitive deps.
5. **Implement `StorageProvider` adapter:** Map OpenDAL `Operator`, probe exact `ProviderCapabilities`, implement control-plane extensions (quota, stable IDs, change cursor) only where natively supported.
6. **Integrate credentials cleanly:** Use `drivequilt_auth` + OS vault; add zero plaintext config fields.
7. **Pass Contract Suite:** Wire the new adapter into `drivequilt_testkit` contract tests (read, write, list, delete, range, unicode, collision, error mapping, mock/sandbox tests).
8. **Run Quality Gates:** `fmt`, `clippy`, `doc`, `test`, `cargo-deny`, `cargo-audit`.
