# Google Drive Provider Design (Phase 2)

## Integration Strategy
- Data plane: Apache OpenDAL `services-gdrive` (`0.60.0`) or thin wrapper where native ID / resumable upload / export control is needed.
- Auth: Official OAuth 2.0 + PKCE (`S256`) loopback flow via `oauth2` (`5.1.0`), Desktop App client type.
- Multi-account: Independent `AccountId` and OS vault entry per connected Google account.

## Verified API Constraints & Gotchas
1. **Shared Quota (15 GB free tier):** Free Google accounts share 15 GB across **Gmail, Google Drive, and Google Photos**. Always display `quota_shared = true` with clear explanation.
2. **Duplicate Filenames:** Google Drive allows multiple files with identical names inside the same folder! Metadata MUST key on `(account_id, native_id)` (`fileId`), never path alone.
3. **Google Workspace Native Files:** Docs, Sheets, and Slides have no raw byte size and must be exported to chosen formats (`docx`/`pdf`/`xlsx`) — modeled as `VirtualDocument`.
4. **Shared Files & Shortcuts:** Keep `Shared with me` distinct from `My Drive` to avoid confusing quota ownership.
5. **OAuth Verification (Critical):**
   - `drive.file` is **sensitive** (no mandatory CASA audit; requires privacy policy + demo video + basic verification).
   - `drive` and `drive.readonly` are **restricted** (rigorous review + potential annual third-party security assessment if applicable).
   - Users outside the 100 test-user cap see an "Unverified app" warning until verification passes.
6. **Rate Limits:** Per-user/project quotas; honor HTTP 429/403 rateLimitExceeded with exponential backoff and `Retry-After`.
7. **Policy Rule:** Never use Gmail attachments as unofficial storage.
