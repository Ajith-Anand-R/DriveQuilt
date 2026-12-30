# Development Environment Audit (2026-12-30)

Actual results recorded directly from this machine during Phase 0.

## Reference Hardware
- **OS:** Microsoft Windows 11 Home Insider Preview Single Language (`10.0.26340`, 64-bit)
- **CPU:** AMD Ryzen 7 7435HS (8 cores / 16 logical processors)
- **RAM:** `15.8 GB`
- **Disk (`C:`):** `97.2 GB` free / `378.6 GB` used

## Windows Native Environment
| Tool / Component | Status | Exact Version / Path |
| --- | --- | --- |
| `git` | Installed | `2.56.0.windows.2` |
| `rustup` | Installed | `1.29.4` (default host `x86_64-pc-windows-msvc`) |
| `rustc` (default `gnu`) | Installed | `1.100.1 (20ddd0171 2026-11-25)` (`stable-x86_64-pc-windows-gnu`) |
| `rustc` (`msvc`) | Installed | `1.100.1 (20ddd0171 2026-11-25)` (`stable-x86_64-pc-windows-msvc`) |
| `cargo` | Installed | `1.100.1 (3acc79c0c 2026-11-05)` |
| `rustfmt` | Installed | `1.11.0-stable` |
| `clippy` | Installed | `0.1.100` |
| `rust-analyzer` | Installed | Present on both `gnu` and `msvc` toolchains |
| `rust-src` | **Newly Installed** | Added to both `stable-x86_64-pc-windows-gnu` and `stable-x86_64-pc-windows-msvc` |
| `llvm-tools-preview` | **Newly Installed** | Added to `stable-x86_64-pc-windows-msvc` |
| Visual Studio Community | Installed | `2026` (`C:\Program Files\Microsoft Visual Studio\18\Community`) |
| MSVC C++ Toolset | Installed | `14.52.37025` (not on default shell PATH; discovered by `cc`/Cargo) |
| Windows SDK | Installed | `10.0.28000.0` |
| `cmake` | Installed | `4.4.4` (via WinLibs mingw64 on PATH) |
| `ninja` | Installed | `1.13.2` (via WinLibs mingw64 on PATH) |
| `clang` / `pkg-config` / `gh` | Not Found | Optional / not required in Phase 0 |

## WSL Ubuntu 24.04 Environment
Distro: `Ubuntu-24.04` (Running, WSL2; note default WSL distro is `docker-desktop`, Stopped).

| Tool / Library | Status | Exact Version |
| --- | --- | --- |
| OS / Kernel | Installed | Ubuntu 24.04.5 LTS / `6.18.58.1-microsoft-standard-WSL2` |
| `gcc` / `g++` | Installed | `13.3.0` |
| `clang` | Installed | `18.1.3` |
| `cmake` / `ninja` / `make` / `ld` | Installed | `3.28.3` / `1.11.1` / `4.3` / Binutils `2.42` |
| `pkg-config` | Installed | `1.8.1` |
| `git` | Installed | `2.43.0` |
| `openssl` (pkg-config) | Installed | `3.0.13` |
| `rustup` / `rustc` / `cargo` | Missing | Not yet installed inside WSL Ubuntu (needed later for Linux local builds) |
| `fontconfig`, `freetype2`, `xkbcommon`, `wayland-client`, `libsecret-1`, `gtk+-3.0`, `sqlite3`, `fuse3` | Missing | Install via `apt` when running Linux GUI/keyring/FUSE tests |

## Cargo Development Utilities Audit
| Utility | Status | Version | Classification |
| --- | --- | --- | --- |
| `cargo-nextest` | Already Installed | `0.9.154` | **Required now** |
| `cargo-audit` | Already Installed | `0.23.0` | **Required now** |
| `cargo-deny` | Already Installed | `0.22.3` | **Required now** |
| `cargo-llvm-cov` | Already Installed | `0.9.4` | **Required now** |
| `cargo-bloat` | Already Installed | `0.12.1` | Required later (Phase 9) |
| `cargo-outdated` | Already Installed | `0.20.0` | Optional |
| `cargo-binstall` | Already Installed | Present in `.cargo/bin` | Optional |
| `cargo-miri` | Already Installed | Present in `.cargo/bin` | Optional (unsafe audit) |
| `cargo-machete` | Not Installed | — | Optional |
| `cargo-expand` | Not Installed | — | Optional |
| `cargo-flamegraph` | Not Installed | — | Required later (Phase 9) |
| `cargo-fuzz` | Not Installed | — | Required later (Phase 9, Linux/nightly) |
| `cargo-mutants` | Not Installed | — | Optional |
| `cargo-watch` / `bacon` | Not Installed | — | Optional |
| `cargo-dist` | Not Installed | — | Required later (Phase 10 eval) |
| `cargo-about` / `cargo-cyclonedx` | Not Installed | — | Required later (Phase 10) |
| `cargo-semver-checks` | Not Installed | — | Unnecessary until publishing library crates |

## Note on Tooling Hygiene
- No existing tools were uninstalled or downgraded.
- No global `.cargo/config.toml` exists; `rustup` default remains untouched (`stable-x86_64-pc-windows-gnu`). We use `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc` when building/verifying Windows MSVC artifacts.
