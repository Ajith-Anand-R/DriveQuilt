# MVP Scope Definition (v0.1 Public Beta Target)

## In Scope for MVP

A credible, trustworthy public v0.1 release focuses on depth and reliability over provider count:

1. **Core Engine + CLI** (`alpha-nexus`): Local filesystem, removable drives, memory test backend, capability-based provider trait.
2. **Primary Remote Providers:** Google Drive (multi-account via official OAuth2 + PKCE) and Alpha Cloud (optional adapter).
3. **Unified Namespace & Offline Index:** SQLite WAL + FTS5 metadata database with fast global search and offline browsing of indexed drives.
4. **Reliable Cross-Provider Transfers:** Streaming bounded-memory pipeline, persistent SQLite queue, safe cancellation, retry with backoff, and non-destructive moves.
5. **Native Desktop UI (Iced):** Dashboard, unified file explorer, global search, accounts manager, transfer queue, light/dark themes, and keyboard navigation.
6. **Basic Namespace + Manual & Intelligent Pool Modes:** Whole-file placement only (no cross-provider file splitting).
7. **Secret-Free Config Export/Import** and OS credential vault storage (`keyring`).
8. **Supply Chain & Quality Gates:** Passing CI across Windows/Linux/macOS, `cargo-deny`, `cargo-audit`, and GitHub Actions provenance attestation for Rustyard readiness.

## Explicitly Out of Scope for MVP

- Native virtual drive mounting (WinFsp / FUSE — deferred to Phase 11).
- Cross-provider file chunking / striping (rejected by default; explicit opt-in design only if ever revisited).
- MEGA, pCloud, Box, Azure Blob, GCS, FTP (added incrementally after MVP).
- Real-time collaborative editing or mobile apps.
- Bidirectional multi-device sync with CRDTs (basic backup/sync arrives in Phase 7).
- Hosted relay servers or cloud accounts operated by Alpha Innovations.
- Client-side zero-knowledge encryption vault (Phase 9 after core integrity and recovery paths are battle-tested).

## Why This MVP Wins

Shipping 2–3 rock-solid providers with instant offline search, trustworthy transfers, and a clean native desktop UI beats shipping 20 fragile adapters.
