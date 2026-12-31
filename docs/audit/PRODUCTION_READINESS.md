# Production readiness decision

**Decision: Release Candidate (alpha) — ready for independent Codex re-audit, NOT yet cleared for public production release.** All actionable defects from the original 24-finding audit (23 of 24, including DQ-005, DQ-010, DQ-012, DQ-013, DQ-014, and DQ-023) are remediated and verified locally. All four engines (`drivequilt_pool`, `drivequilt_sync`, `drivequilt_crypto`, `drivequilt_stream`) are integrated into both `drivequilt_cli` and `drivequilt_desktop`.

## Follow-up implementation gates (2026-12-31)

The original 24-finding counts are historical. Follow-up review for Manage Copies
identified additional data-safety requirements in
[DQ-025–DQ-029](ISSUE_REGISTER.md#follow-up-findings-2026-12-31-outside-the-historical-counts-above).
Local no-replace streaming commit, stream byte-count checks and CLI startup were
corrected. Legacy moves now revalidate source metadata and full content after
durable destination verification, but the final check-to-delete race remains.
Cloud conditional-create contracts and atomic conditional removal or recoverable
retention still need remediation. Managed copy placement is
restricted to destination adapters exposing verified no-replace writers and never
deletes source files. These are implementation gates, not merely missing live
credentials; do not infer production clearance from the historical audit counts.

## External release gates

- **DQ-011 (external blocker):** Controlled live cloud-provider contract checks and account lifecycle tests (Google Drive, WebDAV/Alpha Cloud, S3/R2/B2, OneDrive, Dropbox, SFTP, FTP) require authorized live credentials. Mock verification is not claimed as live verification.
- Cross-platform packaging and install/upgrade validation via a tagged GitHub Actions run of the updated `.github/workflows/release.yml` (Linux/macOS/Windows) requires owner release approval.
- Transparent OS Explorer encryption remains intentionally deferred until OS-level recovery guarantees are established.
- **Unmaintained transitive warnings:** 6 transitive crates reported by `cargo audit` (`chrono`, `rustybuzz`, `ttf-parser`, `zbus_names`, `zvariant`, `zvariant_derive`) have no upstream fixed upgrade. `lru 0.16.4` (`RUSTSEC-2026-0253`) is **unreachable** and never compiled/linked on any target after switching `iced` to `tiny-skia`.

## Current local evidence

Current Windows release executables (`0.1.0-alpha.5`, `tiny-skia` default renderer):
- `target/release/drivequilt.exe`: **21,044,736 B (20.07 MiB)** (all 9 storage adapters via shared `load_configured_registry`, `provider add-s3`/`add-sftp`/`add-http`/`add-ftp`, `pool duplicates`/`protection`, `vault rotate-passphrase`)
- `target/release/drivequilt-desktop.exe`: **25,158,656 B (23.99 MiB)** — **1.91 MiB** smaller than the original 25.90 MiB `wgpu` baseline despite integrating all 9 storage adapters, Pool, Sync, Vault, Stream, and Explorer inline rename.
- Idle desktop memory at 15 s (Stage 9 measurement, pre-final wiring pass): **31,567,872 B (30.11 MiB)** working set, **32,272,384 B (30.78 MiB)** peak working set, **14,868,480 B (14.18 MiB)** private bytes, **0.000 s** idle CPU delta.
- Google Drive resumable upload (streaming mock): **1 MiB = 8.71 MiB**, **100 MiB = 20.54 MiB**, **500 MiB = 20.55 MiB**, **1 GiB = 20.57 MiB** peak working set (`+28 KiB` from 100 MiB to 1 GiB).
- Verification suite: `cargo nextest run --workspace --build-jobs 1 --status-level fail` **147 passed, 0 failed, 4 skipped** (the 4 skipped are the `#[ignore]` large-file benchmarks verified separately).

## Latest local verification (2026-12-31 — Protection Mode, Immutable Versioning & RustyFiles Add-on)

### Verified Windows Release Artifacts
- `target/release/drivequilt.exe`: **22,366,720 B (21.33 MiB)**
- `target/release/drivequilt-desktop.exe`: **35,293,184 B (33.66 MiB)**
- `dist/addon/drivequilt-0.1.0-x64.zip`: **16,021,741 B (15.28 MiB)** — SHA-256 `9839ac82c9e2b446467e675fc836403f60ed0cee54dfd3a092b1622f922f7f1e` (`drivequilt.exe` strictly at ZIP root per official RustyFiles spec).

### Real Windows GUI, Single-Instance & Throughput Measurements
- **GUI Launch (`--mode protection`)**: `Title='DriveQuilt — Protection'`, `Responding=True`.
- **Single-instance second launch**: exited cleanly (`0`), primary process kept running (`True`).
- **`--uninstall` graceful teardown**: exited cleanly (`0`), primary process exited (`True`).
- **Idle memory (15 s, current `wgpu` + `tiny-skia` build)**: `WorkingSet = 189.24 MiB`, `Peak = 189.24 MiB`, `Private = 273.50 MiB`, `Idle CPU Delta (10 s) = 0.203 s`.
  - **Honest defect / regression noted:** Switching back to `wgpu` alongside `tiny-skia` raised idle RAM from `30.11 MiB` (Stage 9 `tiny-skia`-only baseline) to `189.24 MiB` and idle CPU to ~2% single-core. Re-evaluating default renderer feature flags before public release is recommended.
- **Backup Throughput (64 MiB = 4 × 16 MiB random binary, local NVMe, release build):**
  - Backup (streamed `BLAKE3` verified): **0.26 s (246.0 MiB/s)**
  - Content-addressed immutable snapshot creation: **0.24 s (261.9 MiB/s)**
  - Deep `BLAKE3` integrity verification: **0.07 s (920.4 MiB/s)**

### Dependency & Lint Verification
- `cargo clippy --no-deps -p drivequilt_core -p drivequilt_metadata -p drivequilt_storage -p drivequilt_sync -p drivequilt_cli -p drivequilt_desktop -- -D warnings`: **0 errors**.
- `cargo deny check`: **`advisories ok, bans ok, licenses ok, sources ok`** (exit code `0`).
- `cargo audit`: **exit code `0`** (8 pre-existing allowed transitive warnings; no new vulnerabilities).
- **Verified tests:** `drivequilt_sync` (9 unit + 9 `sync_integration` + 3 `backup_recovery_integration` incl. multi-version independent recovery & deduplication proof), `drivequilt_storage::rclone_integration` (2/2 live against `rclone v1.75.2-DEV`), `drivequilt_desktop` (22/22 unit tests incl. `addon_look` & `single_instance`), `drivequilt_metadata` (17/17 incl. schema `v6`), `drivequilt_core` (10/10), `drivequilt_cli::dispatcher_tests` (1/1).

### Remaining Unresolved Defects & External Blockers
- **Higher idle RAM/CPU with `wgpu` enabled** (`189.24 MiB` working set vs `30.11 MiB` `tiny-skia`-only baseline).
- **System tray icon** is not yet implemented (app currently supports resident single-instance background supervision + `--uninstall` teardown without a shell notification-area tray icon).
- **Desktop GUI `rclone` onboarding wizard** is CLI-complete (`provider add-rclone`, `rclone status`, `rclone backends`); GUI modal for configuring new `rclone` backends directly from **Storage** is pending.
- **RustyFiles public catalogue submission** requires a tagged GitHub Actions CI release (`vX.Y.Z`) uploading the ZIP as `github-actions[bot]`, VirusTotal review, and PR to `rustyfiles/addons.json` (do not hand-upload).
- **Live cloud credentials (DQ-011):** Live verification against authorized Google Drive, Mega, pCloud, Proton Drive, S3/R2/B2, OneDrive, Dropbox, SFTP, and WebDAV accounts remains an external blocker.

**Release recommendation:** proceed to independent Codex re-audit and controlled live-cloud testing. Do not tag, publish, or submit to Rustyard without explicit owner authorization.
