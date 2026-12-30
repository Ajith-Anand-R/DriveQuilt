# Information Architecture

## Primary Navigation Shell
- **Left Sidebar (Collapsible):**
  - Dashboard (Home)
  - All Files (Unified Explorer)
    - Connected Accounts (`/accounts/*`)
    - Storage Pools (`/pools/*`, Phase 6)
    - Protected Folders (`/protected/*`, Phase 6)
  - Global Search
  - Transfers (Active / Queued / Completed / Failed badge count)
  - Storage Analytics & Duplicates
  - Backups & Sync (Phase 7)
  - Bottom utility group: Accounts & Providers, Settings
- **Top Command Bar:** Back/Forward/Up, breadcrumb path bar, quick global search trigger (`Ctrl+K` / `Cmd+K`), active mode badge (`Namespace` / `Pool` / `Protected`), view toggle (List / Grid).
- **Main Content Area:** Virtualized table/list or responsive grid + optional right Inspector pane (physical provider residency, checksums, replica health, preview).
- **Status Footer:** Online/offline summary, active transfer throughput, background indexing indicator.
