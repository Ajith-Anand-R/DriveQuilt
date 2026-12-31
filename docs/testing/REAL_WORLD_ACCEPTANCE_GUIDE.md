# DriveQuilt Real-World Integration Testing Guide

This guide walks through live integration verification that **cannot** be substituted by mocks or unit tests: connecting **two authorized Google Drive accounts**, testing **physical removable storage**, and verifying **quota exhaustion, crash recovery, and safe failure handling**.

> **Safety Rule:** Always use **dedicated test folders** and **disposable test files**. Never run destructive or move tests against unrelated personal files.

---

## 1. Two Authorized Google Drive Accounts

### Prerequisites
- A BYO Google Cloud Desktop OAuth Client ID (with Google Drive API enabled).
- Two test Google accounts (e.g., `gdrive_a`, `gdrive_b`) with isolated folders such as `DriveQuilt_Test_A/` and `DriveQuilt_Test_B/`.

### Steps
1. Open **DriveQuilt → Connected Storage → Add Google Drive**.
2. Save your Desktop OAuth Client credentials (stored strictly in Windows Credential Manager; never written to plaintext config files).
3. Add account **`gdrive_a`** and complete browser loopback PKCE sign-in.
4. Repeat for account **`gdrive_b`**.
5. **Verify account isolation:** Upload `only_in_a.txt` to `/gdrive_a/DriveQuilt_Test_A/`. Confirm it does **not** appear under `/gdrive_b/` and that restarting DriveQuilt keeps both tokens isolated and valid.
6. **Verify token refresh:** Confirm expired access tokens refresh silently via the stored refresh token without re-prompting.
7. **Verify cross-account copy & move:**
   - Copy a 50 MiB disposable file from `/gdrive_a/` to `/gdrive_b/` via **Dual-Pane (`Ctrl+Shift+D`)** or **Clipboard (`Ctrl+C` / `Ctrl+V`)**.
   - Confirm the transfer queue auto-starts, shows progress, completes with matching `BLAKE3` checksum, and preserves the source.
   - Repeat as a **Move** and confirm the source is removed **only after** destination verification succeeds.
8. **Verify Storage Pooling:**
   - Open **Storage Pools → Create Pool**, add `gdrive_a` and `gdrive_b`, and inspect combined capacity/health.
   - Write a disposable file to the pool and confirm placement obeys the chosen policy.
9. **Verify Quota Exhaustion & Interrupted Transfers:**
   - Cancel a large upload mid-transfer from **Transfers → Cancel**; confirm no corrupt final file appears at destination and the source remains intact.
   - Disconnect network briefly during transfer, reconnect, and verify retry / recovery behavior.

---

## 2. Physical Removable / Cross-Volume Storage Testing

### Prerequisites
- A second physical volume or USB flash drive (e.g., `D:\` or `E:\`) containing an empty test folder `DQ_Test_USB\`.

### Steps
1. Connect `D:\DQ_Test_USB` under **Connected Storage → Add Local Folder**.
2. Open **Explorer → Dual-Pane (`Ctrl+Shift+D`)** with a local folder on `C:\` (left) and `D:\DQ_Test_USB` (right).
3. Copy 1,000 small files (`1 KiB`) and one `256 MiB` file across `C:` → `D:`. Verify byte counts and `BLAKE3` checksums match.
4. Move a test directory across `C:` → `D:` with an existing colliding filename under `ConflictPolicy::Skip`; confirm skipped files in `C:` are **never deleted**.
5. **Unplug the USB drive mid-transfer** (disposable test files only!). Confirm DriveQuilt reports an explicit error, does **not** hang or crash, preserves source files on `C:`, and recovers cleanly when the drive is reconnected.

---

## 3. Sync, Duplicate Protection & Crash Recovery

1. Configure a one-way **Sync & Backup** pair from a disposable local folder to `gdrive_a/DriveQuilt_Test_Backup/`.
2. Run backup → delete a local file → re-run backup. Confirm the remote backup copy is preserved (deletion guard active).
3. Open **Duplicates**, mark one verified copy as **Protected Backup**, and confirm DriveQuilt refuses to remove the protected copy or the final remaining copy.
4. Force-close DriveQuilt (`Task Manager`) during a large queued transfer and relaunch. Confirm durable SQLite recovery marks/requeues the interrupted job safely without corrupting source files.
