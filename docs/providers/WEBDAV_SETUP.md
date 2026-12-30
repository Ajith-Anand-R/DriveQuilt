# WebDAV & Alpha Cloud Setup Guide

Alpha Nexus integrates with standard RFC 4918 WebDAV servers (Nextcloud, ownCloud, Synology/QNAP, Apache/Nginx DAV) and **Alpha Cloud v7.0** (`/dav/`) through Apache OpenDAL `0.60.0` (`services-webdav`).

## Security Defaults
- **HTTPS is mandatory by default.** Plain `http://` URLs are rejected unless you explicitly pass `--allow-insecure-http` (intended for private LAN or loopback testing only — unencrypted HTTP exposes credentials and file bytes on the network).
- **TLS certificate validation is never disabled.**
- **Passwords are prompted interactively** (`rpassword`, never echoed, never passed as CLI arguments) and stored strictly in your OS credential vault.

## Connecting Alpha Cloud (Verified v7.0 Protocol)
Alpha Cloud natively exposes `/dav/` with HTTP Basic Auth (including per-device **App Passwords** when TOTP 2FA is enabled), `OPTIONS`, `PROPFIND`, `GET`/`HEAD` (with HTTP `206` Range), `PUT`, `MKCOL`, `DELETE`, `MOVE`, `COPY`, and `LOCK`/`UNLOCK`.

```bash
# Over Tailscale Serve HTTPS or named Cloudflare Tunnel (recommended)
alpha-nexus provider add-webdav alpha-cloud https://<your-host>/dav \
  --username <your-username> \
  --name "Alpha Cloud" \
  --alpha-cloud

# Local LAN plain HTTP (only when on a trusted private network)
alpha-nexus provider add-webdav alpha-cloud http://192.168.1.50:8090/dav \
  --username <your-username> \
  --name "Alpha Cloud LAN" \
  --allow-insecure-http \
  --alpha-cloud
```

## Connecting Generic WebDAV (Nextcloud / NAS)
```bash
alpha-nexus provider add-webdav nas https://nas.example.com/remote.php/dav/files/alice \
  --username alice \
  --name "Home NAS"

alpha-nexus provider health nas
alpha-nexus ls /nas/
alpha-nexus copy /personal/notes.txt /nas/notes.txt
```

## Compatibility Notes
- Alpha Nexus sets `disable_depth_infinity = true` by default so servers rejecting `Depth: infinity` `PROPFIND` work reliably.
- **Cloudflare Tunnel Note:** Alpha Cloud itself disables Axum's body limit on `/dav`, but Cloudflare Tunnel free tier caps single HTTP request bodies at **100 MB**. Use Tailscale HTTPS for larger single-PUT uploads.
- WebDAV quota reporting (`RFC 4331`) is currently reported honestly as `Unknown`.
- Removing a WebDAV provider (`alpha-nexus provider remove <id>`) deletes the local vault credential and config entry without touching remote files.
