# Packaging Plan (Phase 10)

| Platform | Formats | Notes |
| --- | --- | --- |
| Windows x86_64 | Portable `.zip` (CLI + GUI) and/or MSI/NSIS installer | MSVC build (`x86_64-pc-windows-msvc`); evaluate code signing to reduce SmartScreen/AV false positives |
| Linux x86_64 | `.tar.gz`, AppImage, optional `.deb` / Flatpak | Clearly document `libsecret` / Wayland / X11 runtime requirements |
| macOS Apple Silicon | `.dmg` / `.tar.gz` | Code signing & notarization required for frictionless Gatekeeper launch |

Ensure release asset filenames clearly distinguish OS, architecture, and package type (e.g., `alpha-nexus-v0.1.0-x86_64-pc-windows-msvc.zip`) so Rustyard auto-matching never flags ambiguous platform assets!
