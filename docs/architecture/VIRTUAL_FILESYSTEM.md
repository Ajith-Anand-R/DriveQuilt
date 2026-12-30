# Virtual Filesystem & Unified Namespace

## Namespace Design

DriveQuilt presents a single logical hierarchy without hiding physical ownership:

```text
/
├── accounts/
│   ├── google-personal/       # Provider: gdrive (account_id: ...)
│   ├── google-college/        # Provider: gdrive (account_id: ...)
│   ├── alpha-cloud/           # Provider: alpha_cloud
│   ├── onedrive-main/         # Provider: onedrive
│   └── usb-backup-1tb/        # Provider: local_fs (volume UUID tracked)
├── pools/
│   └── my-storage-pool/       # Logical view mapping intact files -> backing accounts
└── protected/
    └── important-docs/        # Protection Mode entries with replica health badges
```

## Path Validation & Security Invariants

Every virtual path passes through a strict `VirtualPath` parser in `drivequilt_core`:
- UTF-8 valid, forward-slash (`/`) normalized internally.
- Rejects NUL bytes (`\0`), control characters (`0x00..=0x1F`), and empty segments.
- Rejects traversal segments (`.`, `..`) and Windows-style backslash smuggling (`\`).
- Rejects reserved Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`) and trailing dots/spaces when materializing onto local filesystems.
- Preserves original `display_name` separately from sanitized local filesystem names.

## Handling Provider Identity Edge Cases

- **Duplicate filenames (Google Drive):** Two files in the same folder can share the exact same name! In `accounts/`, entries are keyed by `(account_id, native_id)`. If a collision occurs in display paths, the UI displays both entries with disambiguating short ID suffixes (never silently dropping or merging them!).
- **Case sensitivity:** Linux/S3/Google Drive are case-sensitive; Windows/macOS local disks are typically case-insensitive. Collision detection flags `Foo.txt` vs `foo.txt` before copying to a case-insensitive target.
- **Native virtual docs:** Google Docs/Sheets/Slides appear as `VirtualDocument` with clear export-format choices rather than pretending to be raw byte files.
- **Shared files & shortcuts:** Displayed in a distinct `Shared with me` virtual sub-root so quota and ownership stay unambiguous.
