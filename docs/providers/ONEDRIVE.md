# Microsoft OneDrive Provider Design (Phase 8)

## Integration Strategy
- Backend: Apache OpenDAL `services-onedrive` (`0.60.0`) built on Microsoft Graph API.
- Auth: OAuth 2.0 + PKCE via Microsoft Identity Platform; scopes `Files.ReadWrite`, `User.Read`, `offline_access`.

## Verified Throttling & API Constraints
- **Dynamic Throttling:** No fixed published per-minute user rate limit. Global Graph ceiling is 130,000 req / 10 s per app, but SharePoint/OneDrive service limits trigger much earlier.
- **Resource Unit (RU) Cost Model:** Downloads cost **1 RU**; writes, uploads, updates, and deletes cost **2 RUs** — making bulk uploads/syncs throttle faster than reads.
- **Mandatory `Retry-After` Compliance:** Always pause for the exact duration returned in `HTTP 429` or `503` responses.
- **Quotas:** Consumer free tier is typically **5 GB**; Microsoft 365 plans vary (1 TB+).
- **Resumable Uploads:** Use Graph upload sessions for large files (typically > 4 MB).
