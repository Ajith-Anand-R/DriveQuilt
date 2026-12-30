# Remediation and command log

This pass changed download commit behavior, sync persistence, desktop preview containment and error reporting, transfer journal error propagation, and current-state documentation. See `ISSUE_REGISTER.md` for per-issue root cause, fix, verification and limitations. No cloud accounts or personal user files were used.

## Commands executed during this pass

| Command | Result at time of report |
| --- | --- |
| `cargo metadata --format-version 1 --no-deps` | Exit 0; 13 workspace packages |
| `cargo fmt --all -- --check` | Final exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Final exit 0; initial run caught a missing test semicolon, fixed before rerun |
| `cargo check --workspace --all-targets` | Final exit 0, after unused manifest aliases were removed |
| `cargo test --workspace` | Final exit 0: 137 passed, 0 failed across 36 result groups. Earlier attempts exposed pool rejection ordering, S3 mock contract, and memory capability flag defects, all fixed. |
| `cargo nextest run --workspace` | Final exit 0: 137 passed, 0 skipped across 25 binaries |
| `cargo doc --workspace --no-deps` | Exit 0 |
| `cargo deny check` | Final exit 0 with duplicate/unmatched-allowance warnings |
| `cargo audit` | Final exit 0; 791 crate dependencies, 8 allowed warnings including `lru` unsoundness |
| `cargo build --release --workspace` | Final exit 0; CLI 17,737,728 B and desktop 27,155,456 B (`0.1.0-alpha.5`) |
| `./scripts/verify_doc_links.ps1` | Final exit 0: 145 Markdown files and 231 internal links |
| `git diff --check` | Exit 0; Git emitted line-ending conversion notices |
| Secret-pattern `rg` scan of apps/crates/docs | Exit 1, no matches for selected private-key/token patterns; this is a limited pattern scan |

Targeted storage regression, Google Drive mock, phase8 mock, metadata, sync, transfer, desktop, pool and testkit suites passed after remediation. The source-only capture build and isolated GUI launch were also exercised on Windows. The capture harness produced screenshots in `screenshots/` from generated fixture content; no real cloud credentials were used.

The first GUI inspection used an isolated `DRIVEQUILT_CONFIG` but inadvertently left `DRIVEQUILT_DB` unset, so its settings view opened the normal default metadata DB path. The window was closed without file operations. Subsequent GUI and capture runs set **both** overrides to `target/audit-ui/`. Controlled renderer samples on a release build before the final memory-provider race fix are in `PERFORMANCE_COMPARISON.md`.

## Outstanding verification

- Fresh live cloud-provider tests, database scale benchmarks, interrupted large-file tests, cross-platform packaging and install/upgrade validation.
- Full desktop interaction/accessibility pass. The current run checked selected empty and populated screens and themes, not every control.

## Stage 11 final release candidate verification

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo test --workspace --quiet` | Exit 0 |
| `cargo nextest run --workspace --status-level fail` | Exit 0: **146 passed, 0 failed, 4 skipped** (`#[ignore]` 1 MiB–1 GiB streaming upload benchmarks executed separately) |
| `cargo doc --workspace --no-deps` | Exit 0 |
| `cargo deny check advisories licenses sources` | Exit 0 (`advisories ok, licenses ok, sources ok`; 3 unmatched license-allowance warnings) |
| `cargo audit` | Exit 0; 758 locked crate dependencies, 7 allowed warnings (`lru 0.16.4` verified unreachable on all targets; 6 unmaintained transitive crates with no fixed upgrade) |
| `cargo build --release --workspace` | Exit 0; CLI **19,250,176 B (18.36 MiB)**, desktop **23,463,424 B (22.38 MiB)** |
| `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/verify_doc_links.ps1` | Exit 0: 145 Markdown files and 231 internal links valid |

The audit remediation stages were committed locally on `main` (see `git log`). No tag, push, publication, Rustyard submission, or live cloud provisioning was performed.

## Post-Stage 11 full wiring & hardening verification

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 (split `pool_member_editor_row` from `pooled_files_panel` in `apps/desktop/src/views/pools.rs`) |
| `cargo nextest run --workspace --build-jobs 1 --status-level fail` | Exit 0: **147 passed, 0 failed, 4 skipped** (includes new `pool_duplicates_and_vault_passphrase_rotation_work_end_to_end`) |
| `cargo doc --workspace --no-deps --jobs 1` | Exit 0 |
| `cargo deny check advisories licenses sources` | Exit 0 (`advisories ok, licenses ok, sources ok`; 3 unmatched license-allowance warnings) |
| `cargo audit` | Exit 0; 758 locked crate dependencies, 7 allowed warnings (`lru 0.16.4` verified unreachable on all targets; 6 unmaintained transitive crates with no fixed upgrade) |
| `cargo build --release --workspace --jobs 1` | Exit 0; CLI **21,044,736 B (20.07 MiB)**, desktop **25,158,656 B (23.99 MiB)** |
| `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/verify_doc_links.ps1` | Exit 0: 145 Markdown files and 229 internal links valid |

Note: running `cargo nextest` concurrently with `cargo deny`/`cargo audit` initially hit Windows paging-file exhaustion (`Os { code: 1455 }`); re-running with `--build-jobs 1` completed cleanly with zero failures.
