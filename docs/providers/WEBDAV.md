# WebDAV Provider Design (Phase 8)

## Integration Strategy
- Backend: Apache OpenDAL `services-webdav` (`0.60.0`).
- Covers Nextcloud, ownCloud, Synology/QNAP WebDAV, Apache/Nginx DAV, and many Android personal servers.

## Nuances & Compatibility
- Compliance varies widely across servers (HTTP range reads, `COPY`/`MOVE`, RFC 4331 quota `PROPFIND`). Query/probe dynamically and fall back gracefully.
- Enforce HTTPS by default; plain `http://` requires explicit opt-in warning (especially outside RFC 1918 LAN addresses).
- Store Basic/Bearer/App-password credentials strictly in OS vault.
