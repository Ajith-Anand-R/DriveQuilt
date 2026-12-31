# Local Filesystem Provider Design (Phase 1)

Covers local folders, external HDDs, USB drives, and SD cards.

## Integration Strategy
- Backend: Apache OpenDAL `services-fs` (`0.60.0`) with safe root containment and local metadata inspection (`std::fs` inside `spawn_blocking`).

## Key Requirements
- **Removable Volume Identity:** Identify USB/HDD/SD drives using OS volume UUID/serial where available so changing drive letters (`E:` -> `F:`) does not orphan indexed files or break offline badges.
- **Symlink Safety:** Do not follow symlinks outside the configured root directory by default. Warn clearly on broken/looping symlinks.
- **Atomic Writes:** Stage writes to a sibling `.part` file, flush/fsync, verify size/hash, and atomically rename.
- **Windows Edge Cases:** Handle reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`9`, `LPT1`–`9`), trailing dots/spaces, case-insensitive collisions, and extended path length prefixes (`\\?\`).
- **Quota Reporting:** Query OS free/total space on the mounted volume, clearly distinguishing removable media unavailability.

## Implemented no-replace streaming commit (2026-12-31)

For `Fail`/`Skip`, the provider writes an owned UUID stage inside the hidden
`.drivequilt-stage` directory through OpenDAL, then commits the closed stage with
an atomic hard link to the final filename. Concurrent destination creation is
preserved and returns `AlreadyExists`; there is no replacing-rename fallback.
Explicit overwrite keeps the separate OpenDAL atomic writer path. Staging and
destination containment are rechecked, and commit/cleanup failures are surfaced.
Filesystems without hard links fail safely. The `create_no_replace` capability
describes this writer contract, not every native copy/rename operation.

The regression suite covers racing destination creation for both policies,
abort cleanup, existing-file preservation, ordinary upload/copy workflows and
legacy capability snapshots. Cross-platform/power-loss durability and orphaned
stage reconciliation still require dedicated verification; no Windows-only run
certifies those recovery properties.
