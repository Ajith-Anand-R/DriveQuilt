# Alpha Nexus CLI Reference (`alpha-nexus`)

Version: `0.1.0-alpha.3` (Phase 3 — Unified Namespace, SQLite WAL & FTS5 Search).

## Global Options
- `--config <PATH>`: Override configuration file path (defaults to `ALPHA_NEXUS_CONFIG`, `%APPDATA%\alpha-nexus\config.toml` on Windows, `$XDG_CONFIG_HOME/alpha-nexus/config.toml` on Linux, `~/Library/Application Support/alpha-nexus/config.toml` on macOS).
- `--db <PATH>`: Override metadata SQLite database path (defaults to `ALPHA_NEXUS_DB`, `%LOCALAPPDATA%\alpha-nexus\metadata.db` on Windows, `$XDG_DATA_HOME/alpha-nexus/metadata.db` on Linux, `~/Library/Application Support/alpha-nexus/metadata.db` on macOS).
- `--json`: Emit machine-readable JSON output to `stdout` (secrets are never included).
- `-h, --help`: Display command help and usage examples.
- `-V, --version`: Display CLI version.

Logs and transfer progress are written strictly to `stderr`. Command results and JSON payloads are written strictly to `stdout`. Passwords, OAuth client secrets, access tokens, and refresh tokens are **never** accepted as CLI arguments or written to `config.toml`.

## Exit Codes
| Code | Meaning |
| ---: | --- |
| `0` | Success |
| `1` | General operational error (I/O, missing file, permission denied, integrity mismatch) |
| `2` | Invalid input, path, configuration, range, or missing `--yes` confirmation |
| `3` | Provider unavailable / offline / needs reauthentication |
| `4` | Conflict (`AlreadyExists`, `DuplicateProvider`, `DirectoryNotEmpty`) |

## Commands

| Command | Description |
| --- | --- |
| `alpha-nexus version` | Print version, edition, OS, and architecture |
| `alpha-nexus auth configure [--client-name <name>]` | Interactively save a BYO Google Desktop OAuth Client ID (and optional secret) into the OS credential vault |
| `alpha-nexus auth status` | Report OS credential vault availability and non-secret auth state for all cloud/WebDAV accounts |
| `alpha-nexus provider add-local <id> <path> [--name <label>]` | Register an existing local directory as a provider |
| `alpha-nexus provider add-gdrive <id> [--name <label>] [--scope drive-file\|drive] [--drive-id <id>] [--client-name <name>]` | Register a Google Drive account (default `drive.file` restricted scope) |
| `alpha-nexus provider add-webdav <id> <endpoint> --username <user> [--name <label>] [--root /] [--allow-insecure-http] [--alpha-cloud]` | Register a WebDAV or Alpha Cloud v7.0 provider (prompts password interactively via `rpassword`) |
| `alpha-nexus provider login <id>` | Authorize a Google Drive account via system browser OAuth2 PKCE (`S256`) loopback flow |
| `alpha-nexus provider reconnect <id>` | Re-authorize an existing Google Drive account while preserving its local provider ID |
| `alpha-nexus provider logout <id>` | Revoke Google tokens (best-effort) and delete local vault credentials (never deletes remote files) |
| `alpha-nexus provider quota <id>` | Query storage quota and shared-usage status for a provider |
| `alpha-nexus provider health [id]` | Check live health status for one or all configured providers |
| `alpha-nexus provider list` | List all configured providers and live health |
| `alpha-nexus provider remove <id>` | Unregister a provider from config and remove its local vault credential (never deletes remote/local files) |
| `alpha-nexus provider info <id>` | Display capabilities, location, health, and quota info |
| `alpha-nexus storage summary` | Display combined quota estimate, honestly marking incomplete/unknown quotas and deduplicating shared Google identities |
| `alpha-nexus index [virtual_path] [--mode shallow\|content] [--batch-size N] [--no-prune]` | Index metadata (or fast partial/full BLAKE3 content identity) into the local SQLite WAL + FTS5 database |
| `alpha-nexus search <query> [--limit N] [--offset N]` | Global SQLite FTS5 search (`ext:`, `account:`, `kind:`, `size:`, `offline:`, `trashed:`; works offline, `limit <= 100`) |
| `alpha-nexus stats` | Display metadata DB schema version, online/offline accounts, entry counts, duplicate-size candidates, and disk footprint |
| `alpha-nexus ls [virtual_path]` | List namespace root `/` or direct entries of a virtual directory |
| `alpha-nexus stat <virtual_path>` | Show normalized metadata (kind, size, stable file ID if supported, modification timestamp) |
| `alpha-nexus mkdir <virtual_path>` | Create a directory inside a registered provider |
| `alpha-nexus upload <local_src> <virtual_dst> [flags]` | Stream a local OS file into a provider with BLAKE3 verification |
| `alpha-nexus download <virtual_src> <local_dst> [flags]` | Stream a file to a local OS path via atomic `.nexus-part-*` staging |
| `alpha-nexus copy <src_vp> <dst_vp> [flags]` | Copy within or across providers (local, Google Drive, WebDAV, Alpha Cloud) with bounded memory & BLAKE3 verification |
| `alpha-nexus rename <src_vp> <dst_vp> [--overwrite \| --skip]` | Rename/move within the **same** provider (cross-provider move deferred to Phase 4) |
| `alpha-nexus delete <virtual_path> [--dir] --yes` | Delete a file (trash by default on Google Drive) or empty directory (explicit `--yes` required) |
| `alpha-nexus doctor` | Inspect config path, schema version, platform, and provider health (secret-free) |

### Transfer Flags (`upload`, `download`, `copy`)
- `--overwrite`: Explicitly replace destination if it exists.
- `--skip`: Keep existing destination untouched and exit `0`.
- `--buffer-size <BYTES>`: Bounded buffer size clamped to `4 KiB..16 MiB` (default `1 MiB`).
- `--no-verify`: Skip post-transfer BLAKE3 verification pass.

## Examples
```bash
alpha-nexus auth configure
alpha-nexus auth status
alpha-nexus provider add-gdrive personal --name "Google Personal"
alpha-nexus provider add-gdrive college --name "Google College"
alpha-nexus provider login personal
alpha-nexus provider add-webdav alpha-cloud https://<host>/dav --username <user> --alpha-cloud
alpha-nexus provider quota personal
alpha-nexus storage summary
alpha-nexus ls /personal/
alpha-nexus copy /personal/report.pdf /alpha-cloud/report.pdf
alpha-nexus delete /personal/old.tmp --yes
alpha-nexus doctor --json
```

## Phase 2 Limitations
- Google Drive uses BYO Desktop OAuth Client ID mode; live real-account sign-in requires owner-supplied credentials in Google Cloud Console (see [GOOGLE_DRIVE_SETUP.md](../providers/GOOGLE_DRIVE_SETUP.md)).
- Google Drive resumable upload sessions are not yet implemented (multipart upload is active).
- WebDAV `RFC 4331` quota reporting and local OS disk free-space quota reporting remain honestly reported as `Unknown`.
- Cross-provider `move` is intentionally deferred until the Phase 4 durable transfer journal.
- SQLite metadata indexing, global FTS5 search, and the native Iced desktop GUI remain planned for Phases 3–5.
