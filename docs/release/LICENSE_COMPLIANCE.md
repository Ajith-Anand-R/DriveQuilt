# License Compliance

## Project License (Owner Approved 2026-12-30)
- **Approved:** Dual-licensed **`MIT OR Apache-2.0`** (standard across the Rust ecosystem). Full verbatim texts live in `LICENSE-MIT` and `LICENSE-APACHE`.
- **Alternatives Evaluated:** MIT-only (simpler, lacks explicit patent grant), Apache-2.0-only (patent grant included, slightly stricter notice obligations), GPL-3.0 (strong copyleft — may deter commercial/enterprise adoption or embedding).
- **Dependency Compatibility (Verified 2026-12-30):**
  - All Phase 0–9 core crates (`opendal`, `tokio`, `rusqlite`, `iced`, `oauth2`, `keyring`, `blake3`, `chacha20poly1305`, `argon2`, `axum`, `reqwest`, `rustls`) use permissive licenses (`MIT`, `Apache-2.0`, `ISC`, `CC0-1.0`, Public Domain SQLite) — **100% compatible with `MIT OR Apache-2.0`**.
  - **Notable Exclusions in `deny.toml`:**
    - `slint` (`GPL-3.0-only OR LicenseRef-Slint-...`) — NOT used.
    - `winfsp` (`LGPL-3.0-only` crate wrapper over WinFsp `GPLv3 + FLOSS Exception`) — isolated strictly to optional Phase 11 `drivequilt_mount`. Open-source builds under `MIT OR Apache-2.0` qualify for WinFsp's FLOSS exception **only** if distributing unmodified official WinFsp binaries/MSI with copyright notices included!

Before public launch, finalize the owner-approved `LICENSE-MIT` / `LICENSE-APACHE` files and generate a full `THIRD_PARTY_NOTICES.txt` via `cargo-about`.
