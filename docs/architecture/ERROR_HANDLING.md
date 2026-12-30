# Error Handling Strategy

## Library vs Binary Boundaries
- **Library crates (`drivequilt_*`):** Structured, typed enums using `thiserror` (`2.0.27`). Never return opaque `anyhow::Error` from public library APIs.
- **Binaries (`apps/cli`, `apps/desktop`):** `anyhow` (`1.0.105`) at top-level command dispatch; user-facing presentation maps typed errors to actionable guidance.

## Error Taxonomy

| Category | Retryable? | User Action |
| --- | --- | --- |
| `UnsupportedCapability` | No | Explain limitation; offer supported fallback if safe |
| `AuthExpired` / `NeedsReauth` | After 1 refresh | Trigger OS browser OAuth reconnect flow |
| `RateLimited { retry_after }` | Yes | Wait `retry_after` with jitter; reduce provider concurrency |
| `InsufficientQuota` | No | Show free space + reserve; suggest alternate destination |
| `NetworkTransient` | Yes | Retry with exponential backoff; mark account degraded |
| `ProviderOffline` / `VolumeMissing` | On reconnect | Queue job or prompt to plug in drive |
| `PathInvalid` / `NameCollision` | No | Explain offending character/collision; suggest safe rename |
| `IntegrityMismatch` | No | Abort move! Retain source; quarantine/remove bad staging artifact |
| `Conflict` | No | Present Keep Both / Overwrite / Skip resolution |
| `MetadataDbError` | Rarely | Safe rollback; offer catalog rebuild if corruption detected |

## Redaction Guarantee
Error types and `Display`/`Debug` formatters must **never** include bearer tokens, refresh tokens, client secrets, Authorization headers, or encryption keys.
