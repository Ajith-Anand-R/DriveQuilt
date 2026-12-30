# Phase 5 Report — Native Desktop UI (`Iced`)

**Project:** DriveQuilt (`One App. All Your Storage.`)
**Version:** `0.1.0-alpha.5`
**Date:** 2026-12-30
**Status:** **Complete (compiled & unit/gate verified)** — awaiting owner approval for Phase 6 (Smart Storage Pooling & Dedup) and push authorization.

---

## 1. Open-Source Reuse & Licensing
- **[`iced 0.14.0`](https://github.com/iced-rs/iced) (`MIT`, `features = ["tokio"]`):** Native GPU-accelerated (`wgpu` + `tiny-skia` fallback) cross-platform Rust desktop UI — zero Electron, zero Node.js, zero bundled WebView.
- **[`rfd 0.18.0`](https://github.com/PolyMeilex/rfd) (`MIT`):** Native OS folder picker dialog for adding local storage folders.
- **UX inspiration only:** `pop-os/cosmic-files` (`GPL-3.0`) — **zero code copied**.
- **Direct reuse of all 6 DriveQuilt engine crates:** `drivequilt_core`, `drivequilt_auth`, `drivequilt_storage`, `drivequilt_metadata`, `drivequilt_search`, `drivequilt_transfer`.

## 2. Delivered Architecture (`apps/desktop/`)
- `src/main.rs` — `iced::application(state::boot, state::update, views::view)` window shell (`1180×740`, centered, dynamic title/theme).
- `src/theme.rs` — Clean Slate/Indigo **Dark** and **Light** palettes with semantic accessible contrast badges (online green, offline/warning amber, danger red).
- `src/format.rs` — Compact binary byte formatting, `YYYY-MM-DD HH:MM` timestamps, virtual-path `parent`/`join` helpers, shortened UUID IDs (+ 2 unit tests).
- `src/backend.rs` — Non-blocking Tokio async bridge invoked solely via `iced::Task::perform` (zero blocking filesystem, network, keyring, or SQLite calls on the UI thread; config CRUD wrapped in `spawn_blocking`).
- `src/state.rs` — Elm-architecture `DriveQuiltApp` state, `NavTab`, `Message`, pure reducers, explicit `PendingDelete` confirmation guard (+ 1 unit test).
- `src/views.rs` — 5 complete screens:
  1. **Storage Dashboard:** Providers count, OS keyring readiness, combined available space (honestly labeled *Incomplete estimate* when any quota is unknown/shared/offline), indexed files + duplicate-size candidate groups, per-provider live health cards, **Index All Providers** button.
  2. **Unified File Explorer:** `/` namespace root + directory browsing with transparent **offline SQLite cache fallback** (`[OFFLINE CACHE]` badge), Up navigation, Create Folder, file metadata inspector, **Queue Copy** / **Queue Safe Move** into the persistent transfer journal, and explicit two-step **Confirm Delete** banner.
  3. **Global Search:** Live queries backed directly by `drivequilt_search` (SQLite FTS5, `ext:`, `account:`, `size:`, `offline:`), pagination (`Previous`/`Next Page`), `[offline]` tags, click-to-open parent directory in Explorer.
  4. **Transfer Manager:** Persistent `transfer_jobs` view with **Run Queue**, **Pause**, **Resume**, **Cancel**, **Retry**, **Clear Finished**, byte progress, retry count, and error context.
  5. **Accounts & Settings:** Add local storage folder (via native `rfd` dialog), add Google Drive account (`drive.file` default restricted scope; explicit opt-in checkbox for `drive`), remove providers (never deletes user files), and Dark/Light theme toggle.

## 3. Verification Results (`stable-x86_64-pc-windows-msvc`, `rustc 1.100.1`)
- `cargo fmt --all -- --check`: **exit `0`** (re-verified before commit)
- `cargo clippy --workspace --all-targets -- -D warnings`: **exit `0`**
- `cargo nextest run --workspace`: **exit `0`** (**46 passed, 0 failed, 0 skipped** in `2.455s`)
  - Includes 3 new desktop unit tests: `byte_formatting_uses_compact_units`, `virtual_path_navigation_helpers`, `theme_toggle_and_delete_confirmation_safety`.
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: **exit `0`**
- `cargo deny check`: **exit `0`** (all `iced` & `rfd` transitive licenses permitted under `deny.toml`)
- `cargo audit`: **exit `0`** (**0 vulnerabilities** across **`631` crate dependencies**; `6` allowed warnings):
  - Existing Linux-only `keyring 4.2.0` → `zbus` unmaintained: `zbus_names 4.3.5` (`RUSTSEC-2026-0371`), `zvariant 5.15.2` (`RUSTSEC-2026-0370`), `zvariant_derive 5.15.1` (`RUSTSEC-2026-0372`).
  - Transitive `iced 0.14.0` advisories (tracked for upstream bump): `paste 1.0.15` (`RUSTSEC-2024-0436`, unmaintained), `ttf-parser 0.25.1` (`RUSTSEC-2026-0192`, unmaintained), `lru 0.16.4` (`RUSTSEC-2026-0253`, unsound via `cosmic-text`).
- `cargo build --release --bin drivequilt-desktop`: **exit `0`**
  - `target\release\drivequilt-desktop.exe`: **`17,327,616` bytes (`16.52 MiB`, stripped, `lto = "thin"`, `opt-level = 3`)** — compared to ~150+ MiB typical Electron bundles.
- **Zero `unsafe` Rust** in DriveQuilt crates (`unsafe_code = "forbid"`).

## 4. Honest Limitations & Manual Verification Pending
- **Visual GUI inspection / interactive idle RAM & startup timing:** Not executed automatically inside this headless CLI verification step — run `target\release\drivequilt-desktop.exe` locally to visually inspect Light/Dark themes, `rfd` folder dialog, and real idle Working Set against the `< 80 MB` / `< 2 s` targets.
- **Google Drive OAuth browser sign-in button:** Account registration (`drive.file` default / `drive` opt-in) is built into Accounts; full interactive browser sign-in currently runs via `drivequilt auth configure` + `drivequilt provider login <id>` and can be wired directly into a desktop button in a quick polish pass.
- **WebDAV/Alpha Cloud form in GUI:** Supported via `drivequilt provider add-webdav` CLI (secure `rpassword` prompt) and browsable/searchable inside the desktop app immediately after adding.
- **Live directory virtualization:** Uses `iced::widget::scrollable`; for 50k+ direct children inside a single flat directory, add windowed list virtualization during Phase 9 optimization.

## 5. Phase 6 Readiness
**READY** — See [PHASE_6_EXECUTION_PLAN.md](PHASE_6_EXECUTION_PLAN.md) (Smart Storage Pooling porting Rclone `MIT` union policies + Spacedrive-style fast duplicate detection + real local disk free-space quota).
