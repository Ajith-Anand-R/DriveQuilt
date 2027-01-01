# DriveQuilt v0.1.1 — experimental public preview

This update rebuilds the Linux package on Ubuntu 24.04 and checks that both packaged executables load there. It addresses the GLIBC 2.43 requirement that prevented the v0.1.0 Linux desktop binary from starting on Ubuntu 24.04.

The dependency lockfile also updates `zbus` to the patched `5.19.3` release for `RUSTSEC-2026-0752`.

DriveQuilt includes a native desktop explorer, CLI, immutable versioned local backups, recovery snapshots, and optional cloud backends. This preview is for community testing, not production backup assurance. Keep independent copies of important files.

Cloud adapters have mock tests but have not been verified with live accounts across providers. Remote no-replace writes and safe source removal remain incomplete; do not enable destructive operations on important data. Windows tray and RustyFiles lifecycle, disk-full recovery, long-running backups, and cross-platform installs need broader real-world testing.

Download the platform archive and its `.sha256` checksum. Windows users can use the separately packaged RustyFiles add-on ZIP after its community catalog review. Release archives contain the CLI and desktop executable, licenses, and third-party notices. Builds are unsigned; the macOS build is not notarized. GitHub Actions build provenance is attached to each archive.

Report reproducible issues at https://github.com/Ajith-Anand-R/DriveQuilt/issues. See README.md for installation instructions and known limitations.
