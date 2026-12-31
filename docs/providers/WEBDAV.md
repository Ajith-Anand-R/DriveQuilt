# WebDAV Provider Design (Phase 8)

## Integration Strategy
- Backend: Apache OpenDAL `services-webdav` (`0.60.0`).
- Covers Nextcloud, ownCloud, Synology/QNAP WebDAV, Apache/Nginx DAV, and many Android personal servers.

## Nuances & Compatibility
- Compliance varies widely across servers (HTTP range reads, `COPY`/`MOVE`, RFC 4331 quota `PROPFIND`). Query/probe dynamically and fall back gracefully.
- Enforce HTTPS by default; plain `http://` requires explicit opt-in warning (especially outside RFC 1918 LAN addresses).
- Store Basic/Bearer/App-password credentials strictly in OS vault.
- Legacy non-overwrite streaming writers send `If-None-Match: *` via OpenDAL `if_not_exists`; `MOVE` sends `Overwrite: F`. Because OpenDAL `0.60.0`'s `webdav_copy` hardcodes `Overwrite: T`, `Fail`/`Skip` copies issue RFC 4918 `COPY` with `Overwrite: F` directly using percent-encoded root/path URLs.
- Loopback wire tests verify header emission and racing-target preservation (`webdav_conditional_writes.rs`), but `create_no_replace` remains `false` because individual WebDAV/Alpha Cloud server compliance requires live endpoint validation before enabling managed placement.
