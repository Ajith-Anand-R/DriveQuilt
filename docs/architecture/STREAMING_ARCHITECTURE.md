# Streaming Architecture (Phase 8)

## Purpose
Allow compatible audio, video, PDF, and image files stored on any connected provider (Google Drive, Alpha Cloud, S3, WebDAV, etc.) to stream directly without downloading the entire file first.

## Loopback Architecture

```mermaid
flowchart LR
    PLAYER["External Media Player / In-App Preview"] -->|HTTP GET + Range + Ephemeral Token| AXUM["Axum Server (127.0.0.1:ephemeral)"]
    AXUM --> AUTH["Per-Session Bearer/Path Token Check"]
    AUTH --> CACHE["Bounded Byte-Range Cache"]
    CACHE --> OP["drivequilt_storage range_read"]
```

## Security Requirements (Mandatory)
- Bind **strictly** to loopback (`127.0.0.1:0` or `[::1]:0`) — never `0.0.0.0`!
- Require a cryptographically random per-session token (constant-time comparison) so unrelated local browser tabs or scripts cannot read user files via CSRF/DNS rebinding.
- Enforce strict `Host` header validation (`127.0.0.1` / `localhost`).
- Do **not** log URL tokens or file bytes.
- Return `206 Partial Content`, `Accept-Ranges: bytes`, and accurate `Content-Length` / `Content-Type` headers.
- For providers lacking `range_read`, clearly surface `Seeking unavailable — sequential stream only`.
- For client-side encrypted files (Phase 9), decrypt only requested authenticated chunks (random-access chunked XChaCha20-Poly1305) inside the bounded buffer.
