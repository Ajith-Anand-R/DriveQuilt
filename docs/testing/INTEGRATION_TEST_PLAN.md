# Integration Test Plan

- **Local FS + Transfer Engine:** Copy/move/delete across temp directories, verifying size + BLAKE3, atomic `.part` cleanup, and non-destructive move behavior.
- **HTTP Mocked Clouds (`wiremock`):** Simulate Google Drive duplicate names, Docs native MIME export, OneDrive `429 Retry-After`, Dropbox `insufficient_space`, partial/corrupted responses, and OAuth token refresh races.
- **SQLite + Search:** Index 100k synthetic entries in batched transactions; verify offline browsing, paginated listing, and search accuracy after DB reopen.
- **Loopback Streaming (Phase 8):** Range requests (`bytes=0-1023`, suffix ranges, out-of-bounds `416`), missing/wrong token (`401`/`403`), wrong `Host` header rejection.
