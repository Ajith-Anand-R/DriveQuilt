# Product Roadmap

## Current public preview priorities

The phase table below is historical design context. For current work, follow the [GitHub issues](https://github.com/Ajith-Anand-R/DriveQuilt/issues):

1. Make Linux portable builds run on Ubuntu 24.04 and verify both packaged binaries (`0.1.1`).
2. Complete authorized live cloud-provider contract testing and safe remote no-replace writes before expanding support.
3. Close the cross-provider move source-removal race before certifying destructive workflows.
4. Complete clean install, upgrade, tray, long-duration, and disk-full acceptance tests.

Future features are deferred until the preview's portability and data-safety gaps are resolved.

Every phase requires passing tests, lints, documentation updates, and owner sign-off before advancing.

| Phase | Milestone | Dependencies | Key Deliverables | Exit Criteria | Excluded |
| --- | --- | --- | --- | --- | --- |
| **0** | Foundation & Architecture | None | Audits, verified stack, minimal Cargo scaffold, CI/security templates, docs, ADRs | Workspace builds/lints/tests pass; links valid; owner approves | Product features, GUI, real OAuth |
| **1** | Core Storage Engine & CLI | Phase 0 | `drivequilt_core` models, `drivequilt_storage` capability trait, `local` + `memory` adapters, CLI v0.1 commands, contract tests | All contract tests pass; path traversal blocked; CLI manages local dirs | Cloud auth, SQLite index, GUI |
| **2** | Google Drive & Alpha Cloud | Phase 1 | `drivequilt_auth` (OAuth2+PKCE), `keyring` vault, multi-account Google Drive + Alpha Cloud adapters | Multi-account isolation verified; quota reporting accurate; mock + sandbox tests pass | Production OAuth review |
| **3** | Unified Namespace, Metadata & Search | Phase 2 | `drivequilt_metadata` (SQLite WAL + versioned migrations), `drivequilt_search` (FTS5), offline catalog, ID-based Google Drive mapping | 1M synthetic record benchmark executed; offline browsing works; search `< 100 ms` target measured | Tantivy unless FTS5 misses target |
| **4** | Transfer Engine & Durable Queue | Phase 3 | `drivequilt_transfer` streaming pipeline, bounded buffers, persistent journal, resume, retry/backoff, non-destructive move | Crash-recovery tests pass; zero partial overwrites; memory bounded under large files | Sync daemon, encryption |
| **5** | Native Desktop UI (Iced) | Phase 4 | `apps/desktop` dashboard, explorer, search, accounts, transfers, settings, themes, AccessKit labels, secret-free config import/export | Virtualized list smooth on 100k+ items; zero blocking UI thread; a11y audit | Virtual drive, pooling wizard |
| **6** | Smart Pooling, Analytics & Duplicates | Phase 5 | `drivequilt_pool` (Namespace, Intelligent Pool, Protection modes), quota analytics, streaming BLAKE3 duplicate finder | Pool routing policy tests pass; duplicate deletion requires explicit confirm | Cross-provider chunk splitting |
| **7** | Backup & Conflict-Aware Sync | Phase 6 | `drivequilt_sync`, scheduled local backups, manifest diffs, conflict resolution UI | No silent overwrites under concurrent edits; dry-run mode verified | Real-time OS watcher if unstable |
| **8** | More Providers & Media Streaming | Phase 6 | OneDrive, Dropbox, S3/R2/B2, WebDAV, SFTP, SMB, HTTP-read, FTP (warning); `drivequilt_stream` loopback range server | Each adapter passes shared contract suite; loopback auth token enforced | WinFsp/FUSE mount |
| **9** | Encryption, Hardening & Profiling | Phase 8 | `drivequilt_crypto` (`XChaCha20-Poly1305` + `Argon2id` + recovery manifest), fuzzing, profiling, RAM/startup tuning | Fuzz & recovery suites pass; threat model re-audited; benchmarks published | Closed beta changes |
| **10** | Public Beta & Rustyard Release | Phase 9 | Packaging, code signing plan, GitHub Releases w/ provenance, Rustyard PR, Google OAuth verification submission | Clean-install smoke tests on Win/Linux/macOS; Rustyard CI passes | Enterprise SSO/MDM |
| **11** | Virtual Drive & Advanced Ecosystem | Phase 10 | Optional `drivequilt_mount` (WinFsp / FUSE), Box/MEGA/pCloud/Azure/GCS, advanced enterprise policies | Optional feature flag leaves core license clean; WinFsp FLOSS compliance verified | Mandatory driver installs |

## Realistic Timeframe Note

A credible initial MVP (Phases 1–5) represents roughly **4 to 8+ weeks of focused engineering**; a mature, multi-provider alternative to Rclone requires sustained iterative releases beyond MVP.
