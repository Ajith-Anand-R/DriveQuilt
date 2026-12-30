# Provider Permissions & Least Privilege

## Principle
Always request the **minimum OAuth scopes and IAM permissions** needed for the features a user enables.

## Google Drive Scope Analysis (Critical Pre-Phase-2 Decision)
| Scope | Google Classification | Access | Verification Impact |
| --- | --- | --- | --- |
| `https://www.googleapis.com/auth/drive.file` | **Sensitive** (NOT restricted) | Only files/folders created or explicitly selected by the user | Basic OAuth brand/sensitive verification + privacy policy + demo video; **no mandatory third-party CASA assessment** |
| `https://www.googleapis.com/auth/drive` | **Restricted** | Full read/write access to ALL Drive files | Rigorous verification + annual third-party security assessment (CASA/RAMP) if server-backed/broadly distributed |
| `https://www.googleapis.com/auth/drive.readonly` | **Restricted** | Read-only access to ALL Drive files | Same restricted-scope requirements |

*Note:* For a full universal file explorer over existing Google Drive folders, `drive.file` alone cannot browse pre-existing arbitrary files unless explicitly picked. Alpha Nexus must document this tradeoff clearly and decide between (a) pursuing verified `drive` scope, (b) `drive.file` default + optional user-supplied BYO OAuth Client ID, or (c) both (recommended to evaluate before Phase 2!).

## Other Providers
- **OneDrive:** `Files.ReadWrite`, `User.Read`, `offline_access` (avoid broader tenant/mail scopes).
- **Dropbox:** Granular scopes (`files.metadata.read/write`, `files.content.read/write`, `account_info.read`).
- **S3 / R2 / B2:** Recommend bucket-scoped IAM policies restricted to required prefixes instead of root account keys.
