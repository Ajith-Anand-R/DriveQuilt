# ADR-0009: Proposed License Selection (`MIT OR Apache-2.0`)

- **Status:** **Accepted & Finalized (Project Owner Approved 2026-12-30)**
- **Context:** Public distribution on GitHub and Rustyard requires a recognized OSI license.
- **Alternatives:** `MIT`-only, `Apache-2.0`-only, `GPL-3.0-only` / `AGPL-3.0-only`.
- **Selected Approach (Recommended):** Dual-license under **`MIT OR Apache-2.0`**, matching the vast majority of the Rust ecosystem (`tokio`, `serde`, `clap`, `reqwest`, `oauth2`, `keyring`).
- **Tradeoffs:** Permissive license allows commercial reuse/forks; provides explicit patent grant via Apache-2.0 while remaining maximally compatible with MIT-only projects.
- **Consequences:** Verified 100% compatible with all Phase 0–9 dependencies (`deny.toml`). Official `LICENSE-MIT` and `LICENSE-APACHE` texts committed to the repository root.
- **Reconsider If:** Project owner prefers copyleft (`GPL-3.0` / `AGPL-3.0`) to require derivative works remain open source.
