# DriveQuilt CLI Reference (`drivequilt`)

Version: `0.1.0-alpha.4` (Phase 4 — Cloud, SQLite FTS5 Search & Persistent Transfer Manager).

## Global Options
- `--config <PATH>`: Override configuration file path (defaults to `DRIVEQUILT_CONFIG`, `%APPDATA%\drivequilt\config.toml` on Windows, `$XDG_CONFIG_HOME/drivequilt/config.toml` on Linux, `~/Library/Application Support/drivequilt/config.toml` on macOS).
- `--db <PATH>`: Override metadata SQLite database path (defaults to `DRIVEQUILT_DB`, `%LOCALAPPDATA%\drivequilt\metadata.db` on Windows, `$XDG_DATA_HOME/drivequilt/metadata.db` on Linux, `~/Library/Application Support/drivequilt/metadata.db` on macOS).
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

### Per-file content intelligence

`drivequilt copies /personal/report.pdf` reads the local SQLite index only.
It reports previously verified copies and same-size candidates separately and
works without live storage or a readable provider configuration. For duplicate
provider filenames, use `drivequilt copies --entry-id <search-row-id>`.

`drivequilt copies /personal/report.pdf --verify` explicitly reads the entire
file, computes a streaming BLAKE3 hash, and persists its content identity after
metadata/version checks. Cloud verification can download the full object.
Ctrl+C requests cancellation. Verify candidate files separately to establish
their identity. `--json` returns selected file evidence, physical locations,
cached health, index/verification timestamps and truncation indicators. Each list
currently contains at most 50 results; pagination is not implemented in this slice.

These are historical indexed results. Reverify before changing copies. This
command never deletes, moves or overwrites content.

### Other commands

`drivequilt manage-copies /personal/report.pdf --to /backup/report.pdf` previews an
additional copy using an already indexed and fully verified source. Repeat `--to`
for up to 32 destinations; `--entry-id` selects an ambiguous indexed source row.
Preview alone changes no file and queues no job. `--apply` explicitly rechecks and
atomically queues the entire plan. Any blocked target prevents all queueing. Run
queued copies separately with `drivequilt transfer run`. Destinations are never
silently renamed or overwritten, and sources are retained. `--json` returns the
preview and queued job records. Unknown capacity and pending commitments are
reported, not replaced with hardcoded quotas. Placement is currently copy-only;
deleting redundant copies and protected-backup management are not implemented.

| Command | Description |
| --- | --- |
| `drivequilt version` | Print version, edition, OS, and architecture |
| `drivequilt auth configure [--client-name <name>]` | Interactively save a BYO Google Desktop OAuth Client ID (and optional secret) into the OS credential vault |
| `drivequilt auth status` | Report OS credential vault availability and non-secret auth state for all cloud/WebDAV accounts |
| `drivequilt provider add-local <id> <path> [--name <label>]` | Register an existing local directory as a provider |
| `drivequilt provider add-gdrive <id> [--name <label>] [--scope drive-file\|drive] [--drive-id <id>] [--client-name <name>]` | Register a Google Drive account (default `drive.file` restricted scope) |
| `drivequilt provider add-webdav <id> <endpoint> --username <user> [--name <label>] [--root /] [--allow-insecure-http] [--alpha-cloud]` | Register a WebDAV or Alpha Cloud v7.0 provider (prompts password interactively via `rpassword`) |
| `drivequilt provider login <id>` | Authorize a Google Drive account via system browser OAuth2 PKCE (`S256`) loopback flow |
| `drivequilt provider reconnect <id>` | Re-authorize an existing Google Drive account while preserving its local provider ID |
| `drivequilt provider logout <id>` | Revoke Google tokens (best-effort) and delete local vault credentials (never deletes remote files) |
| `drivequilt provider quota <id>` | Query storage quota and shared-usage status for a provider |
| `drivequilt provider health [id]` | Check live health status for one or all configured providers |
| `drivequilt provider list` | List all configured providers and live health |
| `drivequilt provider remove <id>` | Unregister a provider from config and remove its local vault credential (never deletes remote/local files) |
| `drivequilt provider info <id>` | Display capabilities, location, health, and quota info |
| `drivequilt storage summary` | Display combined quota estimate, honestly marking incomplete/unknown quotas and deduplicating shared Google identities |
| `drivequilt index [virtual_path] [--mode shallow\|content] [--batch-size N] [--no-prune]` | Index metadata (or fast partial/full BLAKE3 content identity) into the local SQLite WAL + FTS5 database |
| `drivequilt search <query> [--limit N] [--offset N]` | Global SQLite FTS5 search (`ext:`, `account:`, `kind:`, `size:`, `offline:`, `trashed:`; works offline, `limit <= 100`) |
| `drivequilt stats` | Display metadata DB schema version, online/offline accounts, entry counts, duplicate-size candidates, and disk footprint |
| `drivequilt ls [virtual_path]` | List namespace root `/` or direct entries of a virtual directory |
| `drivequilt stat <virtual_path>` | Show normalized metadata (kind, size, stable file ID if supported, modification timestamp) |
| `drivequilt mkdir <virtual_path>` | Create a directory inside a registered provider |
| `drivequilt upload <local_src> <virtual_dst> [flags]` | Stream a local OS file into a provider with BLAKE3 verification |
| `drivequilt download <virtual_src> <local_dst> [flags]` | Stream a file to a local OS path via atomic `.drivequilt-part-*` staging |
| `drivequilt copy <src_vp> <dst_vp> [flags]` | Copy within or across providers (local, Google Drive, WebDAV, Alpha Cloud) with bounded memory & BLAKE3 verification |
| `drivequilt move <src_vp> <dst_vp> [--overwrite \| --skip] [--buffer-size N]` | Safely move via durable SQLite journal (`copy` → verify BLAKE3 → persist hash → delete source) with `indicatif` progress bar |
| `drivequilt transfer list [--state <STATE>] [--limit N]` | List jobs in the persistent `transfer_jobs` journal |
| `drivequilt transfer enqueue <copy\|move> <src> <dst> [--overwrite \| --skip]` | Queue a durable `copy` or `move` job without executing it yet |
| `drivequilt transfer run [--concurrency N] [--per-provider N] [--max-retries N]` | Run queued jobs with crash recovery, bounded global/per-provider semaphores, and `backon` jittered exponential retries |
| `drivequilt transfer pause\|resume\|cancel\|retry <id>` | Transition a durable transfer job's lifecycle state |
| `drivequilt transfer clear` | Delete terminal (`completed`, `failed`, `cancelled`) rows from the journal |
| `drivequilt rename <src_vp> <dst_vp> [--overwrite \| --skip]` | Rename/move within the **same** provider |
| `drivequilt delete <virtual_path> [--dir] --yes` | Delete a file (trash by default on Google Drive) or empty directory (explicit `--yes` required) |
| `drivequilt doctor` | Inspect config path, schema version, platform, and provider health (secret-free) |

### Transfer Flags (`upload`, `download`, `copy`)
- `--overwrite`: Explicitly replace destination if it exists.
- `--skip`: Keep existing destination untouched and exit `0`.
- `--buffer-size <BYTES>`: Bounded buffer size clamped to `4 KiB..16 MiB` (default `1 MiB`).
- `--no-verify`: Skip post-transfer BLAKE3 verification pass.

## Examples
```bash
drivequilt auth configure
drivequilt auth status
drivequilt provider add-gdrive personal --name "Google Personal"
drivequilt provider add-gdrive college --name "Google College"
drivequilt provider login personal
drivequilt provider add-webdav alpha-cloud https://<host>/dav --username <user> --alpha-cloud
drivequilt provider quota personal
drivequilt storage summary
drivequilt ls /personal/
drivequilt copy /personal/report.pdf /alpha-cloud/report.pdf
drivequilt delete /personal/old.tmp --yes
drivequilt doctor --json
```

## Phase 2 Limitations
- Google Drive uses BYO Desktop OAuth Client ID mode; live real-account sign-in requires owner-supplied credentials in Google Cloud Console (see [GOOGLE_DRIVE_SETUP.md](../providers/GOOGLE_DRIVE_SETUP.md)).
- Google Drive resumable upload sessions are not yet implemented (multipart upload is active).
- WebDAV `RFC 4331` quota reporting and local OS disk free-space quota reporting remain honestly reported as `Unknown`.
- SQLite metadata indexing, global FTS5 search, and the persistent transfer manager (`move` / `transfer`) are implemented and verified; the native Iced desktop GUI remains planned for Phase 5.
