# ADR-0010: Optional Isolated Virtual Drive Mounting

- **Status:** Accepted (Deferred to Phase 11)
- **Context:** Users want optional Windows Explorer / Finder / Linux drive mounting, while core DriveQuilt must remain zero-driver, permissive-licensed, and fast to install.
- **Alternatives:** Bundling WinFsp driver in core installer from day 1 (adds UAC/kernel-driver friction, AV false positives, `LGPL-3.0-only` wrapper licensing coupling).
- **Selected Approach:** Isolate mounting in an optional `drivequilt_mount` crate (off by default) in Phase 11: `winfsp` on Windows (unmodified official MSI + FLOSS exception attribution), `fuser` (`MIT`) on Linux, macOS FUSE/FileProvider evaluation.
- **Tradeoffs:** Virtual drive mounting arrives after core explorer/transfers/pooling are rock-solid.
- **Consequences:** Clean core license, zero kernel-driver risks in MVP, optional opt-in experience for power users.
- **Reconsider If:** Microsoft/Apple ship simpler user-space cloud-file APIs (e.g., Windows Cloud Files API `CfApi` / macOS `FileProvider`) offering better native integration without third-party drivers.
