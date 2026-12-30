# Alpha Nexus CLI Reference (`alpha-nexus`)

Version: `0.1.0-alpha.1` (Phase 1 — Core Storage Engine).

## Global Options
- `--config <PATH>`: Override configuration file path (defaults to `ALPHA_NEXUS_CONFIG`, `%APPDATA%\alpha-nexus\config.toml` on Windows, `$XDG_CONFIG_HOME/alpha-nexus/config.toml` on Linux, `~/Library/Application Support/alpha-nexus/config.toml` on macOS).
- `--json`: Emit machine-readable JSON output to `stdout`.
- `-h, --help`: Display command help and usage examples.
- `-V, --version`: Display CLI version.

Logs and transfer progress are written strictly to `stderr`. Command results and JSON payloads are written strictly to `stdout`.

## Exit Codes
| Code | Meaning |
| ---: | --- |
| `0` | Success |
| `1` | General operational error (I/O, missing file, permission denied, integrity mismatch) |
| `2` | Invalid input, path, configuration, range, or missing `--yes` confirmation |
| `3` | Provider unavailable / offline |
| `4` | Conflict (`AlreadyExists`, `DuplicateProvider`, `DirectoryNotEmpty`) |

## Commands

| Command | Description |
| --- | --- |
| `alpha-nexus version` | Print version, edition, OS, and architecture |
| `alpha-nexus provider add-local <id> <path> [--name <label>]` | Register an existing local directory as a provider |
| `alpha-nexus provider list` | List all configured providers and live health |
| `alpha-nexus provider remove <id>` | Unregister a provider from config (never deletes files on disk) |
| `alpha-nexus provider info <id>` | Display capabilities, location, health, and quota info |
| `alpha-nexus ls [virtual_path]` | List namespace root `/` or direct entries of a virtual directory |
| `alpha-nexus stat <virtual_path>` | Show normalized metadata (kind, size, modification timestamp) |
| `alpha-nexus mkdir <virtual_path>` | Create a directory inside a registered provider |
| `alpha-nexus upload <local_src> <virtual_dst> [flags]` | Stream a local OS file into a provider with BLAKE3 verification |
| `alpha-nexus download <virtual_src> <local_dst> [flags]` | Stream a file to a local OS path via atomic `.nexus-part-*` staging |
| `alpha-nexus copy <src_vp> <dst_vp> [flags]` | Copy within or across providers with bounded memory & BLAKE3 verification |
| `alpha-nexus rename <src_vp> <dst_vp> [--overwrite \| --skip]` | Rename/move within the **same** provider (cross-provider move deferred to Phase 4) |
| `alpha-nexus delete <virtual_path> [--dir] --yes` | Delete a file or empty directory (explicit `--yes` required) |
| `alpha-nexus doctor` | Inspect config path, platform, and provider health (secret-free) |

### Transfer Flags (`upload`, `download`, `copy`)
- `--overwrite`: Explicitly replace destination if it exists.
- `--skip`: Keep existing destination untouched and exit `0`.
- `--buffer-size <BYTES>`: Bounded buffer size clamped to `4 KiB..16 MiB` (default `1 MiB`).
- `--no-verify`: Skip post-transfer BLAKE3 verification pass.

## Examples
```bash
alpha-nexus provider add-local documents "D:/Documents"
alpha-nexus provider add-local backup "E:/Backup"
alpha-nexus provider list
alpha-nexus ls /documents/
alpha-nexus stat /documents/report.pdf
alpha-nexus copy /documents/report.pdf /backup/report.pdf
alpha-nexus delete /backup/old.tmp --yes
alpha-nexus doctor --json
```

## Phase 1 Limitations
- Local filesystem and in-memory providers only; no cloud OAuth providers yet (Phase 2).
- Cross-provider `move` is intentionally deferred until the Phase 4 durable transfer journal.
- OS disk free-space quota reporting is currently `false` (honestly reported, zero hardcoded values).
