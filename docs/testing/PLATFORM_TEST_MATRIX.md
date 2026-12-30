# Platform Test Matrix

| Platform | Tier | Build Target | Key Platform-Specific Checks |
| --- | --- | --- | --- |
| Windows 11/10 x86_64 | **Tier 1 (Primary)** | `x86_64-pc-windows-msvc` | Long paths, reserved names, Credential Manager, removable volume UUID, Iced/wgpu DX12, future WinFsp |
| Ubuntu 24.04 x86_64 | **Tier 1** | `x86_64-unknown-linux-gnu` | Case sensitivity, POSIX perms, symlinks, Secret Service (D-Bus), Wayland/X11, future FUSE3 |
| macOS (Apple Silicon) | **Tier 2** | `aarch64-apple-darwin` | Case-insensitive APFS nuances, Keychain, Metal/wgpu rendering, bundle signing |
| Windows ARM64 | Future | `aarch64-pc-windows-msvc` | Evaluate emulation flag (`emulation = false` only if driver-bound) |
| Linux ARM64 | Future | `aarch64-unknown-linux-gnu` | Raspberry Pi / NAS companion CLI |
