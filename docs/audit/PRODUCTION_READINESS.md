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
- **RustyFiles public catalogue submission** requires a tagged GitHub Actions CI release (`vX.Y.Z`) uploading the ZIP as `github-actions[bot]`, VirusTotal review, and PR to `rustyfiles/addons.json` (do not hand-upload).
- **Live cloud credentials (DQ-011):** Live verification against authorized Google Drive, Mega, pCloud, Proton Drive, S3/R2/B2, OneDrive, Dropbox, SFTP, and WebDAV accounts remains an external blocker.
- **Interactive UI smoke coverage:** System tray icon clicks (`close_to_tray`, pause/resume, reopen, exit), the 60-second Quick Protect wizard, and the GUI `rclone` onboarding/reconnect modals are compiled, unit-tested where applicable, and verified in release launch (`Responding=True`), but have not yet had automated OS-level click-through acceptance tests.
- **Long-duration soak test / true disk-full ENOSPC test:** Multi-hour background soak testing and OS-level full-volume (`ENOSPC`) fault injection have not yet been run (unwritable destination preservation and 200-file concurrent-edit/cancel/reconnect tests pass in `failure_cases.rs`).
- **Pre-existing vendor test exclusions:** As tracked in `CAPABILITY_MATRIX.md`, 20 `rf-archive` tests exercising excluded git-only `rarchive` and 1 `rf-win-ops` test exercising excluded GUI `dnd` remain excluded by design.

## Latest local verification (2026-12-31 — Beta Optimization, Tray, Graphical `rclone` & RustyFiles Lifecycle)

### Idle Memory & CPU Regression Fix (`wgpu` → `tiny-skia` default)
- Root cause: enabling `"wgpu"` in root `Cargo.toml`'s default `iced` features initialized DX12/Vulkan device + shader pipelines + swapchains.
- Fix: restored `"tiny-skia"` as the default renderer and exposed optional `gpu = ["iced/wgpu"]` in `apps/desktop/Cargo.toml`.
- Measured Windows release idle results (15 s idle, 10 s CPU delta):
  - Before (`wgpu` + `tiny-skia`): `exe = 35,293,184 B (33.66 MiB)`, `WS = 189.24 MiB`, `Peak = 189.24 MiB`, `Private = 273.50 MiB`, `CPU_10s = 0.203 s`.
  - After (`tiny-skia`, before `tray-icon`): `exe = 30,433,792 B (29.02 MiB)` (**−4.64 MiB**), `WS = 48.27 MiB` (**−74.5%**), `Peak = 48.89 MiB`, `Private = 31.41 MiB` (**−88.5%**), `CPU_10s = 0.016 s` (**−92.1%**).
  - After (`tiny-skia` + `tray-icon 0.29.0`, isolated RustyFiles sandbox): `WS@5s = 51.59 MiB`, `WS@15s (post live look.json swap) = 51.59 MiB`, `Peak = 52.11 MiB`, `Private = 32.17 MiB`, `CPU_10s = 0.047 s`, `Responding = True`.
  - Separate upgrade run (`0.1.0 → 0.1.1`): `WS = 53.32 MiB`, `Peak = 53.64 MiB`, `Private = 34.07 MiB`, `CPU_10s = 0.219 s`, `Title = 'DriveQuilt — Protection'`, `Responding = True`, `ConfigSurvived = True`.

### RustyFiles Add-on Lifecycle & Clean Windows Sidecar Verification
- **Release binary (`target/release/drivequilt-desktop.exe`, `task-534`)**: `30,663,168 B (29.24 MiB)`.
- **Repackaged core add-on ZIP (`dist/addon-beta/drivequilt-0.1.0-x64.zip`, `task-534`)**: `14,121,565 B (13.47 MiB)`, SHA-256 `b4adb8aae7b24fc8ba1a1f888ebd6bd5368879310ffceef570871e53262ff48c` (`drivequilt.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md` at ZIP root).
- **Repackaged full sidecar ZIP (`dist/addon-beta-full/drivequilt-0.1.0-x64.zip`, with `rclone.exe`, `task-534`)**: `68,858,869 B (65.67 MiB)`, SHA-256 `95dade33fd5d3d05a7ba33aab8ca76b2336f4bf2b1e798a08fb82c3c8d8446fc`.
- Verified lifecycle run (`task-466`, `task-470`, pre-Reconnect ZIP `14,119,907 B` SHA-256 `781c65cd79195cad83d9e8a2949fd63c0d71e99f0425fa9d759b7a4312919582`): `local-addons.json` hash/size match, live atomic `.tmp` → rename `look.json` swap (`WS` flat at `51.59 MiB`), single-instance second launch (exit `0`, primary running), `--uninstall` (exit `0`, primary stopped, `dataDir` preserved), `0.1.0 → 0.1.1` upgrade config survival, and clean Windows folder sidecar auto-discovery of `rclone.exe` (`v1.75.2-DEV`, `in-memory (NUL)`) with `DRIVEQUILT_RCLONE_BIN` unset.
- Repackaged local beta outputs (`dist/addon-beta/`, `dist/addon-beta-full/`) are updated locally from `task-534` and left uncommitted; ensure the next tagged CI build generates canonical published ZIPs.

### Tests, Formatting, Clippy & Audits
- `rustfmt --check` on all 11 modified/new non-vendor `.rs` files (`task-534`) plus `views/sync.rs`: **passed** (exit `0`; `vendor/` untouched).
- `cargo test` workspace unit tests (`task-495`, exit `0`): `drivequilt_archive` (`4/4`), `drivequilt_auth` (`6/6`), `drivequilt_core` (`10/10`), `drivequilt_crypto` (`0`), `drivequilt_metadata` (`1/1` unit; prior `17/17` incl. `v6`), `drivequilt_native_index` (`7/7`), `drivequilt_native_ops` (`6/6`), `drivequilt_pool` (`1/1`), `drivequilt_search` (`6/6`), `drivequilt_storage` (`5/5` unit), `drivequilt_storage_analysis` (`1/1`), `drivequilt_stream` (`13/13`), `drivequilt_transfer` (`3/3`).
- `cargo test -p drivequilt_sync --test failure_cases` (`task-534`): **5/5 passed** (`6.39 s`: unwritable destination preservation, cancelled backup recovery, removable drive disconnect/retry/reconnect, concurrent edits preserving previous snapshot, 200-file snapshot/prune/restore).
- `cargo test -p drivequilt_desktop --bin drivequilt-desktop` (`task-534`): **23/23 passed** (`0.01 s`).
- `cargo clippy --no-deps -p drivequilt_desktop -- -D warnings` (`task-534`): **exit `0`** (0 errors/warnings).
- `cargo deny check` (`task-521`): **exit `0`** (`advisories ok, bans ok, licenses ok, sources ok`).
- `cargo audit` (`task-521`): **exit `0`** (8 pre-existing allowed warnings; `lru 0.16.4` `RUSTSEC-2026-0253` unreachable under `tiny-skia`).

**Release recommendation:** ready for controlled community beta testing and independent Codex re-audit. Do not tag, publish, or submit to Rustyard without explicit owner authorization.
