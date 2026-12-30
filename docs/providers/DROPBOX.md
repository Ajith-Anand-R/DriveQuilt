# Dropbox Provider Design (Phase 8)

## Integration Strategy
- Backend: Apache OpenDAL `services-dropbox` (`0.60.0`).
- Auth: OAuth 2.0 + PKCE with short-lived access tokens + refresh tokens (`token_access_type=offline`). Granular scopes: `files.metadata.read/write`, `files.content.read/write`, `account_info.read`.

## Verified API Constraints
- **Per-Authorization Rate Limits:** No fixed published numerical ceiling; enforced dynamically per user/team link. Returns `HTTP 429 (too_many_requests)` with `Retry-After`. Failed rapid retries **still count against the limit**.
- **Development Mode Cap:** New apps in Dropbox App Console start in Development Mode (capped at **50–500 linked accounts** depending on setup) and require Production review for unlimited public users.
- **Storage Quota:** Standard free personal Dropbox tier is **2 GB**. Exceeding quota fails writes with `insufficient_space`.
- **Path Nuances:** Case-insensitive namespace with canonical display casing; handle content hashes (`dropbox_content_hash`) where useful.
