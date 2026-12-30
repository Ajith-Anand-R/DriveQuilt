# Alpha Cloud Provider Design (Phase 2)

## Architectural Separation
Alpha Cloud is an independent personal storage server product. Alpha Nexus integrates with Alpha Cloud strictly as **one optional provider adapter** — zero core coupling, zero mandatory reliance.

## Integration Options (To Confirm Before Phase 2)
Because Alpha Cloud's final wire protocol spec is maintained outside this repository, Phase 2 begins by verifying which interface Alpha Cloud exposes:
1. **Standard WebDAV / S3-compatible endpoint** (lowest effort, reuses OpenDAL `services-webdav` or `services-s3`).
2. **Native Alpha Cloud REST API** (enables quota reporting, server-side checksums, change cursors, and resumable chunk uploads).

## Required Security Properties
- TLS (`https://`) mandatory by default; self-signed LAN certificate pinning or explicit user opt-in warning (never silently disable TLS validation globally!).
- Auth tokens/credentials stored exclusively in OS credential vault.
- Full compliance with the shared provider contract test suite (`nexus_testkit`).
