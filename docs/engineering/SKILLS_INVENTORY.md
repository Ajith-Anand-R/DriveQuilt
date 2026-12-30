# Antigravity Skills & Capabilities Inventory

Audit conducted on **2026-12-30** across installed skills and Agent Marketplace search results (`rust`, `sqlite`, `security`).

## Discovered Installed Skills (Relevant to Adjacent Work)
| Skill | Relevance | Status |
| --- | --- | --- |
| `a11y-debugging` | Web/ARIA accessibility concepts (not directly Iced AccessKit) | Available, not applicable to Rust GUI |
| `chrome-devtools` | Browser automation only (not needed for native Rust desktop) | Available, not needed |
| `codegraph` | Repository symbol/call-graph exploration (inactive until `.codegraph/` exists) | Available |
| `graphify` | Knowledge graph exploration if created later | Available |

## Missing Domain-Specific Skills (Checked Marketplace — None Available for Core Rust Stack)
No dedicated trusted Antigravity skills were found for:
- Advanced Rust ownership / lifetimes / Edition 2024
- Async Rust & Tokio concurrency patterns
- Apache OpenDAL / storage engine architecture
- SQLite / Rusqlite optimization & FTS5
- Native Iced desktop UI / AccessKit
- OAuth2 PKCE desktop flows & OS credential vaults
- Rust fuzzing (`cargo-fuzz`) / property testing (`proptest`) / Criterion benchmarking

## Rejected / Not Installed from Marketplace
Marketplace results returned enterprise/SaaS security plugins (e.g., `CrowdStrike Falcon`, `SentinelOne Purple AI`, `Orca Security`, `SonarQube`, `Endor Labs`, `Auth0`, `VirusTotal`, `Stripe`, `Harness`, `Braintrust`). None were installed because they require third-party commercial SaaS accounts/tokens or do not match an offline-first local Rust OSS workspace.

## Mitigation (Local Project Engineering Guides Created)
Because trusted Rust-specific skills are unavailable in the environment, equivalent verified engineering guidance has been authored directly inside this repository:
- [../../AGENTS.md](../../AGENTS.md) — Permanent AI agent engineering rules
- [RUST_GUIDELINES.md](RUST_GUIDELINES.md) — Ownership, error handling, API, and safety rules
- [ASYNC_GUIDELINES.md](ASYNC_GUIDELINES.md) — Tokio concurrency, backpressure, cancellation, and blocking rules
- [../security/SECURITY_ARCHITECTURE.md](../security/SECURITY_ARCHITECTURE.md) — Security invariants and redaction checklist
- [../testing/TEST_STRATEGY.md](../testing/TEST_STRATEGY.md) — Unit, property, contract, fuzz, and recovery practices

No skills were falsely claimed as installed.
