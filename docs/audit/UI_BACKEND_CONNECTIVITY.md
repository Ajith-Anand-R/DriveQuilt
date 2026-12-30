# Desktop UI to backend connectivity

The desktop uses `state::Message` -> `state::update` -> `iced::Task` -> `backend` (`apps/desktop/src/state.rs`, `backend.rs`). This trace is from source inspection and targeted reducer/backend tests, not an interactive click-through of every control.

| User control | Backend and persistence path | Status |
| --- | --- | --- |
| Add local, Google Drive, WebDAV / Alpha Cloud | Connection modal -> `add_local_provider`, `add_gdrive_account`, `add_webdav_provider` -> secret-free config and keyring where needed | Wired; live cloud sign-in unverified |
| Explorer create, upload, download, delete | Message handlers -> `create_virtual_dir`, `enqueue_upload`, `enqueue_download`, `delete_virtual_entries` -> provider / journal | Wired; deletion reports partial failure after remediation |
| File text preview | `preview_file_content` -> local provider guarded read stream | Wired; containment regression test added |
| Search and indexing | `RunSearch`, `index_all_providers` -> FTS5 / metadata DB | Wired; large UI list and offline flows unverified interactively |
| Transfer controls | `control_transfer`, `clear_finished_transfers`, run queue task -> transfer DB/scheduler | Wired; journal failure propagation still needs release verification |
| Settings theme/preferences | `save_ui_prefs` -> `ui_prefs.toml` | Wired; save errors now visible after remediation |
| Analytics | `load_analytics` -> SQLite aggregates | Wired to index; figures depend on fresh index and provider quotas |
| Pooling, sync, vault, stream controls | No corresponding engine dependencies in desktop manifest | Unavailable in desktop |

An isolated release-GUI first-launch run reached onboarding, dashboard, settings, transfers and explorer; the theme toggle switched dark to light. The current screenshot harness captured both themes and fixture-populated screens at 1280×720 and a 1920×1080 dashboard (`target/audit-ui/screenshots/`). The previous `docs/design/UI_REDESIGN_REPORT.md` contains screenshots from before this remediation. Screenshots establish rendering, not full interaction correctness.
