# Recovery Architecture

## Failure Modes & Recovery Procedures

### 1. Application Crash or Power Loss Mid-Transfer
- On startup, `TransferRecoveryService` scans `transfer_jobs` for rows left in `running` or `verifying`.
- If a durable resumable session exists and has not expired, offer/execute resume from confirmed byte offset.
- For `move` jobs where destination was not yet marked `verified`, **never** delete the source—re-verify destination first or restart cleanly.
- Orphaned `.part` files older than the active session table are garbage-collected safely.

### 2. SQLite Metadata Database Corruption
- Run `PRAGMA quick_check` on startup if previous shutdown was unclean.
- Maintain rolling backup snapshot of `accounts` (non-secret metadata), `pool_entries`, and `sync_baselines` prior to schema migrations.
- If DB is corrupted beyond WAL recovery: quarantine the damaged file (never silently wipe it), initialize a clean DB, restore exported pool/config metadata, and trigger background re-indexing from connected providers.

### 3. Provider Disconnection / Drive Letter Change
- Track removable drives by persistent volume UUID rather than mount letter.
- Disconnect cancels only active in-flight requests for that account and preserves catalog entries as `Offline`.

### 4. Expired or Revoked Credentials
- Single-flight refresh lock per `account_id` prevents thundering-herd refresh failures.
- Revoked refresh token transitions account to `NeedsReauth` without deleting cached catalog or queued jobs.

### 5. Loss of Local Machine (Disaster Recovery)
- Ordinary remote files remain natively accessible directly inside Google Drive, OneDrive, S3, Alpha Cloud, etc.
- Users can export a **secret-free config bundle** (account labels, pool rules, sync rules) and—for Phase 9 encrypted vaults—an explicitly warned **recovery key / paper backup** outside the machine.
