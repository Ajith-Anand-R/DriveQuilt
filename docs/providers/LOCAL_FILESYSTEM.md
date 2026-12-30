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
