# Environment Setup

## Recommended Development Toolchain

### Primary (Windows 11 / 10 x86_64)
1. **Rust Toolchain:** `stable-x86_64-pc-windows-msvc` (`1.95+`; audited at `1.100.1`).
   - Components: `rustfmt`, `clippy`, `rust-src`, `llvm-tools-preview`, `rust-analyzer`.
   - Note: Even if `stable-x86_64-pc-windows-gnu` is set as global default, prefer `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc` for Alpha Nexus on Windows due to MSVC ABI alignment with Win32, Windows Credential Manager, wgpu/Iced, and future WinFsp.
2. **Visual Studio Build Tools / Community** with C++ desktop workload and Windows 10/11 SDK (needed for `bundled-full` SQLite C compilation and Windows linker).
3. **Git** (`2.40+`) configured with `core.autocrlf = false` and `core.eol = lf` (set locally in repo).

### Cargo Utilities (Required Now)
- `cargo-nextest` — fast isolated test runner
- `cargo-audit` — RustSec vulnerability auditing
- `cargo-deny` — license, ban, advisory, and source policy checks
- `cargo-llvm-cov` — coverage reporting (uses `llvm-tools-preview`)

### Cargo Utilities (Required Later / Optional)
- `cargo-outdated` / `cargo-machete` — dependency hygiene
- `cargo-bloat` — binary size profiling
- `cargo-flamegraph` — CPU profiling (Linux/WSL/Windows)
- `cargo-fuzz` — fuzz testing (nightly, Linux/WSL recommended; Phase 9)
- `cargo-mutants` — mutation testing (optional, Phase 9)
- `cargo-about` / `cargo-cyclonedx` — SBOM / third-party license notices (Phase 10)
- `cargo-semver-checks` — API compatibility if publishing library crates later
- `cargo-dist` — optional release packaging evaluation (Phase 10)

### WSL Ubuntu 24.04 (Cross-Platform Validation)
Currently WSL has GCC 13.3, Clang 18.1, CMake 3.28, Ninja 1.11, pkg-config 1.8, OpenSSL 3.0.13, and Git 2.43, **but lacks Rust and GUI/desktop dev headers**. When cross-testing Linux builds locally in WSL (Phase 1/5+):
- Install Rust via official `rustup` inside Ubuntu.
- For Iced/GUI and keyring/FUSE testing later: `libfontconfig1-dev`, `libfreetype-dev`, `libxkbcommon-dev`, `libwayland-dev`, `libsecret-1-dev`, `libsqlite3-dev` (optional if bundled), `libfuse3-dev` (Phase 11 only).
