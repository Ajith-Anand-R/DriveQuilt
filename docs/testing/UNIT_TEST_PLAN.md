# Unit Test Plan

- **`drivequilt_core`:** `VirtualPath` normalization & rejection (`..`, `\`, NUL, control chars, reserved Windows names, trailing dots/spaces); quota/byte arithmetic; duplicate filename disambiguation; capability flags.
- **`drivequilt_config` (Phase 2+):** Config round-trip serialization; secret-exclusion invariant tests on `export`.
- **`drivequilt_metadata` (Phase 3+):** Forward migration tests from every schema version; partial unique index enforcement for nullable `native_id`; FTS5 query parsing.
- **`drivequilt_pool` (Phase 6+):** Routing eligibility filtering, safety reserve math, distinct failure-domain validation, deterministic tie-breaking, explainable `RoutingDecision` snapshots (`insta`).
- **`drivequilt_sync` (Phase 7+):** Conflict matrix exhaustiveness across every `(local, remote)` transition; deletion-guard threshold calculation.
- **`drivequilt_crypto` (Phase 9+):** `XChaCha20-Poly1305` chunk AAD tamper/reorder/truncation rejection; `Argon2id` round-trip.
