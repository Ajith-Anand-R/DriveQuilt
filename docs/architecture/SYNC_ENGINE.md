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

## Persisted Deletion Policy

`sync_pairs.soft_delete` is an integer compatibility field. New saves encode
`Mirror = 0`, `Preserve = 1`, and `TrashOrArchive = 2`, so all three settings
survive a restart. Migration 0002 stored only 0 or 1. For historical rows,
value 1 is ambiguous and is loaded as `Preserve` to avoid propagating a deletion
that the user may not have selected. Users with an older bidirectional pair
that intended archive propagation must select `TrashOrArchive` again and save
the pair. Unknown values fail to load instead of selecting a deletion policy.

Migration 0003 adds columns for `delete_guard_min_files`, `device_label`, and
`archive_prefix`. New and updated pairs persist these settings exactly. Older
rows receive a conservative guard minimum of zero because the original value
was not stored and cannot be reconstructed.
