# DriveQuilt Windows Installation Guide

**Version:** `0.1.0-alpha.5` (Release Candidate — **unsigned binary**)  
**License:** `MIT OR Apache-2.0` (see `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`, and `THIRD_PARTY_NOTICES.md`)

> **Code Signing Notice:** This release candidate binary is **not digitally signed**. Windows SmartScreen may display an "Unknown publisher" prompt on first launch. Verify the SHA-256 checksum below before running.

## Option 1: Compiled Windows Installer (Recommended — No Admin Required)

Run `DriveQuilt-0.1.0-alpha.5-x64-Setup.exe` (built with official Inno Setup 6.7.3).
It installs per-user into `%LOCALAPPDATA%\Programs\DriveQuilt`, creates Start Menu (and optional Desktop) shortcuts, bundles all 7 vendored upstream licenses, preserves existing configuration on upgrade, and registers in **Settings → Apps → Installed apps**.

## Option 2: Portable Usage (Zero Installation)

1. Extract `DriveQuilt-0.1.0-alpha.5-x86_64-pc-windows-msvc-portable.zip` to any folder.
2. Verify checksum in PowerShell:
   ```powershell
   Get-FileHash .\drivequilt-desktop.exe -Algorithm SHA256
   ```
3. Launch `drivequilt-desktop.exe` directly.

## Option 2: Per-User Windows Installer (No Admin Required)

From the extracted folder:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\Install-DriveQuilt.ps1 -DesktopShortcut
```

This installs DriveQuilt into `%LOCALAPPDATA%\Programs\DriveQuilt`, creates Start Menu (and optional Desktop) shortcuts, and registers an entry in **Settings → Apps → Installed apps**.

To uninstall cleanly:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\DriveQuilt\Install-DriveQuilt.ps1" -Uninstall
```

## Option 3: Build an Inno Setup `.exe` Installer

With [Inno Setup 6](https://jrsoftware.org/isinfo.php) installed:

```powershell
iscc packaging\windows\DriveQuilt.iss
```

## Requirements & Privileges

- Windows 10/11 (x64)
- No administrator privileges required for normal usage.
- Raw NTFS MFT/USN indexing automatically falls back to fast native parallel walking when running without elevation.
- Credentials are stored exclusively in the Windows Credential Manager (never in plaintext config files).
