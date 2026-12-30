# DriveQuilt Desktop — Complete UI & UX Redesign Report

**Project:** DriveQuilt (`All your storage. One place.`)
**Version:** `0.1.0-alpha.5`
**Date:** 2026-12-30
**Status:** Complete & Verified (clean `fmt`, `clippy -D warnings`, `test`, `doc`, `deny`, `audit`, and GPU screenshot QA)

---

## 1. Executive Summary

The previous Phase 5 desktop UI (`apps/desktop`) was rejected for resembling a bare developer dashboard: plain text navigation, default Indigo/Purple Iced buttons with poor text contrast, zero iconography, zero visual hierarchy, an empty zeroed dashboard on first launch, no top toolbar, no analytics, and no guided connection flows.

The entire presentation layer has been redesigned from scratch into a cohesive, native, cross-platform Rust desktop application powered by **Iced `0.14.0`** (`MIT`, `wgpu` + `tiny-skia` fallback, zero Electron/Node/WebView). All existing backend crates (`drivequilt_core`, `drivequilt_auth`, `drivequilt_storage`, `drivequilt_metadata`, `drivequilt_search`, `drivequilt_transfer`) were preserved and wired directly to real data.

---

## 2. UI Framework Evaluation

| Criterion | `iced 0.14.0` (Retained) | `iced_aw 0.14` | `gpui` + `gpui-component` | `slint 1.19` |
|---|---|---|---|---|
| **License Compatibility** (`deny.toml`) | `MIT` (approved) | `MIT` | `Apache-2.0` | `GPL-3.0-only` / attribution / commercial (excluded by `deny.toml`) |
| **Custom Styling & Tokens** | Full `container`, `button`, `text_input`, `scrollable`, `checkbox`, `progress_bar`, `rule`, shadows & radii | Adds extra widgets (`date_picker`, `menu_bar`) | Very strong (shadcn-inspired kits) | Strong declarative DSL |
| **Native Vector Icons & Charts** | Built-in `svg` (`resvg`) & GPU `canvas` | Ships icon font (adds weight) | Native SVG & GPU painting | Path/SVG support |
| **Ecosystem & Maturity** | Already integrated; `wgpu` + `tiny-skia`, `tokio`, `window::screenshot` | Compatible with `0.14` | Standalone repo recently spun out (Dec 2026); newer Windows packaging | Mature |
| **Migration Cost & Risk** | **Zero** — preserves Elm architecture & Tokio bridge | Low, but unnecessary for our design system | High — full rewrite & new dependency audit | High — rewrite + licensing conflict |

**Decision:** **Retain `iced 0.14.0` (`MIT`)** and enable `features = ["tokio", "svg", "canvas"]`. The previous UI looked unfinished because it relied on default Iced widget styles, not because of framework limitations. Avoiding `iced_aw` kept visual coherence tighter and avoided adding an extra icon-font dependency.

---

## 3. Before & After Visual Comparison

### Before Redesign
![Previous DriveQuilt Dashboard](screenshots/before/dashboard_before.png)

*Problems observed:* harsh Indigo/Purple active buttons with dark low-contrast text, no logo or icons, zeroed KPI dashboard (`0 Providers`, `0 B`, `Exact reported sum`) with no onboarding, no top toolbar, no search field, and excessive unused space.

### After Redesign — First Launch Experience (`1280×720`)
| Dark Theme | Light Theme |
|---|---|
| ![Onboarding Dark](screenshots/after/onboarding_dark_1280x720.png) | ![Onboarding Light](screenshots/after/onboarding_light_1280x720.png) |

### After Redesign — Storage Overview Dashboard
| Dark (`1280×720`) | Light (`1280×720`) |
|---|---|
| ![Dashboard Dark](screenshots/after/dashboard_dark_1280x720.png) | ![Dashboard Light](screenshots/after/dashboard_light_1280x720.png) |

| Dark (`1920×1080`) | HiDPI `1.5×` Scale |
|---|---|
| ![Dashboard 1920x1080](screenshots/after/dashboard_dark_1920x1080.png) | ![Dashboard HiDPI](screenshots/after/dashboard_dark_hidpi_150.png) |

### After Redesign — Unified File Explorer & Navigation
| List View (Dark) | List View + Details & Preview (Light) |
|---|---|
| ![Explorer List Dark](screenshots/after/explorer_list_dark.png) | ![Explorer List Light](screenshots/after/explorer_list_light.png) |

| Grid View + Details (Dark) | Collapsed Icon Sidebar |
|---|---|
| ![Explorer Grid Dark](screenshots/after/explorer_grid_dark.png) | ![Sidebar Collapsed](screenshots/after/sidebar_collapsed_dark.png) |

### After Redesign — Recent, Search, Transfers, Storage, Analytics & Settings
| Global Search (Dark) | Recent Files (Dark) |
|---|---|
| ![Search Dark](screenshots/after/search_dark.png) | ![Recent Dark](screenshots/after/recent_dark.png) |

| Transfer Manager (Dark) | Transfer Manager (Light) |
|---|---|
| ![Transfers Dark](screenshots/after/transfers_dark.png) | ![Transfers Light](screenshots/after/transfers_light.png) |

| Connected Storage (Dark) | WebDAV Guided Modal (Dark) |
|---|---|
| ![Storage Dark](screenshots/after/storage_dark.png) | ![Connect Modal Dark](screenshots/after/connect_modal_dark.png) |

| Storage Analytics (Dark) | Storage Analytics (Light) |
|---|---|
| ![Analytics Dark](screenshots/after/analytics_dark.png) | ![Analytics Light](screenshots/after/analytics_light.png) |

| Settings (Dark) | Settings (Light) |
|---|---|
| ![Settings Dark](screenshots/after/settings_dark.png) | ![Settings Light](screenshots/after/settings_light.png) |

---

## 4. Visual Audit Fixes Applied During Inspection

Inspecting real `wgpu` screenshots caught and resolved the following concrete defects:
1. **Double borders in search inputs** — Added `theme::borderless_input` for embedded inputs inside rounded pill containers (top toolbar and Global Search).
2. **Identical series colors in multi-provider charts** — Added `theme::chart_series_color` cycling 6 distinct accessible colors so multiple `local_fs` providers remain visually distinct in the segmented utilization bar and analytics provider bars.
3. **Windows `\\?\` verbatim path prefix** — Added `format::display_location` so displayed paths show `C:\Users\...` cleanly without altering underlying paths.
4. **Explorer column header alignment & wrapping** — Added a `32 px` icon-column offset to the `Name` header, tightened widths when the Details panel is open, and disabled row wrapping (`Wrapping::None`) so rows never collide vertically.
5. **Onboarding vertical density** — Tightened spacing so all 4 provider cards and the honestly labeled upcoming-integrations strip appear above the fold at `1280×720`.
6. **Dashboard `Storage Utilization` height regression** — Caught a layout regression where `.height(Length::Fill)` inside a `scrollable` column collapsed the card height; removed it and verified restoration across both themes and `1920×1080`.
7. **Pluralization & fractional FTS5 timing** — Fixed `"1 files"` → `"1 file"` via `format::plural` and formatted footer search timing to 1 decimal place (`0.6 ms`) matching the result badge.

---

## 5. New Presentation Architecture (`apps/desktop/src/`)

- `theme.rs` — Centralized design tokens (`Dark`, `Light`, `System`): neutral surface ladder (`#0D1013`–`#222933` dark, `#F5F7F9`–`#FFFFFF` light), Teal/Emerald primary accent (`#14B8A6` dark / `#0D9488` light), semantic colors, spacing (`4 px` grid), radii, typography scale, icon sizes, shadows, and custom style builders for every widget.
- `icons.rs` — 65+ cached Lucide-compatible inline geometric SVG icons (`ISC` style) + custom DriveQuilt quilt-mark logo. **Zero emojis** used as production UI icons.
- `charts.rs` — Native `iced::widget::canvas` `SegmentedBar`, `DonutChart`, and `mini_capacity_bar`.
- `components.rs` — Reusable styled cards, badges, avatars, icon buttons, tooltips, empty states, static skeleton loaders (0% idle CPU), dividers, callouts, modal overlays, and kv rows.
- `format.rs` — Byte formatting, speed (`MiB/s`), ETA, relative time, breadcrumbs, slugify, safe text-preview check, path display cleanup, and pluralization (+ 3 unit tests).
- `backend.rs` — Non-blocking Tokio bridge for dashboard snapshots, recent files, SQLite analytics (provider/category/extension/duplicate-size/index-runs), bounded `16 KiB` local text previews, live `TransferEngine` progress streaming (`JobEventCallback`), WebDAV/Alpha Cloud connection + keyring save + health test, Google Drive BYO OAuth client save + PKCE loopback browser sign-in, native `rfd` upload/download/folder pickers, and WAL checkpointing.
- `state.rs` — Elm-architecture state, navigation tabs, `ExplorerViewMode`, sorting, multi-select, scroll virtualization offset, toast queue (auto-dismiss one-shot timer, no idle polling), notification history, confirmation dialogs, keyboard shortcuts (`Ctrl+K`/`Ctrl+F`, `Ctrl+B`, `Ctrl+R`, `Ctrl+A`, `Ctrl+1..7`, `Ctrl+,`, `Delete`, `Esc`), OS file-drop upload handler, and non-secret `ui_prefs.toml` persistence.
- `views/` — 9 modular screens (`mod.rs` shell + `onboarding.rs`, `dashboard.rs`, `explorer.rs`, `recent.rs`, `search.rs`, `transfers.rs`, `storage.rs`, `analytics.rs`, `settings.rs`).
- `capture.rs` — Opt-in `--features ui-capture` GPU screenshot harness (excluded from default production builds).

---

## 6. Performance Measurements

**Environment:** Windows, `rustc 1.100.1`, release profile (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), isolated demo dataset (2 local providers, 20 entries, 15 files, 7.60 MiB indexed).

| Metric | Baseline (Before) | Redesigned (`wgpu` GPU) | Redesigned (`ICED_BACKEND=tiny-skia`) |
|---|---|---|---|
| **Binary size** | `17,327,616 B` (`16.52 MiB`) | `20,180,992 B` (`19.25 MiB`) | same binary |
| **Warm startup (first window)** | `177 ms` | `200 ms` | **`43 ms`** |
| **Cold startup (first run post-link)** | — | `1,735 ms` *(includes Defender scan)* | — |
| **Idle Working Set** | `205.41 MiB` | `170.13 MiB` | **`33.61 MiB`** |
| **Idle Private Bytes** | `207.01 MiB` | `248.88 MiB` | **`15.05 MiB`** |
| **Idle CPU usage** | `0%` | **`0%`** | — |
| **FTS5 Search (20 entries)** | — | **`0.6 ms`** | — |

**Key takeaway:** The `tiny-skia` software backend proves DriveQuilt's own application state, icons, canvas charts, and SQLite layer consume only **`~15 MiB` private / `33.6 MiB` working set**. The bulk of the `wgpu` memory footprint (`~170–248 MiB`) comes from the Windows DX12/Vulkan GPU driver swapchain and shader caches.

---

## 7. Quality & Verification Gates

- `cargo fmt --all` — **exit `0`**
- `cargo clippy --workspace --all-targets -- -D warnings` — **exit `0`** (zero warnings)
- `cargo test --workspace` — **exit `0`** (**48 passed, 0 failed, 0 ignored**)
  - Includes desktop unit tests for byte/speed/ETA/slug/category/plural formatting, theme toggle, delete confirmation safety, and directory-first sorting.
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` — **exit `0`**
- `cargo deny check` — **exit `0`** (`advisories ok, bans ok, licenses ok, sources ok`)
- `cargo audit` — **exit `0`** (**0 vulnerabilities** across **675 crate dependencies**; 7 allowed unmaintained/upstream warnings: `paste`, `ttf-parser`, `rustybuzz` via `usvg`/`iced`, `lru` via `cosmic-text`, and Linux-only `zbus_names`/`zvariant`/`zvariant_derive` via `keyring`).
- Zero `unsafe` Rust (`unsafe_code = "forbid"`).

---

## 8. Honest Remaining Limitations & Follow-Ups

1. **Running executable lock:** During final clean production build (`cargo build --release -p drivequilt_desktop`), an existing `drivequilt-desktop.exe` instance launched from Windows Explorer (PID `22016`) held a file lock on `target\release\drivequilt-desktop.exe`. The clean release artifact compiled cleanly to `target\release\build\drivequilt_desktop\3021469c43da9332\out\drivequilt_desktop.exe` (`20,180,992 B`). Close the open window and re-run `cargo build --release -p drivequilt_desktop` to replace the top-level exe path.
2. **Local disk free-space quota:** `LocalFsProvider` currently reports `QuotaStatus::Unknown`, so local folders honestly display `"Quota unknown"` and `"Incomplete estimate"` until Phase 6 storage pooling adds native OS volume free-space reporting.
3. **Inline preview scope:** Bounded UTF-8 text preview (`16 KiB`) works for local storage text/code/config files; cloud/image thumbnail previews are planned for a later phase.
4. **Live transfer speed testing:** Real speed & ETA math is wired through `TransferEngine`'s `JobEventCallback` channel; testing against large multi-hundred-MB transfers over real Google Drive / WebDAV links should be performed manually with live credentials.
5. **Upcoming providers:** OneDrive, Dropbox, S3-Compatible, SFTP, and SMB are honestly marked as `"Planned — Phase 7+"` on the onboarding screen and are not selectable.
6. **Memory optimization option:** Evaluating `ICED_BACKEND=tiny-skia` as a low-memory mode (33.6 MiB WS vs 170 MiB WS on `wgpu`) is worth exposing as a Settings option on laptops/low-RAM systems.
