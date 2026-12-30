# Product Requirements

## Scope Summary

Alpha Nexus aggregates consumer cloud accounts, personal storage devices/servers, developer object stores, and standard network protocols under one capability-aware engine, desktop UI, and CLI.

## Functional Requirements

| ID | Requirement | Priority | Target Phase |
| --- | --- | --- | --- |
| FR-01 | Connect local folders, external HDDs, USB drives, and SD cards with volume identity tracking | P0 | Phase 1 |
| FR-02 | Capability-based provider abstraction returning explicit unsupported errors and safe fallbacks | P0 | Phase 1 |
| FR-03 | CLI supporting account listing, browsing, copy, move, stat, delete, and health checks | P0 | Phase 1 |
| FR-04 | Multiple independent accounts per provider (e.g., 4+ Google Drive accounts) | P0 | Phase 2 |
| FR-05 | Official OAuth2 + PKCE loopback login and OS credential vault storage | P0 | Phase 2 |
| FR-06 | Alpha Cloud provider adapter (HTTP/WebDAV/native API per server spec) | P0 | Phase 2 |
| FR-07 | Unified virtual namespace preserving native provider IDs (including Google Drive duplicates) | P0 | Phase 3 |
| FR-08 | SQLite metadata index with offline browsing and `< 100 ms` target filename search | P0 | Phase 3 |
| FR-09 | Persistent cross-provider transfer queue with pause, cancel, retry, and resume where supported | P0 | Phase 4 |
| FR-10 | Non-destructive moves (verify destination before deleting source) | P0 | Phase 4 |
| FR-11 | Native desktop UI (Iced) with dashboard, explorer, search, accounts, transfers, analytics | P0 | Phase 5 |
| FR-12 | Three storage modes: Namespace, Intelligent Pool, and Protection Mode | P1 | Phase 6 |
| FR-13 | Storage analytics dashboard showing real used/free/shared-quota context | P1 | Phase 6 |
| FR-14 | Duplicate file detection using size + streaming BLAKE3 hashing | P1 | Phase 6 |
| FR-15 | Scheduled backups and bidirectional sync with explicit conflict resolution | P1 | Phase 7 |
| FR-16 | OneDrive, Dropbox, S3/R2/B2, WebDAV, SFTP, and SMB adapters | P1 | Phase 8 |
| FR-17 | Local loopback HTTP streaming with byte-range requests and file previews | P2 | Phase 8 |
| FR-18 | Optional client-side encryption (`XChaCha20-Poly1305` + `Argon2id`) with recovery manifest | P2 | Phase 9 |
| FR-19 | Config import/export excluding all credentials and private keys | P1 | Phase 5 |
| FR-20 | Optional native virtual drive mounting (WinFsp / FUSE) isolated from core | P3 | Phase 11 |

## Non-Functional Requirements

- **Reliability:** Zero silent overwrites; atomic metadata writes; crash-recoverable transfer journal.
- **Security:** OS credential vault only; `unsafe_code = "forbid"`; loopback-only local servers; redaction of secrets in logs.
- **Performance:** Provisional targets tracked in [../performance/PERFORMANCE_TARGETS.md](../performance/PERFORMANCE_TARGETS.md).
- **Accessibility:** Keyboard navigation, focus indicators, semantic AccessKit tree, high-contrast light/dark themes.
- **Portability:** Windows 10/11 (primary), Linux (Ubuntu 24.04+), macOS (best-effort CI verified).
- **Honest Quota Reporting:** Explicitly clarify shared quotas (e.g., Google's 15 GB shared across Gmail, Drive, and Photos).
