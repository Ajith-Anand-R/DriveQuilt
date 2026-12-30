# Alpha Cloud Provider Design (Verified v7.0 Integration)

Read-only inspection of the local Alpha Cloud v7.0 source tree (`rust-server/src/webdav.rs` & `rust-server/src/main.rs`) confirmed Alpha Cloud **already exposes a standards-compliant WebDAV server**.

## Verified Alpha Cloud Protocol Facts
- **WebDAV Routes:** `/dav`, `/dav/`, `/dav/*path` (`DefaultBodyLimit::disable()` inside Alpha Cloud itself).
- **Supported HTTP Methods:** `OPTIONS`, `PROPFIND`, `GET`, `HEAD` (with HTTP `206` Range), `PUT`, `MKCOL`, `DELETE`, `MOVE`, `COPY`, `LOCK`/`UNLOCK`.
- **Authentication:** HTTP Basic Auth (`Basic realm="Alpha Cloud WebDAV"`), supporting per-device **App Passwords** even when TOTP 2FA is enabled.
- **Auth Rate Limiting:** `SlidingRateLimiter` (`20` failed attempts / `60` s -> HTTP `429`), 60-second auth TTL cache.
- **Remote Transport:** Tailscale WireGuard (`tailscale serve` HTTPS) or optional named Cloudflare Tunnel.
  - *Cloudflare Tunnel note:* Free Cloudflare Tunnel plans enforce a **100 MB** single HTTP request body limit even though Alpha Cloud removes its internal Axum limit.

## Integration Decision
- DriveQuilt connects directly to Alpha Cloud via `drivequilt_storage::WebDavProvider` (Apache OpenDAL `0.60.0` `services-webdav`) with `is_alpha_cloud = true` and `disable_depth_infinity = true`.
- **Zero modifications** were made to Alpha Cloud.
- **Zero production uploads or destructive tests** were executed against the user's personal server.
- Automated verification runs exclusively against an in-process mock WebDAV server mirroring Alpha Cloud's Basic Auth + `OPTIONS` + `PROPFIND` + `PUT`/`GET`/`DELETE` contract.

## Setup Instructions
See [WEBDAV_SETUP.md](WEBDAV_SETUP.md).
