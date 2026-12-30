# Phase 5 Execution Plan — Native Desktop UI (`Iced`)

> **Status:** Planned — **DO NOT START until project owner approves Phase 4 completion.**

## Scope & Open-Source Reuse
- **Primary UI stack:** `iced` (`MIT`, GPU-accelerated native Rust UI — zero Electron, zero Node.js, zero JS/WebView).
- **Native file dialogs:** `rfd` (`MIT`).
- **UX reference only (ZERO code copied):** Study `pop-os/cosmic-files` (`GPL-3.0`) for explorer layout, keyboard shortcuts, and transfer notifications.
- **Direct reuse of DriveQuilt engine crates:** `drivequilt_core`, `drivequilt_auth`, `drivequilt_storage`, `drivequilt_metadata`, `drivequilt_search`, `drivequilt_transfer`.

## Ordered Implementation Steps
1. **Create `apps/desktop/`** with `iced` application shell, light/dark themes, and accessible keyboard navigation.
2. **Core Views:**
   - **Dashboard:** Combined storage summary (honestly marking unknown/shared quotas) + provider health status.
   - **Unified File Explorer:** Virtualized directory list backed by `StorageRegistry` + offline fallback from `drivequilt_metadata`.
   - **Global Search:** Live debounced queries backed by `drivequilt_search` (`10.7–23.1 ms` p95 at 1M rows!).
   - **Transfer Manager:** Live queue view bound to `drivequilt_transfer` (`pause`/`resume`/`cancel`/`retry`/`clear`).
   - **Accounts Wizard:** Connect local folders, WebDAV/Alpha Cloud, and Google Drive (system browser PKCE + OS keyring).
3. **Performance Targets to Measure on Real GUI:**
   - Cold startup `< 2 s`
   - Idle RAM `< 80 MB`
   - Smooth 60 FPS scrolling on large directories (virtualized rows)
   - Zero blocking network/SQLite calls on UI thread.

## Explicitly Excluded from Phase 5
- Intelligent storage pooling / Rclone union policies (Phase 6)
- Automated backup & filesystem watcher sync (Phase 7)
- Virtual drive mounting (Phase 11)
