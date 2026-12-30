# ADR-0008: Cross-Platform Strategy (Windows-Primary)

- **Status:** Accepted
- **Context:** Primary developer machine runs Windows 11 (MSVC + WSL Ubuntu 24.04 available); long-term product targets Windows, Linux, and macOS.
- **Alternatives:** Windows-only (limits OSS/Rust ecosystem adoption), simultaneous Tier-1 parity across all OSes + mobile from day 1 (slows MVP drastically).
- **Selected Approach:** Keep all `drivequilt_*` core crates strictly cross-platform and CI-tested across Windows, Linux, and macOS; treat Windows (`x86_64-pc-windows-msvc`) and Ubuntu Linux as Tier-1 desktop targets, macOS Apple Silicon as Tier-2.
- **Tradeoffs:** Platform-specific integrations (volume UUID, WinFsp/FUSE, OS installers) ship behind isolated modules.
- **Consequences:** Fast Windows-first iteration without accumulating unportable assumptions.
- **Reconsider If:** Contributor bandwidth warrants elevating macOS or ARM64 Linux to Tier-1.
