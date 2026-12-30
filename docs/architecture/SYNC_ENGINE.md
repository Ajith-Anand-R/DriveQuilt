# Sync & Backup Engine (Phase 7)

## Modes

1. **One-Way Backup (Local -> Destination):** Mirrors additions/updates from a local folder to a target account or pool. Optional soft-delete/version retention (never instantly wipes remote backups on accidental local deletion unless user explicitly selects exact mirror).
2. **Bidirectional Sync:** Compares local and remote state against a last-known-good snapshot baseline (`sync_baselines` table) to distinguish additions, edits, renames, and deletions unambiguously.

## Conflict Resolution Matrix

| Local Change | Remote Change | Action |
| --- | --- | --- |
| Unchanged | Modified | Pull remote |
| Modified | Unchanged | Push local |
| Deleted | Unchanged | Apply delete per policy (default: trash/archive) |
| Modified | Modified | **Conflict:** never overwrite silently; keep both (`<name>.conflict-<device>-<ts>`) or prompt user |
| Modified | Deleted | **Conflict:** preserve modified local copy and notify user |

## Safety Controls

- **Dry-run preview** showing exact counts of uploads, downloads, renames, conflicts, and deletes before execution.
- **Deletion safety guard:** Pause automatically if a single run attempts to delete more than a configurable percentage (e.g., 20%) of files in a backed-up root.
- **Ignore rules:** Built-in `.gitignore`-style patterns (e.g., `.tmp`, `Thumbs.db`, `node_modules`, `target/`).
