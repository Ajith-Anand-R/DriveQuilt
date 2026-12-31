//! Elm-architecture application state, navigation, modals, shortcuts, and pure reducers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use drivequilt_metadata::{TransferJobRecord, TransferJobState, TransferOpKind};
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::{operation, scrollable};
use iced::{Task, window};

use crate::backend::{
    self, AnalyticsSnapshot, DashboardSnapshot, ExplorerEntry, ExplorerListing, FilePreview,
    RecentFileEntry, SearchOutcome, TransferStreamEvent, UiPreferences,
};
use crate::format::{basename, is_previewable_text, now_epoch_ms, slugify_id};
use crate::local_devices::{
    LocalDevicesSnapshot, join_explorer_path, normalize_os_path, parent_explorer_path,
};
use crate::theme::{TOAST_AUTO_DISMISS_MS, ThemeMode};

/// State scoped to a reviewed copy-placement workflow.
#[derive(Default)]
pub(crate) struct CopyManagerState {
    pub(crate) open: bool,
    pub(crate) target_input: String,
    pub(crate) preview: Option<Box<drivequilt_transfer::CopyPlacementPreview>>,
    pub(crate) request: u64,
    pub(crate) loading: bool,
    pub(crate) queuing: bool,
}

/// State scoped to verified duplicate management and upload duplicate warnings.
#[derive(Default)]
pub(crate) struct DuplicatesState {
    /// Loaded verified duplicate summary.
    pub(crate) summary: Option<drivequilt_metadata::VerifiedDuplicateSummary>,
    /// Whether verified duplicate groups are loading.
    pub(crate) loading: bool,
    /// Whether a protection or safe-removal action is executing.
    pub(crate) busy: bool,
    /// Upload paused pending user choice after duplicate match.
    pub(crate) pending_upload_warning: Option<PendingUploadWarning>,
}

/// Pending local upload paused because an identical verified copy already exists.
#[derive(Debug, Clone)]
pub(crate) struct PendingUploadWarning {
    /// Local OS source path selected for upload.
    pub(crate) local_path: PathBuf,
    /// Intended virtual destination path.
    pub(crate) dst_virtual_path: String,
    /// Verified index matches discovered by streaming BLAKE3 check.
    pub(crate) check: drivequilt_transfer::UploadDuplicateCheck,
}

/// Primary navigation sections inside the collapsible sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NavTab {
    /// Storage overview (or First Launch Onboarding when no providers are connected).
    #[default]
    Home,
    /// Unified virtual file explorer across online & offline providers.
    Files,
    /// Recently modified indexed files across all providers.
    Recent,
    /// Global `SQLite` FTS5 search with structured filter chips.
    Search,
    /// Verified BLAKE3 duplicate groups, backup protection, and safe copy removal.
    Duplicates,
    /// Durable transfer queue manager with live streaming speed & ETA.
    Transfers,
    /// Connected storage accounts and guided connection workflows.
    Storage,
    /// Intelligent storage pools across multiple accounts.
    Pools,
    /// Backup and bidirectional synchronization jobs.
    Sync,
    /// Dedicated `DriveQuilt Protection` launch-mode dashboard.
    Protection,
    /// Client-side encrypted vault management.
    Vault,
    /// Storage analytics, provider/category distribution, and index history.
    Analytics,
    /// `QuiltFetch` built-in multi-connection download manager.
    Downloads,
    /// Full-page native Recycle Bin browser & recovery screen.
    RecycleBin,
    /// Appearance, defaults, database maintenance, shortcuts, and about.
    Settings,
}

/// Explorer layout mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ExplorerViewMode {
    /// Ultra-dense single-line desktop list (28 px rows).
    Compact,
    /// Comfortable tabular list with sortable columns (36 px rows).
    #[default]
    List,
    /// Spacious visual tile/thumbnail grid.
    Grid,
}

/// Collapsible navigation sidebar section groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarGroup {
    Favorites,
    LocalDrives,
    CloudAccounts,
    Network,
}

/// Inline filter chips for Recent Files on the Explorer Home screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HomeRecentFilter {
    #[default]
    All,
    Last24h,
    Last7d,
    Last30d,
    Under1Mb,
    Mid1To100Mb,
    Over100Mb,
}

/// Sortable column in the File Explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SortColumn {
    /// Alphabetical filename.
    #[default]
    Name,
    /// File size in bytes.
    Size,
    /// Last modification timestamp.
    Modified,
    /// Entry type / extension.
    Type,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SortDir {
    /// Ascending order.
    #[default]
    Asc,
    /// Descending order.
    Desc,
}

/// Filter pill active inside the Transfer Manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TransferFilter {
    /// All jobs.
    #[default]
    All,
    /// Queued, running, verifying, or paused jobs.
    Active,
    /// Completed jobs.
    Completed,
    /// Failed or cancelled jobs.
    Failed,
}

/// Guided provider connection modal flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConnectProviderKind {
    /// Local filesystem directory.
    Local,
    /// Google Drive (BYO Desktop OAuth).
    GoogleDrive,
    /// Alpha Cloud `WebDAV` server.
    AlphaCloud,
    /// Generic `WebDAV` server.
    WebDav,
    /// Any of 70+ cloud backends via supervised loopback `rclone` RC.
    Rclone,
}

/// Confirmation dialog payload preventing accidental destructive operations.
#[derive(Debug, Clone)]
pub(crate) enum ConfirmDialog {
    /// Permanently delete selected file(s) or empty directory(s).
    DeleteEntries(Vec<ExplorerEntry>),
    /// Disconnect a configured provider (never deletes user files).
    RemoveProvider {
        /// Provider slug ID.
        id: String,
        /// Human-readable display name.
        name: String,
    },
    /// Safely remove one redundant verified copy after live verification.
    RemoveRedundantCopy {
        /// SQLite entry row ID.
        entry_id: i64,
        /// Virtual display path.
        path: String,
        /// Logical file size in bytes.
        size_bytes: u64,
    },
    /// Permanently delete a single item from the Recycle Bin.
    DeleteRecycleItem(drivequilt_native_ops::RecycleItem),
    /// Permanently empty all items from the Recycle Bin for a drive.
    EmptyRecycleBin {
        /// Drive root label (e.g. `C:\`).
        drive_label: String,
        /// Number of items that will be deleted.
        item_count: usize,
    },
}

/// Severity of toast notifications and notification center entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeSeverity {
    /// Informational message.
    Info,
    /// Completed action.
    Success,
    /// Warning / caution.
    Warning,
    /// Failure / error.
    Error,
}

/// Transient toast notification.
#[derive(Debug, Clone)]
pub(crate) struct ToastItem {
    /// Unique monotonic ID.
    pub(crate) id: u64,
    /// Severity tint.
    pub(crate) severity: NoticeSeverity,
    /// Short body text.
    pub(crate) message: String,
}

/// Persistent notification entry inside the bell popover.
#[derive(Debug, Clone)]
pub(crate) struct NotificationItem {
    /// Severity tint.
    pub(crate) severity: NoticeSeverity,
    /// Body text.
    pub(crate) message: String,
    /// Epoch ms when emitted.
    pub(crate) timestamp_ms: i64,
    /// Whether user has opened the popover since it arrived.
    pub(crate) read: bool,
}

/// Live throughput statistics calculated strictly from real progress callbacks.
#[derive(Debug, Clone)]
pub(crate) struct TransferLiveStat {
    /// Instantaneous smoothed speed in bytes/sec.
    pub(crate) speed_bps: f64,
    /// Estimated remaining seconds if `total_bytes` is known and speed > 0.
    pub(crate) eta_secs: Option<u64>,
    /// Last sampled byte count.
    pub(crate) last_bytes: u64,
    /// Last sample instant.
    pub(crate) last_at: Instant,
}

/// Root state for the redesigned `DriveQuilt` native `Iced` desktop application.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct DriveQuiltApp {
    // Shell & theme state
    /// Active navigation section.
    pub(crate) active_tab: NavTab,
    /// Theme preference (`Dark`, `Light`, `System`).
    pub(crate) theme_mode: ThemeMode,
    /// Current OS dark preference (updated via `system::theme_changes`).
    pub(crate) system_dark: bool,
    /// Whether left sidebar is collapsed to icon rail.
    pub(crate) sidebar_collapsed: bool,
    /// Smoothly animated sidebar expansion factor (`0.0` = collapsed, `1.0` = expanded).
    pub(crate) sidebar_anim: f32,
    /// Whether an event-driven UI transition animation is currently running.
    pub(crate) anim_active: bool,
    /// Last animation frame instant for frame-rate-independent easing.
    pub(crate) anim_last_tick: Option<Instant>,
    /// Whether background async work is running.
    pub(crate) busy: bool,
    /// Whether transfer worker stream is currently running.
    pub(crate) transfers_running: bool,
    /// Subtle footer status message.
    pub(crate) status_message: String,
    /// Whether footer status reflects an error.
    pub(crate) status_is_error: bool,
    /// Whether user explicitly dismissed onboarding to inspect Home anyway.
    pub(crate) onboarding_dismissed: bool,
    /// Current window width in logical pixels (for responsive grid columns / layout).
    pub(crate) window_width: f32,
    /// Current window height in logical pixels (for Explorer virtualization window).
    pub(crate) window_height: f32,
    /// Currently pressed keyboard modifiers.
    pub(crate) modifiers: Modifiers,

    // Top bar universal search & notifications
    /// Quick universal search text inside top toolbar.
    pub(crate) quick_search: String,
    /// Notifications popover open state.
    pub(crate) notifications_open: bool,
    /// Notification history list (newest first).
    pub(crate) notifications: Vec<NotificationItem>,
    /// Active transient toasts.
    pub(crate) toasts: Vec<ToastItem>,
    /// Next toast ID counter.
    next_toast_id: u64,

    // Dashboard & global snapshot
    /// Last loaded dashboard snapshot.
    pub(crate) dashboard: Option<DashboardSnapshot>,
    /// Whether dashboard is currently loading for first time.
    pub(crate) dashboard_loading: bool,
    /// Default indexing mode (`false` = shallow, `true` = content).
    pub(crate) index_content_mode: bool,

    // Recent files
    /// Loaded recent files list.
    pub(crate) recent_files: Vec<RecentFileEntry>,
    /// Whether recent files view is loading.
    pub(crate) recent_loading: bool,

    // Analytics
    /// Loaded analytics snapshot.
    pub(crate) analytics: Option<AnalyticsSnapshot>,
    /// Whether analytics view is loading.
    pub(crate) analytics_loading: bool,

    // Verified duplicate groups & upload warning
    /// State for the Duplicates smart view and upload duplicate warnings.
    pub(crate) duplicates: DuplicatesState,

    // Explorer state
    /// Current virtual directory path.
    pub(crate) current_path: String,
    /// Back history stack.
    pub(crate) nav_back: Vec<String>,
    /// Forward history stack.
    pub(crate) nav_forward: Vec<String>,
    /// Current directory entries (sorted cleanly on load/sort change).
    pub(crate) explorer_entries: Vec<ExplorerEntry>,
    /// Whether explorer directory is currently loading (shows skeleton state).
    pub(crate) explorer_loading: bool,
    /// True if explorer listing came from offline `SQLite` cache.
    pub(crate) explorer_offline: bool,
    /// List vs Grid view toggle.
    pub(crate) explorer_view_mode: ExplorerViewMode,
    /// Sort column.
    pub(crate) sort_col: SortColumn,
    /// Sort direction.
    pub(crate) sort_dir: SortDir,
    /// Whether right-hand file details panel is visible.
    pub(crate) details_panel_open: bool,
    /// Multi-selected virtual paths.
    pub(crate) selected_paths: BTreeSet<String>,
    /// Primary focused/active entry shown in Details panel.
    pub(crate) active_entry: Option<ExplorerEntry>,
    /// Last scroll offset in pixels (for virtualized rendering window).
    pub(crate) explorer_scroll_y: f32,
    /// Inline bounded text preview state.
    pub(crate) file_preview: Option<FilePreview>,
    /// Preview loading flag.
    pub(crate) preview_loading: bool,
    /// Cached per-file content identity and physical copy locations.
    pub(crate) file_copies: Option<drivequilt_metadata::FileCopies>,
    /// Current file-intelligence request generation (rejects stale async replies).
    pub(crate) copies_request_id: u64,
    /// Cached lookup or explicit content verification is in progress.
    pub(crate) copies_loading: bool,
    /// Cancel handle for the single explicitly requested verification worker.
    pub(crate) verification_cancel: Option<tokio_util::sync::CancellationToken>,
    /// Reviewed non-destructive copy placement inspector state.
    pub(crate) copy_manager: CopyManagerState,
    /// New folder name input & inline bar open flag.
    pub(crate) new_folder_open: bool,
    /// New folder name input value.
    pub(crate) new_dir_name: String,
    /// Destination virtual path input for copy/move in details panel.
    pub(crate) transfer_dst_input: String,
    /// Entry context menu state (open when `Some`).
    pub(crate) context_menu_entry: Option<ExplorerEntry>,

    // Search state
    /// Current search query input.
    pub(crate) search_query: String,
    /// Last search outcome from `drivequilt_search`.
    pub(crate) search_outcome: Option<SearchOutcome>,
    /// Pagination offset for search results.
    pub(crate) search_offset: usize,
    /// Search loading flag.
    pub(crate) search_loading: bool,

    // Transfer queue state
    /// Current rows from `transfer_jobs`.
    pub(crate) transfers: Vec<TransferJobRecord>,
    /// Active filter pill on Transfers screen.
    pub(crate) transfer_filter: TransferFilter,
    /// Real live speed & ETA map keyed by job ID.
    pub(crate) transfer_live: BTreeMap<String, TransferLiveStat>,

    // Overlays & modals
    /// Guided provider connection modal (`None` when closed).
    pub(crate) connect_modal: Option<ConnectProviderKind>,
    /// Confirmation modal (`None` when closed).
    pub(crate) confirm_dialog: Option<ConfirmDialog>,
    /// Testing connection indicator (provider ID currently probing).
    pub(crate) testing_provider_id: Option<String>,

    // Guided connection form inputs
    /// Local provider ID slug input.
    pub(crate) add_local_id: String,
    /// Local provider display name input.
    pub(crate) add_local_name: String,
    /// Local provider path input.
    pub(crate) add_local_path: String,
    /// Google Drive provider ID slug input.
    pub(crate) add_gdrive_id: String,
    /// Google Drive display name input.
    pub(crate) add_gdrive_name: String,
    /// Google Drive full access opt-in (`drive` vs default `drive.file`).
    pub(crate) add_gdrive_full: bool,
    /// BYO Google Desktop OAuth client ID input (saved straight to OS keyring).
    pub(crate) oauth_client_id: String,
    /// BYO Google Desktop OAuth client secret input (optional, saved straight to OS keyring).
    pub(crate) oauth_client_secret: String,
    /// `WebDAV` / Alpha Cloud slug ID input.
    pub(crate) add_dav_id: String,
    /// `WebDAV` / Alpha Cloud display name input.
    pub(crate) add_dav_name: String,
    /// `WebDAV` / Alpha Cloud endpoint URL input.
    pub(crate) add_dav_endpoint: String,
    /// `WebDAV` / Alpha Cloud remote root input.
    pub(crate) add_dav_root: String,
    /// `WebDAV` / Alpha Cloud username input.
    pub(crate) add_dav_username: String,
    /// `WebDAV` / Alpha Cloud password input (cleared immediately on submit; never persisted in TOML).
    pub(crate) add_dav_password: String,
    /// Allow plaintext HTTP checkbox (off by default).
    pub(crate) add_dav_allow_http: bool,
    /// Test connection before saving checkbox (on by default).
    pub(crate) add_dav_test_first: bool,

    // Storage Pools state
    /// Loaded storage pools.
    pub(crate) pools: Vec<crate::pool_backend::PoolView>,
    /// Currently selected pool ID for browsing pooled files.
    pub(crate) selected_pool_id: Option<String>,
    /// Merged pooled file entries for `selected_pool_id`.
    pub(crate) pooled_files: Vec<crate::pool_backend::PooledFileView>,
    /// Create pool modal open flag.
    pub(crate) create_pool_modal: bool,
    /// New pool slug ID input.
    pub(crate) new_pool_id: String,
    /// New pool display name input.
    pub(crate) new_pool_name: String,
    /// New pool placement policy.
    pub(crate) new_pool_policy: String,
    /// New pool reserved capacity in MiB.
    pub(crate) new_pool_reserve_mib: String,
    /// New pool member priority weight.
    pub(crate) new_pool_priority: String,
    /// Selected member provider IDs for the new pool.
    pub(crate) new_pool_members: BTreeSet<String>,
    /// Current subdirectory browsed inside the selected pool.
    pub(crate) pool_current_path: String,
    /// Inline member account ID input for adding/updating a pool member.
    pub(crate) pool_edit_account: String,
    /// Inline member priority input for adding/updating a pool member.
    pub(crate) pool_edit_priority: String,
    /// Inline member reserve (MiB) input for adding/updating a pool member.
    pub(crate) pool_edit_reserve_mib: String,
    /// Last read-only 3-stage BLAKE3 duplicate scan report.
    pub(crate) duplicate_report: Option<drivequilt_pool::DuplicateReport>,

    // Sync & Backup state
    /// Loaded sync and backup pairs.
    pub(crate) sync_pairs: Vec<crate::sync_backend::SyncPairView>,
    /// Last dry-run preview action lines keyed by pair ID.
    pub(crate) sync_previews: BTreeMap<String, Vec<String>>,
    /// Active cancellation token while a sync job is executing.
    pub(crate) sync_cancel: Option<tokio_util::sync::CancellationToken>,
    /// Create sync modal open flag.
    pub(crate) create_sync_modal: bool,
    /// New sync pair slug ID input.
    pub(crate) new_sync_id: String,
    /// New sync pair display name input.
    pub(crate) new_sync_name: String,
    /// New sync pair local root path input.
    pub(crate) new_sync_local_root: String,
    /// New sync pair remote provider ID input.
    pub(crate) new_sync_remote_account: String,
    /// New sync pair remote subfolder input.
    pub(crate) new_sync_remote_root: String,
    /// New sync pair ignore patterns CSV input.
    pub(crate) new_sync_ignore: String,
    /// New sync deletion policy (`preserve` default).
    pub(crate) new_sync_delete_policy: String,
    /// New sync deletion guard percentage.
    pub(crate) new_sync_guard_pct: String,
    /// Bidirectional toggle (default false = one-way backup).
    pub(crate) new_sync_bidirectional: bool,
    /// Detected `rclone` engine status label.
    pub(crate) rclone_status_label: String,
    /// Backup schedule modal target pair ID (`Some` when open).
    pub(crate) schedule_modal_pair: Option<String>,
    /// Schedule interval input (seconds).
    pub(crate) sched_interval_secs: String,
    /// Schedule watch-on-change toggle.
    pub(crate) sched_watch_enabled: bool,
    /// Schedule use-rclone engine toggle.
    pub(crate) sched_use_rclone: bool,
    /// Schedule retention keep-versions input.
    pub(crate) sched_keep_versions: String,
    /// Schedule retention max age (days) input.
    pub(crate) sched_max_age_days: String,
    /// Schedule post-backup verify toggle.
    pub(crate) sched_verify_after: bool,
    /// Restore modal target snapshot ID (`Some` when open).
    pub(crate) restore_modal_snapshot: Option<String>,
    /// Restore destination folder input.
    pub(crate) restore_target_dir: String,
    /// Restore optional subtree/file filter input.
    pub(crate) restore_path_filter: String,
    /// Restore conflict mode (`rename`, `skip`, or `overwrite`).
    pub(crate) restore_conflict_mode: String,
    /// Whether to follow `RustyFiles` `look.json` live appearance updates.
    pub(crate) follow_host_look: bool,
    /// Last applied `look.json` sequence number.
    pub(crate) look_last_seq: u64,
    /// Last observed `backup_service` change sequence number.
    pub(crate) backup_svc_last_seq: u64,
    /// Keep running in the system tray when closing the window.
    pub(crate) close_to_tray: bool,
    /// Discovered `rclone` backend catalogue for graphical onboarding.
    pub(crate) rclone_catalog: Option<crate::rclone_backend::RcloneBackendCatalog>,
    /// Last `rclone` discovery error message if missing/invalid.
    pub(crate) rclone_catalog_error: Option<String>,
    /// Search filter inside the `rclone` onboarding modal.
    pub(crate) rclone_filter: String,
    /// New `rclone` provider slug ID.
    pub(crate) add_rclone_id: String,
    /// New `rclone` provider display name.
    pub(crate) add_rclone_name: String,
    /// Selected `rclone` backend name (e.g., `mega`, `pcloud`, `s3`).
    pub(crate) add_rclone_backend: String,
    /// Remote root prefix.
    pub(crate) add_rclone_root: String,
    /// Non-secret backend options (`key=value` lines).
    pub(crate) add_rclone_options: String,
    /// Optional secret option key name (stored in OS keyring).
    pub(crate) add_rclone_secret_key: String,
    /// Optional secret option value (cleared on submit).
    pub(crate) add_rclone_secret_val: String,
    /// Obscure password fields inside `rclone` memory.
    pub(crate) add_rclone_obscure: bool,
    /// Target `rclone` provider ID when updating credentials via the Reconnect modal.
    pub(crate) rclone_reconnect_target: Option<String>,
    /// 60-second Quick Protect wizard source folder.
    pub(crate) quick_backup_folder: String,
    /// 60-second Quick Protect wizard destination provider slug.
    pub(crate) quick_backup_dest: String,
    /// 60-second Quick Protect wizard interval in seconds.
    pub(crate) quick_backup_interval_secs: u64,

    // Encryption Vault state
    /// Vault directory path input.
    pub(crate) vault_dir_input: String,
    /// Passphrase or recovery key input (cleared immediately on submit).
    pub(crate) vault_secret_input: String,
    /// Current passphrase input for passphrase rotation.
    pub(crate) vault_old_passphrase: String,
    /// New passphrase input for passphrase rotation.
    pub(crate) vault_new_passphrase: String,
    /// Target provider ID for uploading encrypted `.dqenc` files.
    pub(crate) vault_upload_provider: String,
    /// Unlock using offline recovery key toggle.
    pub(crate) vault_use_recovery: bool,
    /// In-memory unlocked vault handle (zeroized when dropped/locked).
    pub(crate) vault_handle: Option<std::sync::Arc<drivequilt_crypto::CryptoVault>>,
    /// Non-secret status & file list of the unlocked vault.
    pub(crate) vault_status: Option<crate::vault_backend::VaultStatusView>,
    /// One-time offline recovery key displayed immediately after vault creation.
    pub(crate) vault_recovery_once: Option<String>,

    // Explorer rename & Media Streaming state
    /// Inline rename input in Explorer details panel.
    pub(crate) rename_input: String,
    /// Active loopback-only media streaming session (stopped on Cancel/Close).
    pub(crate) active_stream: Option<backend::ActiveStream>,
    /// Interactive bulk rename modal state.
    pub(crate) bulk_rename: crate::views::bulk_rename::BulkRenameState,
    /// Last completed bulk rename pairs for one-click undo.
    pub(crate) last_rename_undo: Option<Vec<drivequilt_native_ops::RenameUndoPair>>,
    /// Typo-tolerant filename matching toggle (Glint edit budget).
    pub(crate) search_typo_tolerant: bool,
    /// Pure-Rust content search toggle (replaces external `rg`).
    pub(crate) search_content_mode: bool,
    /// Content search matches returned by `drivequilt_search::search_content`.
    pub(crate) content_search_hits: Vec<drivequilt_search::ContentMatch>,
    /// Latest native disk analysis & treemap snapshot.
    pub(crate) native_analysis: Option<crate::native_backend::NativeAnalysisResult>,
    /// Native disk analysis loading flag.
    pub(crate) native_analysis_loading: bool,
    /// Archive Browser modal state (`rf-archive`).
    pub(crate) archive_browser: crate::views::archive_browser::ArchiveBrowserState,
    /// Native full-page Recycle Bin state (`rf-win-ops::recycle`).
    pub(crate) recycle_bin: crate::views::recycle_bin::RecycleBinState,
    /// `QuiltFetch` built-in multi-connection download manager state.
    pub(crate) downloads: crate::views::downloads::DownloadsState,
    /// Active cancellation handles for in-flight `QuiltFetch` downloads.
    download_controls: BTreeMap<u64, crate::downloads_backend::DownloadControl>,
    /// Bounded MRU folder visit history (`drivequilt_native_index::FolderHistory`).
    pub(crate) folder_history: drivequilt_native_index::FolderHistory,
    /// Last seen Spacedrive `FsWatcher` refresh sequence counter.
    pub(crate) watcher_last_seq: u64,
    /// Pinned favorite virtual paths persisted in `ui_prefs.toml`.
    pub(crate) favorites: Vec<String>,
    /// Explorer in-app clipboard `(items, is_cut)` backed by the transfer queue.
    pub(crate) clipboard: Option<(Vec<String>, bool)>,
    /// Lightweight tabbed browsing state inside Explorer `(path, back, forward)`.
    pub(crate) explorer_tabs: Vec<ExplorerTab>,
    /// Active tab index inside `explorer_tabs`.
    pub(crate) active_explorer_tab: usize,
    /// Cached read-only Windows security/ACL summary `(owner, summary)` for `active_entry`.
    pub(crate) active_entry_security: Option<(String, String)>,
    /// Cached `BLAKE3` checksum `(virtual_path, bytes, hex)` for `active_entry`.
    pub(crate) active_entry_hash: Option<(String, u64, String)>,
    /// True while computing a `BLAKE3` checksum in the background.
    pub(crate) active_entry_hash_loading: bool,
    /// Dual-pane side-by-side browsing toggle (persisted in `ui_prefs.toml`).
    pub(crate) dual_pane_enabled: bool,
    /// Currently focused pane (`0` = primary/left, `1` = secondary/right).
    pub(crate) active_pane: u8,
    /// Independent right-hand pane state for dual-pane mode.
    pub(crate) secondary_pane: crate::dual_pane::SecondaryPaneState,
    /// Background Glint snapshot startup validation summary.
    pub(crate) glint_startup: Option<crate::native_backend::GlintStartupSummary>,
    /// Auto-discovered local/removable/network drives and Quick Access folders.
    pub(crate) local_devices: LocalDevicesSnapshot,
    /// Whether the address bar is currently in raw editable path input mode.
    pub(crate) address_edit_open: bool,
    /// Draft text typed inside the editable address bar.
    pub(crate) address_input: String,
    /// Whether dotfiles and OS hidden entries are shown in local directory listings.
    pub(crate) show_hidden_files: bool,
    /// Left/right pane ratio in dual-pane mode (`0.25..=0.75`).
    pub(crate) dual_pane_split: f32,
    /// Active filter pill for the Recent Files section on Home.
    pub(crate) home_recent_filter: HomeRecentFilter,
    /// Entry currently shown inside the dedicated File Properties modal.
    pub(crate) properties_entry: Option<ExplorerEntry>,
    /// Cached security/ACL info shown inside the File Properties modal.
    pub(crate) properties_security: Option<(String, String)>,
    /// Collapsible sidebar group states.
    pub(crate) sb_favorites_open: bool,
    pub(crate) sb_local_open: bool,
    pub(crate) sb_cloud_open: bool,
    pub(crate) sb_network_open: bool,
}

/// One independent Explorer browsing tab.
#[derive(Debug, Clone)]
pub(crate) struct ExplorerTab {
    pub(crate) path: String,
    pub(crate) back: Vec<String>,
    pub(crate) forward: Vec<String>,
}

impl DriveQuiltApp {
    /// Returns whether a dark theme (`AMOLED Black` or `Liquid Glass`) is currently active.
    #[must_use]
    pub(crate) const fn is_dark(&self) -> bool {
        self.theme_mode.is_dark()
    }

    /// Returns true when no storage providers are connected yet.
    #[must_use]
    pub(crate) fn has_no_providers(&self) -> bool {
        self.dashboard
            .as_ref()
            .is_some_and(|d| d.providers.is_empty())
    }

    /// Count of unread notifications.
    #[must_use]
    pub(crate) fn unread_notifications(&self) -> usize {
        self.notifications.iter().filter(|n| !n.read).count()
    }

    /// Count of queued/running/verifying transfers.
    #[must_use]
    pub(crate) fn active_transfer_count(&self) -> usize {
        self.transfers
            .iter()
            .filter(|j| {
                matches!(
                    j.state,
                    TransferJobState::Queued
                        | TransferJobState::Running
                        | TransferJobState::Verifying
                )
            })
            .count()
    }

    /// Builds current non-secret preferences snapshot.
    #[must_use]
    pub(crate) fn to_prefs(&self) -> UiPreferences {
        UiPreferences {
            theme_mode: self.theme_mode.as_str().to_owned(),
            sidebar_collapsed: self.sidebar_collapsed,
            explorer_view: match self.explorer_view_mode {
                ExplorerViewMode::Compact => "compact".to_owned(),
                ExplorerViewMode::List => "list".to_owned(),
                ExplorerViewMode::Grid => "grid".to_owned(),
            },
            index_mode: if self.index_content_mode {
                "content".to_owned()
            } else {
                "shallow".to_owned()
            },
            favorites: self.favorites.clone(),
            dual_pane_enabled: self.dual_pane_enabled,
            close_to_tray: self.close_to_tray,
        }
    }

    /// Returns the provider summary for a given slug ID.
    #[must_use]
    pub(crate) fn find_provider(&self, id: &str) -> Option<&backend::ProviderSummary> {
        self.dashboard
            .as_ref()
            .and_then(|d| d.providers.iter().find(|p| p.id == id))
    }
}

impl Default for DriveQuiltApp {
    #[allow(clippy::too_many_lines)]
    fn default() -> Self {
        let prefs = backend::load_ui_prefs();
        Self {
            active_tab: NavTab::Home,
            theme_mode: ThemeMode::from_str_lossy(&prefs.theme_mode),
            system_dark: true,
            sidebar_collapsed: prefs.sidebar_collapsed,
            sidebar_anim: if prefs.sidebar_collapsed { 0.0 } else { 1.0 },
            anim_active: false,
            anim_last_tick: None,
            busy: true,
            transfers_running: false,
            status_message: "Loading DriveQuilt storage overview…".to_owned(),
            status_is_error: false,
            onboarding_dismissed: false,
            window_width: 1280.0,
            window_height: 780.0,
            modifiers: Modifiers::empty(),
            quick_search: String::new(),
            notifications_open: false,
            notifications: Vec::new(),
            toasts: Vec::new(),
            next_toast_id: 1,
            dashboard: None,
            dashboard_loading: true,
            index_content_mode: prefs.index_mode == "content",
            recent_files: Vec::new(),
            recent_loading: false,
            analytics: None,
            analytics_loading: false,
            duplicates: DuplicatesState::default(),
            current_path: "/".to_owned(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            explorer_entries: Vec::new(),
            explorer_loading: true,
            explorer_offline: false,
            explorer_view_mode: default_view_mode(&prefs),
            sort_col: SortColumn::Name,
            sort_dir: SortDir::Asc,
            details_panel_open: false,
            selected_paths: BTreeSet::new(),
            active_entry: None,
            explorer_scroll_y: 0.0,
            file_preview: None,
            preview_loading: false,
            file_copies: None,
            copies_request_id: 0,
            copies_loading: false,
            verification_cancel: None,
            copy_manager: CopyManagerState::default(),
            new_folder_open: false,
            new_dir_name: String::new(),
            transfer_dst_input: String::new(),
            context_menu_entry: None,
            search_query: String::new(),
            search_outcome: None,
            search_offset: 0,
            search_loading: false,
            transfers: Vec::new(),
            transfer_filter: TransferFilter::All,
            transfer_live: BTreeMap::new(),
            connect_modal: None,
            confirm_dialog: None,
            testing_provider_id: None,
            add_local_id: String::new(),
            add_local_name: String::new(),
            add_local_path: String::new(),
            add_gdrive_id: String::new(),
            add_gdrive_name: String::new(),
            add_gdrive_full: false,
            oauth_client_id: String::new(),
            oauth_client_secret: String::new(),
            add_dav_id: String::new(),
            add_dav_name: String::new(),
            add_dav_endpoint: String::new(),
            add_dav_root: "/".to_owned(),
            add_dav_username: String::new(),
            add_dav_password: String::new(),
            add_dav_allow_http: false,
            add_dav_test_first: true,
            pools: Vec::new(),
            selected_pool_id: None,
            pooled_files: Vec::new(),
            create_pool_modal: false,
            new_pool_id: String::new(),
            new_pool_name: String::new(),
            new_pool_policy: "mfs".to_owned(),
            new_pool_reserve_mib: "0".to_owned(),
            new_pool_priority: "0".to_owned(),
            new_pool_members: BTreeSet::new(),
            pool_current_path: "/".to_owned(),
            pool_edit_account: String::new(),
            pool_edit_priority: "0".to_owned(),
            pool_edit_reserve_mib: "0".to_owned(),
            duplicate_report: None,
            sync_pairs: Vec::new(),
            sync_previews: BTreeMap::new(),
            sync_cancel: None,
            create_sync_modal: false,
            new_sync_id: String::new(),
            new_sync_name: String::new(),
            new_sync_local_root: String::new(),
            new_sync_remote_account: String::new(),
            new_sync_remote_root: String::new(),
            new_sync_ignore: String::new(),
            new_sync_delete_policy: "preserve".to_owned(),
            new_sync_guard_pct: "20".to_owned(),
            new_sync_bidirectional: false,
            rclone_status_label: "rclone: checking…".to_owned(),
            schedule_modal_pair: None,
            sched_interval_secs: "3600".to_owned(),
            sched_watch_enabled: true,
            sched_use_rclone: false,
            sched_keep_versions: "7".to_owned(),
            sched_max_age_days: "30".to_owned(),
            sched_verify_after: true,
            restore_modal_snapshot: None,
            restore_target_dir: String::new(),
            restore_path_filter: String::new(),
            restore_conflict_mode: "rename".to_owned(),
            follow_host_look: crate::addon_look::resolve_look_path().is_some(),
            look_last_seq: 0,
            backup_svc_last_seq: 0,
            close_to_tray: prefs.close_to_tray,
            rclone_catalog: None,
            rclone_catalog_error: None,
            rclone_filter: String::new(),
            add_rclone_id: String::new(),
            add_rclone_name: String::new(),
            add_rclone_backend: String::new(),
            add_rclone_root: String::new(),
            add_rclone_options: String::new(),
            add_rclone_secret_key: String::new(),
            add_rclone_secret_val: String::new(),
            add_rclone_obscure: true,
            rclone_reconnect_target: None,
            quick_backup_folder: String::new(),
            quick_backup_dest: String::new(),
            quick_backup_interval_secs: 3600,
            vault_dir_input: String::new(),
            vault_secret_input: String::new(),
            vault_old_passphrase: String::new(),
            vault_new_passphrase: String::new(),
            vault_upload_provider: String::new(),
            vault_use_recovery: false,
            vault_handle: None,
            vault_status: None,
            vault_recovery_once: None,
            rename_input: String::new(),
            active_stream: None,
            bulk_rename: crate::views::bulk_rename::BulkRenameState::default(),
            last_rename_undo: None,
            search_typo_tolerant: true,
            search_content_mode: false,
            content_search_hits: Vec::new(),
            native_analysis: None,
            native_analysis_loading: false,
            archive_browser: crate::views::archive_browser::ArchiveBrowserState::default(),
            recycle_bin: crate::views::recycle_bin::RecycleBinState::default(),
            downloads: crate::views::downloads::DownloadsState::default(),
            download_controls: BTreeMap::new(),
            folder_history: drivequilt_native_index::FolderHistory::new(100),
            watcher_last_seq: 0,
            favorites: prefs.favorites,
            clipboard: None,
            explorer_tabs: vec![ExplorerTab {
                path: "/".to_owned(),
                back: Vec::new(),
                forward: Vec::new(),
            }],
            active_explorer_tab: 0,
            active_entry_security: None,
            active_entry_hash: None,
            active_entry_hash_loading: false,
            dual_pane_enabled: prefs.dual_pane_enabled,
            active_pane: 0,
            secondary_pane: crate::dual_pane::SecondaryPaneState::default(),
            glint_startup: None,
            local_devices: LocalDevicesSnapshot::default(),
            address_edit_open: false,
            address_input: String::new(),
            show_hidden_files: false,
            dual_pane_split: 0.5,
            home_recent_filter: HomeRecentFilter::All,
            properties_entry: None,
            properties_security: None,
            sb_favorites_open: true,
            sb_local_open: true,
            sb_cloud_open: true,
            sb_network_open: false,
        }
    }
}

/// Stable widget ID for focusing the universal search field (`Ctrl+K` / `Ctrl+F`).
pub(crate) const UNIVERSAL_SEARCH_ID: &str = "dq-universal-search";

/// Messages processed by [`update`].
#[derive(Debug, Clone)]
pub(crate) enum Message {
    // Shell & layout
    SwitchTab(NavTab),
    ToggleSidebar,
    AnimTick,
    SetThemeMode(ThemeMode),
    CycleTheme,
    SystemThemeChanged(iced::theme::Mode),
    WindowResized(iced::Size),
    ModifiersChanged(Modifiers),
    KeyPressed(Key),
    FileDropped(PathBuf),
    ToggleNotifications,
    ClearNotifications,
    DismissToast(u64),
    RefreshAll,
    DismissOnboarding,
    SetIndexContentMode(bool),
    CheckpointDb,

    // Data loading
    DashboardLoaded(Result<DashboardSnapshot, String>),
    RecentLoaded(Result<Vec<RecentFileEntry>, String>),
    AnalyticsLoaded(Result<AnalyticsSnapshot, String>),
    IndexAll,
    ActionDone(Result<String, String>),

    // Top bar universal search
    QuickSearchInput(String),
    QuickSearchSubmit,

    // Explorer
    NavigateTo(String),
    NavigateBack,
    NavigateForward,
    NavigateUp,
    ListingLoaded(Result<ExplorerListing, String>),
    SetExplorerViewMode(ExplorerViewMode),
    ToggleSort(SortColumn),
    ToggleDetailsPanel,
    ExplorerScrolled(scrollable::Viewport),
    ClickEntry(ExplorerEntry),
    ToggleSelectEntry(ExplorerEntry),
    SelectAllEntries,
    ClearSelection,
    OpenContextMenu(ExplorerEntry),
    CloseContextMenu,
    ToggleNewFolderBar,
    NewDirInput(String),
    CreateDir,
    TransferDstInput(String),
    QueueSelected(TransferOpKind),
    QueueUploadDialog,
    UploadFilePicked(Option<PathBuf>),
    QueueDownloadEntry(ExplorerEntry),
    DownloadTargetPicked(String, Option<PathBuf>),
    RequestPreview(ExplorerEntry),
    PreviewLoaded(Result<FilePreview, String>),
    FindFileCopies(String),
    FindIndexedFileCopies(i64),
    FileCopiesLoaded(u64, Result<Box<drivequilt_metadata::FileCopies>, String>),
    VerifyIndexedFile(i64),
    CancelFileVerification,
    ManageFileCopies(String),
    ManageIndexedFileCopies(i64),
    CopyTargetInput(String),
    PreviewCopyPlacement,
    CopyPlacementLoaded(
        u64,
        Result<Box<drivequilt_transfer::CopyPlacementPreview>, String>,
    ),
    QueueCopyPlacement,
    CopyPlacementQueued(u64, Result<usize, String>),
    RequestDelete(Vec<ExplorerEntry>),
    ExecuteDeleteRecycle,
    OpenBulkRename(Vec<ExplorerEntry>),
    CloseBulkRename,
    BulkRenameModeChanged(crate::views::bulk_rename::BulkRenameModeKind),
    BulkRenameFindChanged(String),
    BulkRenameReplaceChanged(String),
    BulkRenameToggleIgnoreCase(bool),
    BulkRenameToggleRegex(bool),
    BulkRenameToggleIncludeExt(bool),
    BulkRenamePatternChanged(String),
    BulkRenamePrefixChanged(String),
    BulkRenameSuffixChanged(String),
    BulkRenameCaseChanged(crate::views::bulk_rename::CaseKindOption),
    ApplyBulkRename,
    BulkRenameDone(Result<(String, Vec<drivequilt_native_ops::RenameUndoPair>), String>),
    UndoBulkRename,
    ExtractArchive(String),
    OpenArchiveBrowser(String),
    ArchiveEntriesLoaded(Result<(Vec<drivequilt_archive::ArchiveEntry>, bool), String>),
    CloseArchiveBrowser,
    ArchiveNewFolderInput(String),
    ArchiveCreateDir,
    ArchiveAddFile,
    ArchiveDeleteEntry(String),
    ArchiveEditDone(Result<String, String>),
    CompressSelectedZip(Vec<ExplorerEntry>),
    CompressSelectedFormat(Vec<ExplorerEntry>, drivequilt_archive::ArchiveFormat),
    ComputeEntryHash(String),
    EntryHashLoaded(Result<(String, u64, String), String>),
    AnalyzeFolderVirtual(String),
    GlintStartupLoaded(crate::native_backend::GlintStartupSummary),
    ToggleDualPane,
    FocusPane(u8),
    SecondaryNavigateBack,
    SecondaryNavigateForward,
    SecondaryNavigateUp,
    SecondaryRefresh,
    SecondaryListingLoaded(Result<ExplorerListing, String>),
    SecondaryToggleSort(SortColumn),
    SecondaryScrolled(scrollable::Viewport),
    SecondaryClickEntry(ExplorerEntry),
    SecondaryToggleSelect(ExplorerEntry),
    SecondarySelectAll,
    SecondaryNewTab,
    SecondarySwitchTab(usize),
    SecondaryCloseTab(usize),
    CrossPaneTransfer {
        from_secondary: bool,
        move_op: bool,
    },
    OpenRecycleBin,
    RecycleBinLoaded(Result<(String, Vec<drivequilt_native_ops::RecycleItem>), String>),
    #[allow(dead_code)]
    CloseRecycleBin,
    SelectRecycleItem(PathBuf),
    RecycleSearchInput(String),
    CycleRecycleGroupBy,
    RestoreRecycleItem(drivequilt_native_ops::RecycleItem),
    RequestDeleteRecycleItem(drivequilt_native_ops::RecycleItem),
    RequestEmptyRecycleBin,
    RecycleRestored(Result<String, String>),
    // QuiltFetch (built-in multi-connection download manager)
    DownloadUrlInput(String),
    SetDownloadConnections(usize),
    PickDownloadFolder,
    DownloadFolderPicked(Option<PathBuf>),
    StartDownload,
    DownloadFinished(crate::downloads_backend::DownloadProgress),
    CancelDownload(u64),
    RemoveDownload(u64),
    OpenDownloadFile(u64),
    ClearFinishedDownloads,
    WatcherTick,
    AnalyzePath(PathBuf),
    ToggleFavorite(String),
    ClipboardCopy(Vec<String>),
    ClipboardCut(Vec<String>),
    ClipboardPaste,
    TransferBatchQueued {
        result: Result<String, String>,
        clear_clipboard: bool,
    },
    NewExplorerTab,
    SwitchExplorerTab(usize),
    CloseExplorerTab(usize),
    RunNativeAnalysis,
    NativeAnalysisLoaded(Result<crate::native_backend::NativeAnalysisResult, String>),
    ToggleSearchTypoTolerant,
    ToggleSearchContentMode,
    ContentSearchLoaded(Result<Vec<drivequilt_search::ContentMatch>, String>),

    // Search
    SearchQueryChanged(String),
    ApplySearchChip(String),
    RunSearch,
    SearchPageOffset(usize),
    SearchLoaded(Result<SearchOutcome, String>),
    OpenSearchHit(String),

    // Transfers
    RefreshTransfers,
    TransfersLoaded(Result<Vec<TransferJobRecord>, String>),
    SetTransferFilter(TransferFilter),
    RunTransferQueue,
    TransferEvent(TransferStreamEvent),
    ControlTransfer(String, TransferJobState),
    ClearFinishedTransfers,

    // Connection modals & accounts
    OpenConnectModal(ConnectProviderKind),
    CloseConnectModal,
    RequestRemoveProvider(String, String),
    CancelConfirm,
    ExecuteConfirm,
    TestConnection(String),
    ConnectionTested(String, Result<String, String>),

    // Local form
    LocalIdInput(String),
    LocalNameInput(String),
    LocalPathInput(String),
    BrowseLocalFolder,
    LocalFolderPicked(Option<PathBuf>),
    AddLocalProvider,

    // Google Drive form
    GdriveIdInput(String),
    GdriveNameInput(String),
    GdriveFullAccessToggled(bool),
    OAuthClientIdInput(String),
    OAuthClientSecretInput(String),
    SaveOAuthClient,
    AddGdriveAccount,
    LoginGdrive(String),

    // WebDAV / Alpha Cloud form
    DavIdInput(String),
    DavNameInput(String),
    DavEndpointInput(String),
    DavRootInput(String),
    DavUsernameInput(String),
    DavPasswordInput(String),
    DavAllowHttpToggled(bool),
    DavTestFirstToggled(bool),
    AddWebDavProvider(bool),

    // Result of persisting non-secret UI preferences.
    PrefsSaved(Result<(), String>),

    // Storage Pools messages
    RefreshPools,
    PoolsLoaded(Result<Vec<crate::pool_backend::PoolView>, String>),
    SelectPool(String),
    PooledFilesLoaded(Result<Vec<crate::pool_backend::PooledFileView>, String>),
    OpenCreatePoolModal,
    CloseCreatePoolModal,
    PoolIdInput(String),
    PoolNameInput(String),
    PoolPolicySelected(String),
    PoolReserveInput(String),
    PoolPriorityInput(String),
    PoolMemberToggled(String, bool),
    CreatePoolSubmit,
    RemovePoolMember(String, String),
    DeletePool(String),
    UploadToPoolPick(String),
    DownloadPooledFile(String, String),
    LocatePooledFile(String, String),
    NavigatePoolDir(String, String),
    PoolEditAccountInput(String),
    PoolEditPriorityInput(String),
    PoolEditReserveInput(String),
    PoolAddOrUpdateMember(String),
    ScanPoolDuplicates,
    DuplicatesScanned(Result<drivequilt_pool::DuplicateReport, String>),
    PoolActionDone(Result<String, String>),

    // Sync & Backup messages
    RefreshSync,
    SyncLoaded(Result<Vec<crate::sync_backend::SyncPairView>, String>),
    OpenCreateSyncModal,
    CloseCreateSyncModal,
    SyncIdInput(String),
    SyncNameInput(String),
    SyncLocalRootInput(String),
    BrowseSyncLocalRoot,
    SyncLocalRootPicked(Option<PathBuf>),
    SyncRemoteAccountInput(String),
    SyncRemoteRootInput(String),
    SyncIgnoreInput(String),
    SyncDeletePolicyInput(String),
    SyncGuardPctInput(String),
    SyncBidirectionalToggled(bool),
    CreateSyncSubmit,
    PreviewSyncPair(String),
    RunSyncPair(String),
    CancelActiveSync,
    SyncRunFinished(Result<crate::sync_backend::SyncRunOutcome, String>),
    ToggleSyncPairEnabled(String, bool),
    ResolveSyncConflict(String, String, String),
    DeleteSyncPair(String),
    SyncActionDone(Result<String, String>),
    RcloneStatusLoaded(String),
    OpenScheduleModal(String),
    CloseScheduleModal,
    SchedIntervalInput(String),
    SchedWatchToggled(bool),
    SchedRcloneToggled(bool),
    SchedKeepInput(String),
    SchedMaxAgeInput(String),
    SchedVerifyToggled(bool),
    SaveScheduleSubmit,
    CreateSnapshot(String),
    VerifySnapshot(String),
    PruneSnapshots(String),
    OpenRestoreModal(String),
    CloseRestoreModal,
    RestoreTargetInput(String),
    BrowseRestoreTarget,
    RestoreTargetPicked(Option<PathBuf>),
    RestoreFilterInput(String),
    RestoreConflictInput(String),
    RestorePreviewSubmit,
    RestoreExecuteSubmit,
    WindowCloseRequested(window::Id),
    ToggleCloseToTray(bool),
    ToggleProtectionPause,
    DiscoverRcloneBackends,
    RcloneBackendsLoaded(Result<crate::rclone_backend::RcloneBackendCatalog, String>),
    RcloneFilterInput(String),
    RcloneIdInput(String),
    RcloneNameInput(String),
    RcloneBackendSelect(String),
    RcloneRootInput(String),
    RcloneOptionsInput(String),
    RcloneSecretKeyInput(String),
    RcloneSecretValInput(String),
    RcloneObscureToggled(bool),
    AddRcloneProvider,
    OpenRcloneReconnect(String),
    CloseRcloneReconnect,
    SubmitRcloneReconnect,
    QuickBackupBrowseFolder,
    QuickBackupFolderPicked(Option<PathBuf>),
    QuickBackupDestInput(String),
    QuickBackupIntervalSelect(u64),
    QuickBackupSubmit,

    // Encryption Vault messages
    VaultDirInput(String),
    VaultBrowseDir,
    VaultDirPicked(Option<PathBuf>),
    VaultSecretInput(String),
    VaultOldPassphraseInput(String),
    VaultNewPassphraseInput(String),
    VaultUploadProviderInput(String),
    VaultRotatePassphrase,
    VaultUploadEncrypted(PathBuf),
    VaultUseRecoveryToggled(bool),
    VaultCreateSubmit,
    VaultUnlockSubmit,
    VaultUnlocked(Result<crate::vault_backend::VaultUnlockResult, String>),
    VaultLock,
    VaultDismissRecovery,
    VaultEncryptPick,
    VaultEncryptDone(Result<(String, crate::vault_backend::VaultStatusView), String>),
    VaultVerifyFile(PathBuf),
    VaultDecryptPick(PathBuf, String),
    VaultFileOpDone(Result<String, String>),

    // Explorer Rename & Media Streaming messages
    RenameInput(String),
    RenameEntrySubmit(String),
    StartMediaStream(String),
    MediaStreamStarted(Result<backend::ActiveStream, String>),
    StopMediaStream,
    MediaStreamStopped(Result<String, String>),

    // Verified duplicates, backup protection, safe copy removal & upload warnings
    RefreshDuplicates,
    DuplicatesLoaded(Result<drivequilt_metadata::VerifiedDuplicateSummary, String>),
    ToggleCopyProtected(i64, bool),
    CopyProtectedDone(Result<String, String>),
    RequestRemoveRedundantCopy {
        entry_id: i64,
        path: String,
        size_bytes: u64,
    },
    RedundantCopyRemoved(Result<drivequilt_transfer::RemovedCopyReport, String>),
    OpenDuplicateLocation(String, String),
    UploadDuplicateChecked(
        PathBuf,
        String,
        Result<drivequilt_transfer::UploadDuplicateCheck, String>,
    ),
    // Navigation shell & local devices
    LocalDevicesLoaded(LocalDevicesSnapshot),
    ToggleAddressEdit,
    AddressInput(String),
    AddressSubmit,
    ToggleHiddenFiles,
    ToggleSidebarGroup(SidebarGroup),
    SetHomeRecentFilter(HomeRecentFilter),
    AdjustDualPaneSplit(f32),
    OpenProperties(ExplorerEntry),
    CloseProperties,
    OpenInSystem(String),
    OpenEntryInNewTab(String),
    ConfirmUploadAnyway,
    CancelPendingUpload,
}

/// Initializes state and fires non-blocking initial backend loads.
#[allow(dead_code)]
pub(crate) fn boot() -> (DriveQuiltApp, Task<Message>) {
    boot_with_options(&crate::single_instance::LaunchOptions::default())
}

/// Initializes state respecting launch CLI arguments (`--mode protection`, `--theme`, `look.json`).
pub(crate) fn boot_with_options(
    opts: &crate::single_instance::LaunchOptions,
) -> (DriveQuiltApp, Task<Message>) {
    let mut app = DriveQuiltApp::default();
    if let Some(ref raw_theme) = opts.theme_arg
        && let Some(mode) = crate::addon_look::theme_from_arg(raw_theme)
    {
        app.theme_mode = mode;
    }
    if app.follow_host_look
        && let Some(snap) = crate::addon_look::initial_snapshot()
    {
        app.theme_mode = snap.to_theme_mode();
    }
    if opts.protection_mode {
        app.active_tab = NavTab::Protection;
    }
    let mut tasks = vec![
        iced::system::theme().map(Message::SystemThemeChanged),
        Task::perform(
            crate::local_devices::discover_local_devices(),
            Message::LocalDevicesLoaded,
        ),
        Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
        Task::perform(backend::load_recent_files(40), Message::RecentLoaded),
        Task::perform(
            backend::list_virtual_dir("/".to_owned()),
            Message::ListingLoaded,
        ),
        Task::perform(backend::list_transfers(), Message::TransfersLoaded),
        Task::perform(
            crate::native_backend::load_startup_glint_snapshots(),
            Message::GlintStartupLoaded,
        ),
    ];
    if opts.protection_mode {
        tasks.push(Task::perform(
            crate::sync_backend::load_sync_pairs(),
            Message::SyncLoaded,
        ));
        tasks.push(Task::perform(
            crate::sync_backend::probe_rclone_status(),
            Message::RcloneStatusLoaded,
        ));
    }
    (app, Task::batch(tasks))
}

/// Passive keyboard, resize, theme, and OS file-drop subscriptions.
pub(crate) fn subscription(app: &DriveQuiltApp) -> iced::Subscription<Message> {
    let mut subs = vec![
        iced::system::theme_changes().map(Message::SystemThemeChanged),
        window::resize_events().map(|(_id, size)| Message::WindowResized(size)),
        window::close_requests().map(Message::WindowCloseRequested),
        window::events().filter_map(|(_id, ev)| match ev {
            window::Event::FileDropped(path) => Some(Message::FileDropped(path)),
            _ => None,
        }),
        keyboard::listen().filter_map(|ev| match ev {
            keyboard::Event::ModifiersChanged(m) => Some(Message::ModifiersChanged(m)),
            keyboard::Event::KeyPressed { key, .. } => Some(Message::KeyPressed(key)),
            keyboard::Event::KeyReleased { .. } => None,
        }),
        iced::time::every(std::time::Duration::from_secs(2)).map(|_| Message::WatcherTick),
    ];
    // Event-driven 60 fps transition ticker: active ONLY while a UI animation is running.
    if app.anim_active {
        subs.push(
            iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::AnimTick),
        );
    }
    iced::Subscription::batch(subs)
}

/// Handles a [`Message`] and returns any follow-up async [`Task`].
#[allow(clippy::too_many_lines)]
pub(crate) fn update(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::SwitchTab(tab) => handle_switch_tab(app, tab),
        Message::ToggleSidebar => {
            app.sidebar_collapsed = !app.sidebar_collapsed;
            app.anim_active = true;
            app.anim_last_tick = Some(Instant::now());
            save_prefs_task(app)
        }
        Message::AnimTick => {
            let now = Instant::now();
            let dt = app
                .anim_last_tick
                .map_or(0.016_f32, |t| (now - t).as_secs_f32().min(0.05));
            app.anim_last_tick = Some(now);
            let target = if app.sidebar_collapsed { 0.0 } else { 1.0 };
            let alpha = 1.0 - (-dt * 18.0).exp();
            app.sidebar_anim += (target - app.sidebar_anim) * alpha;
            if (target - app.sidebar_anim).abs() < 0.01 {
                app.sidebar_anim = target;
                app.anim_active = false;
                app.anim_last_tick = None;
            }
            Task::none()
        }
        Message::SetThemeMode(mode) => {
            app.theme_mode = mode;
            save_prefs_task(app)
        }
        Message::CycleTheme => {
            app.theme_mode = app.theme_mode.next();
            crate::theme::set_active_mode(app.theme_mode);
            save_prefs_task(app)
        }
        Message::SystemThemeChanged(mode) => {
            app.system_dark = mode != iced::theme::Mode::Light;
            Task::none()
        }
        Message::WindowResized(size) => {
            app.window_width = size.width;
            app.window_height = size.height;
            Task::none()
        }
        Message::ModifiersChanged(m) => {
            app.modifiers = m;
            Task::none()
        }
        Message::KeyPressed(key) => handle_key(app, &key),
        Message::FileDropped(path) => handle_file_dropped(app, path),
        Message::ToggleNotifications => {
            app.notifications_open = !app.notifications_open;
            if app.notifications_open {
                for n in &mut app.notifications {
                    n.read = true;
                }
            }
            Task::none()
        }
        Message::ClearNotifications => {
            app.notifications.clear();
            app.notifications_open = false;
            Task::none()
        }
        Message::DismissToast(id) => {
            app.toasts.retain(|t| t.id != id);
            Task::none()
        }
        Message::LocalDevicesLoaded(snap) => {
            app.local_devices = snap;
            Task::none()
        }
        Message::ToggleAddressEdit => {
            app.address_edit_open = !app.address_edit_open;
            if app.address_edit_open {
                app.address_input.clone_from(&app.current_path);
            }
            Task::none()
        }
        Message::AddressInput(val) => {
            app.address_input = val;
            Task::none()
        }
        Message::AddressSubmit => {
            let raw = app.address_input.trim().to_owned();
            app.address_edit_open = false;
            if raw.is_empty() {
                return Task::none();
            }
            let target = if crate::local_devices::is_os_path(&raw) {
                normalize_os_path(&raw)
            } else if raw.starts_with('/') {
                raw
            } else {
                format!("/{raw}")
            };
            if target != app.current_path {
                app.nav_back.push(app.current_path.clone());
                app.nav_forward.clear();
            }
            navigate_to(app, target)
        }
        Message::ToggleHiddenFiles => {
            app.show_hidden_files = !app.show_hidden_files;
            let p = app.current_path.clone();
            let show = app.show_hidden_files;
            if crate::local_devices::is_os_path(&p) {
                app.explorer_loading = true;
                Task::perform(
                    crate::local_devices::list_os_dir(p, show),
                    Message::ListingLoaded,
                )
            } else {
                Task::none()
            }
        }
        Message::ToggleSidebarGroup(group) => {
            match group {
                SidebarGroup::Favorites => app.sb_favorites_open = !app.sb_favorites_open,
                SidebarGroup::LocalDrives => app.sb_local_open = !app.sb_local_open,
                SidebarGroup::CloudAccounts => app.sb_cloud_open = !app.sb_cloud_open,
                SidebarGroup::Network => app.sb_network_open = !app.sb_network_open,
            }
            Task::none()
        }
        Message::SetHomeRecentFilter(f) => {
            app.home_recent_filter = f;
            Task::none()
        }
        Message::AdjustDualPaneSplit(delta) => {
            app.dual_pane_split = (app.dual_pane_split + delta).clamp(0.28, 0.72);
            Task::none()
        }
        Message::OpenProperties(entry) => {
            app.context_menu_entry = None;
            app.properties_security =
                crate::native_backend::read_local_security_summary(&entry.virtual_path);
            app.properties_entry = Some(entry);
            Task::none()
        }
        Message::CloseProperties => {
            app.properties_entry = None;
            app.properties_security = None;
            Task::none()
        }
        Message::OpenInSystem(path) => {
            app.context_menu_entry = None;
            Task::perform(
                async move {
                    let target = if crate::local_devices::is_os_path(&path) {
                        path
                    } else {
                        let (cfg, _, _) = backend::load_runtime()?;
                        crate::native_backend::resolve_local_os_path(&cfg, &path)?
                            .map(|p| p.to_string_lossy().into_owned())
                            .ok_or_else(|| {
                                "Opening directly in system app is supported for local files."
                                    .to_owned()
                            })?
                    };
                    tokio::task::spawn_blocking(move || {
                        open::that(&target).map_err(|e| format!("Could not open: {e}"))
                    })
                    .await
                    .map_err(|e| e.to_string())??;
                    Ok("Opened in default application.".to_owned())
                },
                Message::ActionDone,
            )
        }
        Message::OpenEntryInNewTab(path) => {
            app.context_menu_entry = None;
            if let Some(cur) = app.explorer_tabs.get_mut(app.active_explorer_tab) {
                cur.path.clone_from(&app.current_path);
                cur.back.clone_from(&app.nav_back);
                cur.forward.clone_from(&app.nav_forward);
            }
            app.nav_back.clear();
            app.nav_forward.clear();
            app.explorer_tabs.push(ExplorerTab {
                path: path.clone(),
                back: Vec::new(),
                forward: Vec::new(),
            });
            app.active_explorer_tab = app.explorer_tabs.len() - 1;
            navigate_to(app, path)
        }
        Message::RefreshAll => {
            set_status(app, "Refreshing storage state…", false, true);
            app.dashboard_loading = true;
            let show_hidden = app.show_hidden_files;
            let cur_path = app.current_path.clone();
            let list_task = if crate::local_devices::is_os_path(&cur_path) {
                Task::perform(
                    crate::local_devices::list_os_dir(cur_path, show_hidden),
                    Message::ListingLoaded,
                )
            } else {
                Task::perform(backend::list_virtual_dir(cur_path), Message::ListingLoaded)
            };
            Task::batch([
                Task::perform(
                    crate::local_devices::discover_local_devices(),
                    Message::LocalDevicesLoaded,
                ),
                Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
                Task::perform(backend::load_recent_files(40), Message::RecentLoaded),
                list_task,
                Task::perform(backend::list_transfers(), Message::TransfersLoaded),
                if app.active_tab == NavTab::Analytics {
                    Task::perform(backend::load_analytics(), Message::AnalyticsLoaded)
                } else if app.active_tab == NavTab::Duplicates {
                    Task::perform(
                        crate::copy_backend::load_duplicate_groups(50, 0),
                        Message::DuplicatesLoaded,
                    )
                } else {
                    Task::none()
                },
            ])
        }
        Message::DismissOnboarding => {
            app.onboarding_dismissed = true;
            Task::none()
        }
        Message::SetIndexContentMode(enabled) => {
            app.index_content_mode = enabled;
            save_prefs_task(app)
        }
        Message::CheckpointDb => {
            set_status(app, "Checkpointing SQLite metadata DB…", false, true);
            Task::perform(backend::checkpoint_metadata_db(), Message::ActionDone)
        }
        Message::DashboardLoaded(res) => {
            app.busy = false;
            app.dashboard_loading = false;
            match res {
                Ok(snap) => {
                    let count = snap.providers.len();
                    if count > 0 {
                        app.onboarding_dismissed = true;
                    }
                    app.dashboard = Some(snap);
                    set_status(
                        app,
                        format!("Connected to {count} provider(s)."),
                        false,
                        false,
                    );
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    return push_notice(app, NoticeSeverity::Error, err);
                }
            }
            Task::none()
        }
        Message::RecentLoaded(res) => {
            app.recent_loading = false;
            match res {
                Ok(items) => app.recent_files = items,
                Err(err) => return push_notice(app, NoticeSeverity::Error, err),
            }
            Task::none()
        }
        Message::AnalyticsLoaded(res) => {
            app.analytics_loading = false;
            match res {
                Ok(snap) => app.analytics = Some(snap),
                Err(err) => return push_notice(app, NoticeSeverity::Error, err),
            }
            Task::none()
        }
        Message::IndexAll => {
            set_status(app, "Indexing online providers into SQLite…", false, true);
            Task::perform(
                backend::index_all_providers(app.index_content_mode),
                Message::ActionDone,
            )
        }
        Message::ActionDone(res) => handle_action_done(app, res),
        Message::QuickSearchInput(val) => {
            app.quick_search = val;
            Task::none()
        }
        Message::QuickSearchSubmit => {
            let q = app.quick_search.trim().to_owned();
            app.search_query.clone_from(&q);
            app.active_tab = NavTab::Search;
            app.search_offset = 0;
            if q.is_empty() {
                Task::none()
            } else {
                app.search_loading = true;
                Task::perform(backend::run_search(q, 0), Message::SearchLoaded)
            }
        }
        Message::PrefsSaved(result) => match result {
            Ok(()) => Task::none(),
            Err(err) => push_notice(
                app,
                NoticeSeverity::Error,
                format!("Could not save appearance settings: {err}"),
            ),
        },
        Message::RefreshPools => {
            Task::perform(crate::pool_backend::load_pools(), Message::PoolsLoaded)
        }
        Message::PoolsLoaded(Ok(pools)) => {
            app.pools = pools;
            if app.selected_pool_id.is_none()
                && let Some(first) = app.pools.first()
            {
                let pid = first.id.clone();
                app.selected_pool_id = Some(pid.clone());
                return Task::perform(
                    crate::pool_backend::list_pooled_files(pid, "/".to_owned()),
                    Message::PooledFilesLoaded,
                );
            }
            Task::none()
        }
        Message::PoolsLoaded(Err(err)) => push_notice(
            app,
            NoticeSeverity::Error,
            format!("Pools load failed: {err}"),
        ),
        Message::SelectPool(pool_id) => {
            app.selected_pool_id = Some(pool_id.clone());
            "/".clone_into(&mut app.pool_current_path);
            Task::perform(
                crate::pool_backend::list_pooled_files(pool_id, "/".to_owned()),
                Message::PooledFilesLoaded,
            )
        }
        Message::NavigatePoolDir(pool_id, dir_path) => {
            app.selected_pool_id = Some(pool_id.clone());
            app.pool_current_path.clone_from(&dir_path);
            Task::perform(
                crate::pool_backend::list_pooled_files(pool_id, dir_path),
                Message::PooledFilesLoaded,
            )
        }
        Message::PoolEditAccountInput(s) => {
            app.pool_edit_account = s;
            Task::none()
        }
        Message::PoolEditPriorityInput(s) => {
            app.pool_edit_priority = s;
            Task::none()
        }
        Message::PoolEditReserveInput(s) => {
            app.pool_edit_reserve_mib = s;
            Task::none()
        }
        Message::PoolAddOrUpdateMember(pool_id) => {
            let acct = std::mem::take(&mut app.pool_edit_account);
            let prio = app.pool_edit_priority.trim().parse::<i32>().unwrap_or(0);
            let reserve = app.pool_edit_reserve_mib.trim().parse::<u64>().unwrap_or(0);
            Task::perform(
                crate::pool_backend::add_or_update_member(pool_id, acct, prio, reserve),
                Message::PoolActionDone,
            )
        }
        Message::ScanPoolDuplicates => {
            set_status(
                app,
                "Running read-only 3-stage BLAKE3 duplicate scan…".to_owned(),
                false,
                true,
            );
            Task::perform(
                crate::pool_backend::scan_duplicates(),
                Message::DuplicatesScanned,
            )
        }
        Message::DuplicatesScanned(Ok(report)) => {
            let msg = format!(
                "Duplicate scan complete: {} confirmed group(s), {} skipped.",
                report.confirmed_groups.len(),
                report.skipped_entries.len()
            );
            app.duplicate_report = Some(report);
            set_status(app, msg.clone(), false, false);
            push_notice(app, NoticeSeverity::Info, msg)
        }
        Message::PooledFilesLoaded(Ok(files)) => {
            app.pooled_files = files;
            Task::none()
        }
        Message::PooledFilesLoaded(Err(err)) => push_notice(
            app,
            NoticeSeverity::Error,
            format!("Pooled listing failed: {err}"),
        ),
        Message::OpenCreatePoolModal => {
            app.create_pool_modal = true;
            Task::none()
        }
        Message::CloseCreatePoolModal => {
            app.create_pool_modal = false;
            Task::none()
        }
        Message::PoolIdInput(s) => {
            app.new_pool_id = s;
            Task::none()
        }
        Message::PoolNameInput(s) => {
            app.new_pool_name = s;
            Task::none()
        }
        Message::PoolPolicySelected(p) => {
            app.new_pool_policy = p;
            Task::none()
        }
        Message::PoolReserveInput(s) => {
            app.new_pool_reserve_mib = s;
            Task::none()
        }
        Message::PoolPriorityInput(s) => {
            app.new_pool_priority = s;
            Task::none()
        }
        Message::PoolMemberToggled(id, on) => {
            if on {
                app.new_pool_members.insert(id);
            } else {
                app.new_pool_members.remove(&id);
            }
            Task::none()
        }
        Message::CreatePoolSubmit => {
            let reserve_mib = app.new_pool_reserve_mib.trim().parse::<u64>().unwrap_or(0);
            let priority = app.new_pool_priority.trim().parse::<i32>().unwrap_or(0);
            let members: Vec<String> = app.new_pool_members.iter().cloned().collect();
            let id = app.new_pool_id.clone();
            let name = app.new_pool_name.clone();
            let policy = app.new_pool_policy.clone();
            app.create_pool_modal = false;
            app.new_pool_id.clear();
            app.new_pool_name.clear();
            app.new_pool_members.clear();
            Task::perform(
                crate::pool_backend::create_pool(id, name, policy, members, reserve_mib, priority),
                Message::PoolActionDone,
            )
        }
        Message::RemovePoolMember(pool_id, acct) => Task::perform(
            crate::pool_backend::remove_member_safe(pool_id, acct),
            Message::PoolActionDone,
        ),
        Message::DeletePool(pool_id) => {
            if app.selected_pool_id.as_deref() == Some(pool_id.as_str()) {
                app.selected_pool_id = None;
                app.pooled_files.clear();
            }
            Task::perform(
                crate::pool_backend::delete_pool_safe(pool_id),
                Message::PoolActionDone,
            )
        }
        Message::UploadToPoolPick(pool_id) => {
            let pool_dir = if app.selected_pool_id.as_deref() == Some(pool_id.as_str()) {
                app.pool_current_path.clone()
            } else {
                "/".to_owned()
            };
            Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Choose File to Upload into Pool")
                        .pick_file()
                        .await;
                    let Some(handle) = picked else {
                        return Ok("Upload cancelled.".to_owned());
                    };
                    crate::pool_backend::upload_to_pool_dir(
                        pool_id,
                        pool_dir,
                        handle.path().to_path_buf(),
                    )
                    .await
                },
                Message::PoolActionDone,
            )
        }
        Message::DownloadPooledFile(pool_id, pool_path) => {
            let suggested = basename(&pool_path).to_owned();
            Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Save Pooled File As")
                        .set_file_name(&suggested)
                        .save_file()
                        .await;
                    let Some(handle) = picked else {
                        return Ok("Download cancelled.".to_owned());
                    };
                    crate::pool_backend::download_from_pool(
                        pool_id,
                        pool_path,
                        handle.path().to_path_buf(),
                    )
                    .await
                },
                Message::PoolActionDone,
            )
        }
        Message::LocatePooledFile(pool_id, pool_path) => Task::perform(
            crate::pool_backend::locate_in_pool(pool_id, pool_path),
            Message::PoolActionDone,
        ),
        Message::PoolActionDone(Ok(msg)) => {
            set_status(app, msg.clone(), false, false);
            let t1 = push_notice(app, NoticeSeverity::Success, msg);
            let t2 = Task::perform(crate::pool_backend::load_pools(), Message::PoolsLoaded);
            let t3 = if let Some(pid) = app.selected_pool_id.clone() {
                Task::perform(
                    crate::pool_backend::list_pooled_files(pid, "/".to_owned()),
                    Message::PooledFilesLoaded,
                )
            } else {
                Task::none()
            };
            Task::batch([t1, t2, t3])
        }
        Message::DuplicatesScanned(Err(err))
        | Message::PoolActionDone(Err(err))
        | Message::SyncActionDone(Err(err))
        | Message::VaultUnlocked(Err(err))
        | Message::VaultFileOpDone(Err(err))
        | Message::MediaStreamStarted(Err(err))
        | Message::MediaStreamStopped(Err(err)) => {
            set_status(app, err.clone(), true, false);
            push_notice(app, NoticeSeverity::Error, err)
        }
        Message::RefreshSync => Task::batch([
            Task::perform(crate::sync_backend::load_sync_pairs(), Message::SyncLoaded),
            Task::perform(
                crate::sync_backend::probe_rclone_status(),
                Message::RcloneStatusLoaded,
            ),
        ]),
        Message::RcloneStatusLoaded(label) => {
            app.rclone_status_label = label;
            Task::none()
        }
        Message::OpenScheduleModal(pair_id) => {
            if let Some(view) = app.sync_pairs.iter().find(|p| p.id == pair_id)
                && let Some(ref s) = view.schedule
            {
                app.sched_interval_secs = s.interval_secs.to_string();
                app.sched_watch_enabled = s.watch_enabled;
                app.sched_use_rclone =
                    s.engine_backend == drivequilt_sync::BackupEngineBackend::Rclone;
                app.sched_keep_versions = s.retention_keep_versions.to_string();
                app.sched_max_age_days = s.retention_max_age_days.to_string();
                app.sched_verify_after = s.verify_after_backup;
            }
            app.schedule_modal_pair = Some(pair_id);
            Task::none()
        }
        Message::CloseScheduleModal => {
            app.schedule_modal_pair = None;
            Task::none()
        }
        Message::SchedIntervalInput(s) => {
            app.sched_interval_secs = s;
            Task::none()
        }
        Message::SchedWatchToggled(on) => {
            app.sched_watch_enabled = on;
            Task::none()
        }
        Message::SchedRcloneToggled(on) => {
            app.sched_use_rclone = on;
            Task::none()
        }
        Message::SchedKeepInput(s) => {
            app.sched_keep_versions = s;
            Task::none()
        }
        Message::SchedMaxAgeInput(s) => {
            app.sched_max_age_days = s;
            Task::none()
        }
        Message::SchedVerifyToggled(on) => {
            app.sched_verify_after = on;
            Task::none()
        }
        Message::SaveScheduleSubmit => {
            let Some(pair_id) = app.schedule_modal_pair.take() else {
                return Task::none();
            };
            let interval = app
                .sched_interval_secs
                .trim()
                .parse::<u64>()
                .unwrap_or(3600);
            let keep = app.sched_keep_versions.trim().parse::<u32>().unwrap_or(7);
            let max_age = app.sched_max_age_days.trim().parse::<u32>().unwrap_or(30);
            Task::perform(
                crate::sync_backend::save_backup_schedule(
                    pair_id,
                    interval,
                    app.sched_watch_enabled,
                    30,
                    app.sched_use_rclone,
                    keep,
                    max_age,
                    app.sched_verify_after,
                ),
                Message::SyncActionDone,
            )
        }
        Message::CreateSnapshot(pair_id) => {
            set_status(
                app,
                format!("Capturing snapshot for '{pair_id}'…"),
                false,
                true,
            );
            Task::perform(
                crate::sync_backend::create_pair_snapshot(pair_id),
                Message::SyncActionDone,
            )
        }
        Message::VerifySnapshot(snapshot_id) => {
            set_status(
                app,
                "Verifying snapshot integrity with BLAKE3…".to_owned(),
                false,
                true,
            );
            Task::perform(
                crate::sync_backend::verify_pair_snapshot(snapshot_id),
                Message::SyncActionDone,
            )
        }
        Message::PruneSnapshots(pair_id) => Task::perform(
            crate::sync_backend::prune_pair_snapshots(pair_id),
            Message::SyncActionDone,
        ),
        Message::OpenRestoreModal(snapshot_id) => {
            app.restore_modal_snapshot = Some(snapshot_id);
            Task::none()
        }
        Message::CloseRestoreModal => {
            app.restore_modal_snapshot = None;
            Task::none()
        }
        Message::RestoreTargetInput(s) => {
            app.restore_target_dir = s;
            Task::none()
        }
        Message::BrowseRestoreTarget => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose Destination Folder for Restore")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::RestoreTargetPicked,
        ),
        Message::RestoreTargetPicked(Some(p)) => {
            app.restore_target_dir = p.display().to_string();
            Task::none()
        }
        Message::RestoreFilterInput(s) => {
            app.restore_path_filter = s;
            Task::none()
        }
        Message::RestoreConflictInput(s) => {
            app.restore_conflict_mode = s;
            Task::none()
        }
        Message::RestorePreviewSubmit => {
            let Some(snapshot_id) = app.restore_modal_snapshot.clone() else {
                return Task::none();
            };
            let target = PathBuf::from(app.restore_target_dir.trim());
            Task::perform(
                crate::sync_backend::run_snapshot_restore(
                    snapshot_id,
                    target,
                    app.restore_path_filter.clone(),
                    app.restore_conflict_mode.clone(),
                    true,
                ),
                Message::SyncActionDone,
            )
        }
        Message::RestoreExecuteSubmit => {
            let Some(snapshot_id) = app.restore_modal_snapshot.take() else {
                return Task::none();
            };
            let target = PathBuf::from(app.restore_target_dir.trim());
            set_status(
                app,
                "Restoring verified snapshot files…".to_owned(),
                false,
                true,
            );
            Task::perform(
                crate::sync_backend::run_snapshot_restore(
                    snapshot_id,
                    target,
                    app.restore_path_filter.clone(),
                    app.restore_conflict_mode.clone(),
                    false,
                ),
                Message::SyncActionDone,
            )
        }
        Message::WindowCloseRequested(id) => {
            if app.close_to_tray {
                crate::tray::ensure_created();
                window::minimize(id, true)
            } else {
                iced::exit()
            }
        }
        Message::ToggleCloseToTray(on) => {
            app.close_to_tray = on;
            if on {
                crate::tray::ensure_created();
            }
            save_prefs_task(app)
        }
        Message::ToggleProtectionPause => {
            let next = !crate::backup_service::is_paused();
            crate::backup_service::set_paused(next);
            set_status(
                app,
                if next {
                    "Automatic protection paused.".to_owned()
                } else {
                    "Automatic protection resumed.".to_owned()
                },
                false,
                false,
            );
            Task::none()
        }
        Message::DiscoverRcloneBackends => {
            app.rclone_catalog_error = None;
            set_status(app, "Discovering rclone backends…".to_owned(), false, true);
            Task::perform(
                crate::rclone_backend::discover_backends(),
                Message::RcloneBackendsLoaded,
            )
        }
        Message::RcloneBackendsLoaded(Ok(catalog)) => {
            app.rclone_catalog_error = None;
            if app.add_rclone_backend.is_empty()
                && let Some(first) = catalog.backends.first()
            {
                app.add_rclone_backend.clone_from(&first.name);
            }
            app.rclone_catalog = Some(catalog);
            set_status(
                app,
                "rclone backend catalogue loaded.".to_owned(),
                false,
                false,
            );
            Task::none()
        }
        Message::RcloneBackendsLoaded(Err(err)) => {
            app.rclone_catalog_error = Some(err.clone());
            push_notice(app, NoticeSeverity::Warning, err)
        }
        Message::RcloneFilterInput(s) => {
            app.rclone_filter = s;
            Task::none()
        }
        Message::RcloneIdInput(s) => {
            app.add_rclone_id = s;
            Task::none()
        }
        Message::RcloneNameInput(s) => {
            app.add_rclone_name = s;
            Task::none()
        }
        Message::RcloneBackendSelect(s) => {
            app.add_rclone_backend = s;
            Task::none()
        }
        Message::RcloneRootInput(s) => {
            app.add_rclone_root = s;
            Task::none()
        }
        Message::RcloneOptionsInput(s) => {
            app.add_rclone_options = s;
            Task::none()
        }
        Message::RcloneSecretKeyInput(s) => {
            app.add_rclone_secret_key = s;
            Task::none()
        }
        Message::RcloneSecretValInput(s) => {
            app.add_rclone_secret_val = s;
            Task::none()
        }
        Message::RcloneObscureToggled(on) => {
            app.add_rclone_obscure = on;
            Task::none()
        }
        Message::AddRcloneProvider => {
            let req = crate::rclone_backend::AddRcloneRequest {
                id: app.add_rclone_id.clone(),
                display_name: app.add_rclone_name.clone(),
                backend: app.add_rclone_backend.clone(),
                root: app.add_rclone_root.clone(),
                public_options_raw: app.add_rclone_options.clone(),
                secret_key_name: app.add_rclone_secret_key.clone(),
                secret_value: std::mem::take(&mut app.add_rclone_secret_val),
                obscure_passwords: app.add_rclone_obscure,
            };
            app.connect_modal = None;
            set_status(app, "Connecting rclone provider…".to_owned(), false, true);
            Task::perform(
                crate::rclone_backend::add_provider(req),
                Message::ActionDone,
            )
        }
        Message::OpenRcloneReconnect(id) => {
            app.rclone_reconnect_target = Some(id);
            app.add_rclone_secret_key.clear();
            app.add_rclone_secret_val.clear();
            Task::none()
        }
        Message::CloseRcloneReconnect => {
            app.rclone_reconnect_target = None;
            app.add_rclone_secret_val.clear();
            Task::none()
        }
        Message::SubmitRcloneReconnect => {
            let Some(target) = app.rclone_reconnect_target.clone() else {
                return Task::none();
            };
            let key = app.add_rclone_secret_key.clone();
            let val = std::mem::take(&mut app.add_rclone_secret_val);
            match crate::rclone_backend::reconnect_provider(&target, &key, val) {
                Ok(msg) => {
                    app.rclone_reconnect_target = None;
                    app.add_rclone_secret_key.clear();
                    Task::done(Message::ActionDone(Ok(msg)))
                }
                Err(err) => push_notice(app, NoticeSeverity::Warning, err),
            }
        }
        Message::QuickBackupBrowseFolder => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose Folder to Protect")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::QuickBackupFolderPicked,
        ),
        Message::QuickBackupFolderPicked(Some(p)) => {
            app.quick_backup_folder = p.display().to_string();
            Task::none()
        }
        Message::QuickBackupDestInput(s) => {
            app.quick_backup_dest = s;
            Task::none()
        }
        Message::QuickBackupIntervalSelect(secs) => {
            app.quick_backup_interval_secs = secs;
            Task::none()
        }
        Message::QuickBackupSubmit => {
            let folder = app.quick_backup_folder.trim().to_owned();
            let dest = app.quick_backup_dest.trim().to_owned();
            let interval = app.quick_backup_interval_secs;
            if folder.is_empty() || dest.is_empty() {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Pick both a local folder and a destination provider ID.".to_owned(),
                );
            }
            let slug = format!(
                "protect-{}",
                slugify_id(basename(&folder))
                    .chars()
                    .take(24)
                    .collect::<String>()
            );
            let name = format!("Protect {}", basename(&folder));
            set_status(
                app,
                format!("Creating automatic backup '{slug}'…"),
                false,
                true,
            );
            Task::perform(
                async move {
                    let msg = crate::sync_backend::create_sync_pair(
                        slug.clone(),
                        name,
                        PathBuf::from(folder),
                        dest,
                        "drivequilt-backups".to_owned(),
                        false,
                        "*.tmp, .git/".to_owned(),
                        "preserve".to_owned(),
                        20,
                    )
                    .await?;
                    let sched = crate::sync_backend::save_backup_schedule(
                        slug.clone(),
                        interval,
                        true,
                        30,
                        false,
                        7,
                        30,
                        true,
                    )
                    .await?;
                    let run = crate::sync_backend::run_sync_pair(
                        slug.clone(),
                        false,
                        tokio_util::sync::CancellationToken::new(),
                    )
                    .await?;
                    let snap = crate::sync_backend::create_pair_snapshot(slug).await?;
                    Ok::<String, String>(format!("{msg} {sched} {} {snap}", run.message))
                },
                Message::SyncActionDone,
            )
        }
        Message::SyncLoaded(Ok(pairs)) => {
            app.sync_pairs = pairs;
            Task::none()
        }
        Message::SyncLoaded(Err(err)) => push_notice(
            app,
            NoticeSeverity::Error,
            format!("Sync load failed: {err}"),
        ),
        Message::OpenCreateSyncModal => {
            app.create_sync_modal = true;
            Task::none()
        }
        Message::CloseCreateSyncModal => {
            app.create_sync_modal = false;
            Task::none()
        }
        Message::SyncIdInput(s) => {
            app.new_sync_id = s;
            Task::none()
        }
        Message::SyncNameInput(s) => {
            app.new_sync_name = s;
            Task::none()
        }
        Message::SyncLocalRootInput(s) => {
            app.new_sync_local_root = s;
            Task::none()
        }
        Message::BrowseSyncLocalRoot => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose Local Source Folder for Sync")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::SyncLocalRootPicked,
        ),
        Message::SyncLocalRootPicked(Some(path)) => {
            app.new_sync_local_root = path.display().to_string();
            Task::none()
        }
        Message::SyncLocalRootPicked(None)
        | Message::VaultDirPicked(None)
        | Message::RestoreTargetPicked(None)
        | Message::QuickBackupFolderPicked(None) => Task::none(),
        Message::SyncRemoteAccountInput(s) => {
            app.new_sync_remote_account = s;
            Task::none()
        }
        Message::SyncRemoteRootInput(s) => {
            app.new_sync_remote_root = s;
            Task::none()
        }
        Message::SyncIgnoreInput(s) => {
            app.new_sync_ignore = s;
            Task::none()
        }
        Message::SyncDeletePolicyInput(s) => {
            app.new_sync_delete_policy = s;
            Task::none()
        }
        Message::SyncGuardPctInput(s) => {
            app.new_sync_guard_pct = s;
            Task::none()
        }
        Message::SyncBidirectionalToggled(on) => {
            app.new_sync_bidirectional = on;
            Task::none()
        }
        Message::CreateSyncSubmit => {
            let id = app.new_sync_id.clone();
            let name = app.new_sync_name.clone();
            let local_root = PathBuf::from(app.new_sync_local_root.trim());
            let remote_account = app.new_sync_remote_account.clone();
            let remote_root = app.new_sync_remote_root.clone();
            let bidirectional = app.new_sync_bidirectional;
            let ignore_csv = app.new_sync_ignore.clone();
            let delete_policy = app.new_sync_delete_policy.clone();
            let guard_pct = app.new_sync_guard_pct.trim().parse::<u8>().unwrap_or(20);
            app.create_sync_modal = false;
            app.new_sync_id.clear();
            app.new_sync_name.clear();
            Task::perform(
                crate::sync_backend::create_sync_pair(
                    id,
                    name,
                    local_root,
                    remote_account,
                    remote_root,
                    bidirectional,
                    ignore_csv,
                    delete_policy,
                    guard_pct,
                ),
                Message::SyncActionDone,
            )
        }
        Message::PreviewSyncPair(id) => {
            let token = tokio_util::sync::CancellationToken::new();
            app.sync_cancel = Some(token.clone());
            set_status(app, format!("Previewing sync pair '{id}'…"), false, true);
            Task::perform(
                crate::sync_backend::run_sync_pair(id, true, token),
                Message::SyncRunFinished,
            )
        }
        Message::RunSyncPair(id) => {
            let token = tokio_util::sync::CancellationToken::new();
            app.sync_cancel = Some(token.clone());
            set_status(app, format!("Running sync pair '{id}'…"), false, true);
            Task::perform(
                crate::sync_backend::run_sync_pair(id, false, token),
                Message::SyncRunFinished,
            )
        }
        Message::CancelActiveSync => {
            if let Some(tok) = app.sync_cancel.take() {
                tok.cancel();
                set_status(app, "Cancelling active sync…".to_owned(), false, true);
            }
            Task::none()
        }
        Message::SyncRunFinished(Ok(outcome)) => {
            app.sync_cancel = None;
            if outcome.preview_actions.is_empty() {
                app.sync_previews.remove(&outcome.pair_id);
            } else {
                app.sync_previews
                    .insert(outcome.pair_id, outcome.preview_actions);
            }
            set_status(app, outcome.message.clone(), false, false);
            Task::batch([
                push_notice(app, NoticeSeverity::Success, outcome.message),
                Task::perform(crate::sync_backend::load_sync_pairs(), Message::SyncLoaded),
            ])
        }
        Message::SyncRunFinished(Err(err)) => {
            app.sync_cancel = None;
            set_status(app, err.clone(), true, false);
            push_notice(app, NoticeSeverity::Error, err)
        }
        Message::ToggleSyncPairEnabled(id, enabled) => Task::perform(
            crate::sync_backend::set_sync_pair_enabled(id, enabled),
            Message::SyncActionDone,
        ),
        Message::ResolveSyncConflict(pair_id, conflict_id, mode) => Task::perform(
            crate::sync_backend::resolve_sync_conflict(pair_id, conflict_id, mode),
            Message::SyncActionDone,
        ),
        Message::DeleteSyncPair(id) => Task::perform(
            crate::sync_backend::delete_sync_pair(id),
            Message::SyncActionDone,
        ),
        Message::SyncActionDone(Ok(msg)) => {
            set_status(app, msg.clone(), false, false);
            Task::batch([
                push_notice(app, NoticeSeverity::Success, msg),
                Task::perform(crate::sync_backend::load_sync_pairs(), Message::SyncLoaded),
            ])
        }
        Message::VaultDirInput(s) => {
            app.vault_dir_input = s;
            Task::none()
        }
        Message::VaultBrowseDir => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose Vault Folder")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::VaultDirPicked,
        ),
        Message::VaultDirPicked(Some(p)) => {
            app.vault_dir_input = p.display().to_string();
            Task::none()
        }
        Message::VaultSecretInput(s) => {
            app.vault_secret_input = s;
            Task::none()
        }
        Message::VaultOldPassphraseInput(s) => {
            app.vault_old_passphrase = s;
            Task::none()
        }
        Message::VaultNewPassphraseInput(s) => {
            app.vault_new_passphrase = s;
            Task::none()
        }
        Message::VaultUploadProviderInput(s) => {
            app.vault_upload_provider = s;
            Task::none()
        }
        Message::VaultRotatePassphrase => {
            let Some(vault_dir) = app.vault_status.as_ref().map(|s| s.vault_dir.clone()) else {
                return Task::none();
            };
            let old_pw = std::mem::take(&mut app.vault_old_passphrase);
            let new_pw = std::mem::take(&mut app.vault_new_passphrase);
            Task::perform(
                crate::vault_backend::change_vault_passphrase(vault_dir, old_pw, new_pw),
                Message::VaultUnlocked,
            )
        }
        Message::VaultUploadEncrypted(enc_path) => {
            let target = app.vault_upload_provider.trim().to_owned();
            if target.is_empty() {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Enter a target connected provider ID first.".to_owned(),
                );
            }
            Task::perform(
                crate::vault_backend::upload_encrypted_to_provider(enc_path, target),
                Message::VaultFileOpDone,
            )
        }
        Message::RenameInput(s) => {
            app.rename_input = s;
            Task::none()
        }
        Message::RenameEntrySubmit(src_vp) => {
            let new_name = std::mem::take(&mut app.rename_input);
            Task::perform(
                backend::rename_virtual_entry(src_vp, new_name),
                Message::ActionDone,
            )
        }
        Message::VaultUseRecoveryToggled(on) => {
            app.vault_use_recovery = on;
            Task::none()
        }
        Message::VaultCreateSubmit => {
            let dir = PathBuf::from(app.vault_dir_input.trim());
            let secret = std::mem::take(&mut app.vault_secret_input);
            Task::perform(
                crate::vault_backend::create_vault(dir, secret),
                Message::VaultUnlocked,
            )
        }
        Message::VaultUnlockSubmit => {
            let dir = PathBuf::from(app.vault_dir_input.trim());
            let secret = std::mem::take(&mut app.vault_secret_input);
            let use_rk = app.vault_use_recovery;
            Task::perform(
                crate::vault_backend::unlock_vault(dir, secret, use_rk),
                Message::VaultUnlocked,
            )
        }
        Message::VaultUnlocked(Ok(res)) => {
            app.vault_handle = Some(res.vault);
            app.vault_status = Some(res.status);
            app.vault_recovery_once = res.recovery_key_once;
            set_status(app, "Encryption vault unlocked.".to_owned(), false, false);
            push_notice(
                app,
                NoticeSeverity::Success,
                "Encryption vault unlocked.".to_owned(),
            )
        }
        Message::VaultLock => {
            app.vault_handle = None;
            app.vault_status = None;
            app.vault_recovery_once = None;
            app.vault_secret_input.clear();
            set_status(
                app,
                "Vault locked and keys zeroized.".to_owned(),
                false,
                false,
            );
            push_notice(
                app,
                NoticeSeverity::Info,
                "Vault locked and keys cleared from memory.".to_owned(),
            )
        }
        Message::VaultDismissRecovery => {
            app.vault_recovery_once = None;
            Task::none()
        }
        Message::VaultEncryptPick => {
            let Some(vault) = app.vault_handle.clone() else {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Unlock the vault before encrypting files.".to_owned(),
                );
            };
            let Some(vault_dir) = app.vault_status.as_ref().map(|s| s.vault_dir.clone()) else {
                return Task::none();
            };
            Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Choose File to Encrypt into Vault")
                        .pick_file()
                        .await;
                    let Some(handle) = picked else {
                        return Err("Encryption cancelled.".to_owned());
                    };
                    crate::vault_backend::encrypt_file_into_vault(
                        vault,
                        vault_dir,
                        handle.path().to_path_buf(),
                    )
                    .await
                },
                Message::VaultEncryptDone,
            )
        }
        Message::VaultEncryptDone(Ok((msg, status))) => {
            app.vault_status = Some(status);
            set_status(app, msg.clone(), false, false);
            push_notice(app, NoticeSeverity::Success, msg)
        }
        Message::VaultEncryptDone(Err(err)) => {
            if err == "Encryption cancelled." {
                return Task::none();
            }
            set_status(app, err.clone(), true, false);
            push_notice(app, NoticeSeverity::Error, err)
        }
        Message::VaultVerifyFile(path) => {
            let Some(vault) = app.vault_handle.clone() else {
                return Task::none();
            };
            Task::perform(
                crate::vault_backend::verify_vault_file(vault, path),
                Message::VaultFileOpDone,
            )
        }
        Message::VaultDecryptPick(enc_path, name) => {
            let Some(vault) = app.vault_handle.clone() else {
                return Task::none();
            };
            let suggested = name.strip_suffix(".dqenc").unwrap_or(&name).to_owned();
            Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Save Decrypted File As")
                        .set_file_name(&suggested)
                        .save_file()
                        .await;
                    let Some(handle) = picked else {
                        return Ok("Decryption cancelled.".to_owned());
                    };
                    crate::vault_backend::decrypt_vault_file(
                        vault,
                        enc_path,
                        handle.path().to_path_buf(),
                    )
                    .await
                },
                Message::VaultFileOpDone,
            )
        }
        Message::VaultFileOpDone(Ok(msg)) => {
            set_status(app, msg.clone(), false, false);
            push_notice(app, NoticeSeverity::Success, msg)
        }
        Message::StartMediaStream(vp) => {
            set_status(
                app,
                "Starting loopback media stream…".to_owned(),
                false,
                true,
            );
            Task::perform(backend::start_media_stream(vp), Message::MediaStreamStarted)
        }
        Message::MediaStreamStarted(Ok(stream)) => {
            let msg = format!(
                "Streaming '{}' on {} (loopback, token-authenticated).",
                stream.virtual_path, stream.bind_addr
            );
            app.active_stream = Some(stream);
            set_status(app, msg.clone(), false, false);
            push_notice(app, NoticeSeverity::Success, msg)
        }
        Message::StopMediaStream => {
            let Some(stream) = app.active_stream.take() else {
                return Task::none();
            };
            Task::perform(
                backend::stop_media_stream(stream),
                Message::MediaStreamStopped,
            )
        }
        Message::MediaStreamStopped(Ok(msg)) => {
            set_status(app, msg.clone(), false, false);
            push_notice(app, NoticeSeverity::Info, msg)
        }
        Message::ExecuteDeleteRecycle => {
            let Some(ConfirmDialog::DeleteEntries(entries)) = app.confirm_dialog.take() else {
                return Task::none();
            };
            app.selected_paths.clear();
            app.active_entry = None;
            app.file_preview = None;
            let targets: Vec<(String, bool)> = entries
                .into_iter()
                .map(|e| (e.virtual_path, e.is_dir))
                .collect();
            set_status(
                app,
                format!("Moving {} item(s) to Recycle Bin…", targets.len()),
                false,
                true,
            );
            Task::perform(
                crate::native_backend::delete_entries_smart(targets, true),
                Message::ActionDone,
            )
        }
        Message::OpenBulkRename(entries) => {
            let existing_siblings: Vec<String> = app
                .explorer_entries
                .iter()
                .filter(|e| !entries.iter().any(|s| s.virtual_path == e.virtual_path))
                .map(|e| e.name.clone())
                .collect();
            let items: Vec<drivequilt_native_ops::RenameItem> = entries
                .iter()
                .map(|e| {
                    drivequilt_native_ops::RenameItem::new(
                        e.name.clone(),
                        e.is_dir,
                        e.modified_at.unwrap_or(0),
                    )
                })
                .collect();
            app.bulk_rename = crate::views::bulk_rename::BulkRenameState {
                open: true,
                dir_virtual_path: app.current_path.clone(),
                items,
                existing_siblings,
                ..crate::views::bulk_rename::BulkRenameState::default()
            };
            Task::none()
        }
        Message::CloseBulkRename => {
            app.bulk_rename.open = false;
            Task::none()
        }
        Message::BulkRenameModeChanged(m) => {
            app.bulk_rename.mode_kind = m;
            Task::none()
        }
        Message::BulkRenameFindChanged(v) => {
            app.bulk_rename.find = v;
            Task::none()
        }
        Message::BulkRenameReplaceChanged(v) => {
            app.bulk_rename.replace = v;
            Task::none()
        }
        Message::BulkRenameToggleIgnoreCase(v) => {
            app.bulk_rename.flags.case_insensitive = v;
            Task::none()
        }
        Message::BulkRenameToggleRegex(v) => {
            app.bulk_rename.flags.use_regex = v;
            Task::none()
        }
        Message::BulkRenameToggleIncludeExt(v) => {
            app.bulk_rename.flags.include_ext = v;
            Task::none()
        }
        Message::BulkRenamePatternChanged(v) => {
            app.bulk_rename.pattern = v;
            Task::none()
        }
        Message::BulkRenamePrefixChanged(v) => {
            app.bulk_rename.prefix = v;
            Task::none()
        }
        Message::BulkRenameSuffixChanged(v) => {
            app.bulk_rename.suffix = v;
            Task::none()
        }
        Message::BulkRenameCaseChanged(c) => {
            app.bulk_rename.case_kind = c;
            Task::none()
        }
        Message::ApplyBulkRename => {
            let preview = app.bulk_rename.preview();
            let mut pairs = Vec::new();
            for (old, res) in preview {
                match res {
                    Ok(new) => pairs.push((old, new)),
                    Err(e) => {
                        return push_notice(
                            app,
                            NoticeSeverity::Error,
                            format!("Rename error: {e}"),
                        );
                    }
                }
            }
            app.bulk_rename.busy = true;
            let dir_vp = app.bulk_rename.dir_virtual_path.clone();
            Task::perform(
                crate::native_backend::execute_bulk_rename(dir_vp, pairs),
                Message::BulkRenameDone,
            )
        }
        Message::BulkRenameDone(res) => {
            app.bulk_rename.busy = false;
            match res {
                Ok((msg, undo)) => {
                    app.bulk_rename.open = false;
                    app.last_rename_undo = (!undo.is_empty()).then_some(undo);
                    app.selected_paths.clear();
                    set_status(app, msg.clone(), false, false);
                    let notice = push_notice(app, NoticeSeverity::Success, msg);
                    let refresh = navigate_to(app, app.current_path.clone());
                    Task::batch([notice, refresh])
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    push_notice(app, NoticeSeverity::Error, err)
                }
            }
        }
        Message::UndoBulkRename => {
            let Some(pairs) = app.last_rename_undo.take() else {
                return Task::none();
            };
            set_status(app, "Undoing last bulk rename…", false, true);
            Task::perform(
                crate::native_backend::execute_undo_rename(pairs),
                Message::ActionDone,
            )
        }
        Message::ExtractArchive(vp) => {
            app.archive_browser.open = false;
            set_status(app, format!("Extracting '{vp}'…"), false, true);
            Task::perform(
                crate::native_backend::extract_local_archive(vp),
                Message::ActionDone,
            )
        }
        Message::OpenArchiveBrowser(vp) => {
            app.context_menu_entry = None;
            app.archive_browser = crate::views::archive_browser::ArchiveBrowserState {
                open: true,
                virtual_path: vp.clone(),
                loading: true,
                editable: false,
                busy: false,
                new_folder_name: String::new(),
                entries: Vec::new(),
                error: None,
            };
            Task::perform(
                crate::native_backend::list_archive_entries(vp),
                Message::ArchiveEntriesLoaded,
            )
        }
        Message::ArchiveEntriesLoaded(res) => {
            app.archive_browser.loading = false;
            app.archive_browser.busy = false;
            match res {
                Ok((entries, editable)) => {
                    app.archive_browser.entries = entries;
                    app.archive_browser.editable = editable;
                    app.archive_browser.error = None;
                }
                Err(e) => {
                    app.archive_browser.error = Some(e);
                }
            }
            Task::none()
        }
        Message::CloseArchiveBrowser => {
            app.archive_browser.open = false;
            Task::none()
        }
        Message::ArchiveNewFolderInput(s) => {
            app.archive_browser.new_folder_name = s;
            Task::none()
        }
        Message::ArchiveCreateDir => {
            let name = app.archive_browser.new_folder_name.trim().to_owned();
            if name.is_empty() || app.archive_browser.busy {
                return Task::none();
            }
            app.archive_browser.busy = true;
            app.archive_browser.new_folder_name.clear();
            let vp = app.archive_browser.virtual_path.clone();
            Task::perform(
                crate::native_backend::create_local_archive_dir(vp, name),
                Message::ArchiveEditDone,
            )
        }
        Message::ArchiveAddFile => {
            if app.archive_browser.busy {
                return Task::none();
            }
            app.archive_browser.busy = true;
            let vp = app.archive_browser.virtual_path.clone();
            Task::perform(
                crate::native_backend::add_local_file_to_archive(vp),
                Message::ArchiveEditDone,
            )
        }
        Message::ArchiveDeleteEntry(inner) => {
            if app.archive_browser.busy {
                return Task::none();
            }
            app.archive_browser.busy = true;
            let vp = app.archive_browser.virtual_path.clone();
            Task::perform(
                crate::native_backend::delete_local_archive_entry(vp, inner),
                Message::ArchiveEditDone,
            )
        }
        Message::ArchiveEditDone(res) => {
            app.archive_browser.busy = false;
            match res {
                Ok(msg) => {
                    let vp = app.archive_browser.virtual_path.clone();
                    app.archive_browser.loading = true;
                    set_status(app, msg.clone(), false, false);
                    let refresh = Task::perform(
                        crate::native_backend::list_archive_entries(vp),
                        Message::ArchiveEntriesLoaded,
                    );
                    Task::batch([refresh, push_notice(app, NoticeSeverity::Success, msg)])
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    push_notice(app, NoticeSeverity::Error, err)
                }
            }
        }
        Message::CompressSelectedZip(entries) => {
            let paths: Vec<String> = entries.into_iter().map(|e| e.virtual_path).collect();
            let dir_vp = app.current_path.clone();
            set_status(app, "Creating ZIP archive…", false, true);
            Task::perform(
                crate::native_backend::create_zip_from_selection(dir_vp, paths),
                Message::ActionDone,
            )
        }
        Message::CompressSelectedFormat(entries, format) => {
            let paths: Vec<String> = entries.into_iter().map(|e| e.virtual_path).collect();
            let dir_vp = app.current_path.clone();
            set_status(app, format!("Creating {format:?} archive…"), false, true);
            Task::perform(
                crate::native_backend::create_archive_from_selection(dir_vp, paths, format),
                Message::ActionDone,
            )
        }
        Message::ComputeEntryHash(vp) => {
            app.active_entry_hash_loading = true;
            app.active_entry_hash = None;
            set_status(
                app,
                format!("Computing BLAKE3 checksum for '{vp}'…"),
                false,
                true,
            );
            Task::perform(
                crate::native_backend::compute_local_blake3_hash(vp),
                Message::EntryHashLoaded,
            )
        }
        Message::EntryHashLoaded(res) => {
            app.active_entry_hash_loading = false;
            match res {
                Ok((vp, len, hex)) => {
                    let short = hex.get(..16).unwrap_or(&hex);
                    set_status(
                        app,
                        format!("BLAKE3 ready: {short}… ({len} bytes)"),
                        false,
                        false,
                    );
                    app.active_entry_hash = Some((vp, len, hex));
                    Task::none()
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    push_notice(app, NoticeSeverity::Error, err)
                }
            }
        }
        Message::AnalyzeFolderVirtual(vp) => {
            let Some(os_path) = crate::native_backend::resolve_local_os_path_for_watch(&vp) else {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Native disk analysis is available for local storage folders.".to_owned(),
                );
            };
            app.active_tab = NavTab::Analytics;
            app.context_menu_entry = None;
            update(app, Message::AnalyzePath(os_path))
        }
        Message::GlintStartupLoaded(summary) => {
            app.glint_startup = Some(summary);
            Task::none()
        }
        Message::ToggleDualPane => {
            app.dual_pane_enabled = !app.dual_pane_enabled;
            if app.dual_pane_enabled {
                app.details_panel_open = false;
            }
            let save = save_prefs_task(app);
            if app.dual_pane_enabled && app.secondary_pane.entries.is_empty() {
                app.secondary_pane.loading = true;
                let target = app.secondary_pane.current_path.clone();
                let load = Task::perform(
                    backend::list_virtual_dir(target),
                    Message::SecondaryListingLoaded,
                );
                return Task::batch([save, load]);
            }
            save
        }
        Message::FocusPane(idx) => {
            app.active_pane = idx.min(1);
            Task::none()
        }
        Message::SecondaryNavigateBack => {
            let Some(prev) = app.secondary_pane.nav_back.pop() else {
                return Task::none();
            };
            app.secondary_pane
                .nav_forward
                .push(app.secondary_pane.current_path.clone());
            app.secondary_pane.set_active_path(&prev);
            Task::perform(
                backend::list_virtual_dir(prev),
                Message::SecondaryListingLoaded,
            )
        }
        Message::SecondaryNavigateForward => {
            let Some(next) = app.secondary_pane.nav_forward.pop() else {
                return Task::none();
            };
            app.secondary_pane
                .nav_back
                .push(app.secondary_pane.current_path.clone());
            app.secondary_pane.set_active_path(&next);
            Task::perform(
                backend::list_virtual_dir(next),
                Message::SecondaryListingLoaded,
            )
        }
        Message::SecondaryNavigateUp => {
            let parent = parent_explorer_path(&app.secondary_pane.current_path);
            app.secondary_pane.begin_navigate(&parent);
            Task::perform(
                backend::list_virtual_dir(parent),
                Message::SecondaryListingLoaded,
            )
        }
        Message::SecondaryRefresh => {
            let p = app.secondary_pane.current_path.clone();
            app.secondary_pane.loading = true;
            Task::perform(
                backend::list_virtual_dir(p),
                Message::SecondaryListingLoaded,
            )
        }
        Message::SecondaryListingLoaded(res) => {
            app.secondary_pane.loading = false;
            match res {
                Ok(mut listing) => {
                    sort_entries(
                        &mut listing.entries,
                        app.secondary_pane.sort_col,
                        app.secondary_pane.sort_dir,
                    );
                    app.secondary_pane.current_path = listing.path;
                    app.secondary_pane.offline = listing.is_offline_cache;
                    app.secondary_pane.entries = listing.entries;
                    app.secondary_pane.scroll_y = 0.0;
                    Task::none()
                }
                Err(err) => push_notice(app, NoticeSeverity::Error, err),
            }
        }
        Message::SecondaryToggleSort(col) => {
            if app.secondary_pane.sort_col == col {
                app.secondary_pane.sort_dir = if app.secondary_pane.sort_dir == SortDir::Asc {
                    SortDir::Desc
                } else {
                    SortDir::Asc
                };
            } else {
                app.secondary_pane.sort_col = col;
                app.secondary_pane.sort_dir = SortDir::Asc;
            }
            sort_entries(
                &mut app.secondary_pane.entries,
                app.secondary_pane.sort_col,
                app.secondary_pane.sort_dir,
            );
            Task::none()
        }
        Message::SecondaryScrolled(vp) => {
            app.secondary_pane.scroll_y = vp.absolute_offset().y;
            Task::none()
        }
        Message::SecondaryClickEntry(entry) => {
            app.active_pane = 1;
            if entry.is_dir {
                app.secondary_pane.begin_navigate(&entry.virtual_path);
                let target = entry.virtual_path;
                return Task::perform(
                    backend::list_virtual_dir(target),
                    Message::SecondaryListingLoaded,
                );
            }
            if app
                .secondary_pane
                .selected_paths
                .contains(&entry.virtual_path)
            {
                app.secondary_pane
                    .selected_paths
                    .remove(&entry.virtual_path);
            } else {
                app.secondary_pane.selected_paths.insert(entry.virtual_path);
            }
            Task::none()
        }
        Message::SecondaryToggleSelect(entry) => {
            app.active_pane = 1;
            if app
                .secondary_pane
                .selected_paths
                .contains(&entry.virtual_path)
            {
                app.secondary_pane
                    .selected_paths
                    .remove(&entry.virtual_path);
            } else {
                app.secondary_pane.selected_paths.insert(entry.virtual_path);
            }
            Task::none()
        }
        Message::SecondarySelectAll => {
            if app.secondary_pane.selected_paths.len() == app.secondary_pane.entries.len() {
                app.secondary_pane.selected_paths.clear();
            } else {
                app.secondary_pane.selected_paths = app
                    .secondary_pane
                    .entries
                    .iter()
                    .map(|e| e.virtual_path.clone())
                    .collect();
            }
            Task::none()
        }
        Message::SecondaryNewTab => {
            app.secondary_pane.new_tab();
            Task::none()
        }
        Message::SecondarySwitchTab(idx) => {
            if let Some(target) = app.secondary_pane.switch_tab(idx) {
                return Task::perform(
                    backend::list_virtual_dir(target),
                    Message::SecondaryListingLoaded,
                );
            }
            Task::none()
        }
        Message::SecondaryCloseTab(idx) => {
            if let Some(target) = app.secondary_pane.close_tab(idx) {
                return Task::perform(
                    backend::list_virtual_dir(target),
                    Message::SecondaryListingLoaded,
                );
            }
            Task::none()
        }
        Message::CrossPaneTransfer {
            from_secondary,
            move_op,
        } => {
            let (sources, dst_dir, dst_offline): (Vec<String>, String, bool) = if from_secondary {
                (
                    app.secondary_pane.selected_paths.iter().cloned().collect(),
                    app.current_path.clone(),
                    app.explorer_offline,
                )
            } else {
                (
                    app.selected_paths.iter().cloned().collect(),
                    app.secondary_pane.current_path.clone(),
                    app.secondary_pane.offline,
                )
            };
            if sources.is_empty() {
                return push_notice(
                    app,
                    NoticeSeverity::Info,
                    "Select one or more items in the source pane first.".to_owned(),
                );
            }
            if dst_dir == "/" || dst_offline {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Open an online destination folder in the target pane first.".to_owned(),
                );
            }
            let op = if move_op {
                TransferOpKind::Move
            } else {
                TransferOpKind::Copy
            };
            let dst_base = dst_dir.trim_end_matches('/');
            let pairs: Vec<(String, String)> = sources
                .into_iter()
                .map(|src| {
                    let dst = format!("{dst_base}/{}", basename(&src));
                    (src, dst)
                })
                .collect();
            let verb = if move_op { "moving" } else { "copying" };
            set_status(app, format!("Queueing cross-pane {verb}…"), false, true);
            Task::perform(backend::enqueue_transfer_batch(op, pairs), |result| {
                Message::TransferBatchQueued {
                    result,
                    clear_clipboard: false,
                }
            })
        }
        Message::OpenRecycleBin => {
            app.active_tab = NavTab::RecycleBin;
            app.context_menu_entry = None;
            app.notifications_open = false;
            app.recycle_bin.open = true;
            app.recycle_bin.loading = true;
            app.recycle_bin.error = None;
            let vp = app.current_path.clone();
            Task::perform(
                crate::native_backend::load_local_recycle_bin(vp),
                Message::RecycleBinLoaded,
            )
        }
        Message::RecycleBinLoaded(res) => {
            app.recycle_bin.loading = false;
            match res {
                Ok((label, items)) => {
                    app.recycle_bin.drive_label = label;
                    app.recycle_bin.items = items;
                    app.recycle_bin.error = None;
                    if let Some(ref sel) = app.recycle_bin.selected_info_path
                        && !app.recycle_bin.items.iter().any(|i| &i.info_path == sel)
                    {
                        app.recycle_bin.selected_info_path = None;
                    }
                }
                Err(e) => {
                    app.recycle_bin.error = Some(e);
                }
            }
            Task::none()
        }
        Message::CloseRecycleBin => {
            app.recycle_bin.open = false;
            if app.active_tab == NavTab::RecycleBin {
                app.active_tab = NavTab::Home;
            }
            Task::none()
        }
        Message::SelectRecycleItem(info_path) => {
            app.recycle_bin.selected_info_path = Some(info_path);
            Task::none()
        }
        Message::RecycleSearchInput(q) => {
            app.recycle_bin.search = q;
            Task::none()
        }
        Message::CycleRecycleGroupBy => {
            app.recycle_bin.group_by = app.recycle_bin.group_by.next();
            Task::none()
        }
        Message::RequestDeleteRecycleItem(item) => {
            app.confirm_dialog = Some(ConfirmDialog::DeleteRecycleItem(item));
            Task::none()
        }
        Message::RequestEmptyRecycleBin => {
            if !app.recycle_bin.items.is_empty() {
                app.confirm_dialog = Some(ConfirmDialog::EmptyRecycleBin {
                    drive_label: app.recycle_bin.drive_label.clone(),
                    item_count: app.recycle_bin.items.len(),
                });
            }
            Task::none()
        }
        Message::RestoreRecycleItem(item) => {
            set_status(app, "Restoring recycled item…", false, true);
            Task::perform(
                crate::native_backend::restore_local_recycle_item(item),
                Message::RecycleRestored,
            )
        }
        Message::RecycleRestored(res) => match res {
            Ok(msg) => {
                set_status(app, msg.clone(), false, false);
                let notice = push_notice(app, NoticeSeverity::Success, msg);
                let reload_bin = Task::perform(
                    crate::native_backend::load_local_recycle_bin(app.current_path.clone()),
                    Message::RecycleBinLoaded,
                );
                let reload_dir = Task::perform(
                    backend::list_virtual_dir(app.current_path.clone()),
                    Message::ListingLoaded,
                );
                Task::batch([notice, reload_bin, reload_dir])
            }
            Err(err) => {
                set_status(app, err.clone(), true, false);
                push_notice(app, NoticeSeverity::Error, err)
            }
        },
        Message::DownloadUrlInput(v) => {
            app.downloads.url_input = v;
            Task::none()
        }
        Message::SetDownloadConnections(n) => {
            app.downloads.connections = n.clamp(1, 8);
            Task::none()
        }
        Message::PickDownloadFolder => {
            let cur = app.downloads.dest_dir.clone();
            Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_directory(cur)
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::DownloadFolderPicked,
            )
        }
        Message::DownloadFolderPicked(opt) => {
            if let Some(dir) = opt {
                app.downloads.dest_dir = dir.to_string_lossy().into_owned();
            }
            Task::none()
        }
        Message::StartDownload => {
            let url =
                match crate::downloads_backend::validate_download_url(&app.downloads.url_input) {
                    Ok(u) => u,
                    Err(err) => return push_notice(app, NoticeSeverity::Error, err),
                };
            let id = app.downloads.next_id;
            app.downloads.next_id += 1;
            let filename = crate::downloads_backend::filename_from_url(&url);
            let item = crate::downloads_backend::DownloadItem {
                id,
                url,
                filename: filename.clone(),
                dest_dir: app.downloads.dest_dir.clone(),
                total_bytes: None,
                downloaded_bytes: 0,
                speed_bps: 0.0,
                connections: app.downloads.connections,
                supports_ranges: false,
                status: crate::downloads_backend::DownloadStatus::Downloading,
                error: None,
                blake3_hex: None,
                created_at_ms: now_epoch_ms(),
            };
            app.downloads.url_input.clear();
            app.downloads.items.push(item.clone());
            crate::downloads_backend::save_history(&app.downloads.items);
            let ctrl = crate::downloads_backend::DownloadControl::default();
            app.download_controls.insert(id, ctrl.clone());
            set_status(app, format!("Downloading {filename}…"), false, true);
            Task::perform(
                crate::downloads_backend::run_download(item, ctrl),
                Message::DownloadFinished,
            )
        }
        Message::DownloadFinished(prog) => {
            app.download_controls.remove(&prog.id);
            let mut msg_opt = None;
            if let Some(it) = app.downloads.items.iter_mut().find(|i| i.id == prog.id) {
                it.total_bytes = prog.total_bytes;
                it.downloaded_bytes = prog.downloaded_bytes;
                it.speed_bps = prog.speed_bps;
                it.supports_ranges = prog.supports_ranges;
                it.status = prog.status;
                it.error.clone_from(&prog.error);
                it.blake3_hex.clone_from(&prog.blake3_hex);
                msg_opt = Some((it.filename.clone(), prog.status, prog.error));
            }
            crate::downloads_backend::save_history(&app.downloads.items);
            if let Some((name, status, err)) = msg_opt {
                match status {
                    crate::downloads_backend::DownloadStatus::Completed => {
                        let m = format!("Downloaded '{name}' via QuiltFetch.");
                        set_status(app, m.clone(), false, false);
                        return push_notice(app, NoticeSeverity::Success, m);
                    }
                    crate::downloads_backend::DownloadStatus::Cancelled => {
                        let m = format!("Cancelled download '{name}'.");
                        set_status(app, m.clone(), false, false);
                        return push_notice(app, NoticeSeverity::Info, m);
                    }
                    _ => {
                        let m = err.unwrap_or_else(|| format!("Download failed: {name}"));
                        set_status(app, m.clone(), true, false);
                        return push_notice(app, NoticeSeverity::Error, m);
                    }
                }
            }
            Task::none()
        }
        Message::CancelDownload(id) => {
            if let Some(ctrl) = app.download_controls.get(&id) {
                ctrl.cancelled
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            Task::none()
        }
        Message::RemoveDownload(id) => {
            if let Some(ctrl) = app.download_controls.remove(&id) {
                ctrl.cancelled
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            app.downloads.items.retain(|i| i.id != id);
            crate::downloads_backend::save_history(&app.downloads.items);
            Task::none()
        }
        Message::OpenDownloadFile(id) => {
            if let Some(it) = app.downloads.items.iter().find(|i| i.id == id) {
                let p = it.dest_path();
                if let Err(e) = open::that(&p) {
                    return push_notice(
                        app,
                        NoticeSeverity::Error,
                        format!("Could not open '{}': {e}", p.display()),
                    );
                }
            }
            Task::none()
        }
        Message::ClearFinishedDownloads => {
            app.downloads.items.retain(|i| {
                !matches!(
                    i.status,
                    crate::downloads_backend::DownloadStatus::Completed
                        | crate::downloads_backend::DownloadStatus::Cancelled
                        | crate::downloads_backend::DownloadStatus::Failed
                )
            });
            crate::downloads_backend::save_history(&app.downloads.items);
            Task::none()
        }
        Message::WatcherTick => {
            let mut tasks = Vec::new();
            // 0. Poll optional system tray menu actions and update live status.
            #[cfg(windows)]
            {
                let paused = crate::backup_service::is_paused();
                let bsvc_now = crate::backup_service::status_snapshot();
                let tray_label = if paused {
                    "Status: Protection Paused".to_owned()
                } else {
                    format!(
                        "Status: Active ({} watched, {} overdue)",
                        bsvc_now.watched_roots, bsvc_now.overdue_count
                    )
                };
                crate::tray::update_status(&tray_label, paused);
                for act in crate::tray::poll_actions() {
                    match act {
                        crate::tray::TrayAction::OpenExplorer => {
                            app.active_tab = NavTab::Files;
                        }
                        crate::tray::TrayAction::OpenProtection => {
                            app.active_tab = NavTab::Protection;
                            tasks.push(Task::perform(
                                crate::sync_backend::load_sync_pairs(),
                                Message::SyncLoaded,
                            ));
                        }
                        crate::tray::TrayAction::TogglePause => {
                            crate::backup_service::set_paused(!crate::backup_service::is_paused());
                        }
                        crate::tray::TrayAction::Exit => {
                            return iced::exit();
                        }
                    }
                }
            }
            // 1. Drain single-instance commands forwarded by secondary launches or --uninstall.
            for cmd in crate::single_instance::drain_commands() {
                if cmd.kind == "quit" {
                    return iced::exit();
                }
                if cmd.protection_mode {
                    app.active_tab = NavTab::Protection;
                    tasks.push(Task::perform(
                        crate::sync_backend::load_sync_pairs(),
                        Message::SyncLoaded,
                    ));
                }
                if let Some(ref raw_theme) = cmd.theme_arg
                    && let Some(mode) = crate::addon_look::theme_from_arg(raw_theme)
                {
                    app.theme_mode = mode;
                }
            }
            // 2. Follow RustyFiles look.json live appearance updates when enabled.
            if app.follow_host_look
                && let Some((seq, snap)) = crate::addon_look::poll_look_update()
                && seq > app.look_last_seq
            {
                app.look_last_seq = seq;
                app.theme_mode = snap.to_theme_mode();
            }
            // 3. Refresh backup dashboard whenever in-process BackupScheduler completes/updates.
            let bsvc = crate::backup_service::status_snapshot();
            if bsvc.change_seq > app.backup_svc_last_seq {
                app.backup_svc_last_seq = bsvc.change_seq;
                if matches!(app.active_tab, NavTab::Protection | NavTab::Sync) {
                    tasks.push(Task::perform(
                        crate::sync_backend::load_sync_pairs(),
                        Message::SyncLoaded,
                    ));
                }
            }
            // 4. Refresh active Explorer directory when sd-fs-watcher emits changes.
            let ws = crate::watcher::snapshot();
            if ws.refresh_seq > app.watcher_last_seq {
                app.watcher_last_seq = ws.refresh_seq;
                if app.active_tab == NavTab::Files
                    && app.current_path != "/"
                    && !app.explorer_loading
                {
                    tasks.push(Task::perform(
                        backend::list_virtual_dir(app.current_path.clone()),
                        Message::ListingLoaded,
                    ));
                }
            }
            Task::batch(tasks)
        }
        Message::RunNativeAnalysis => {
            app.native_analysis_loading = true;
            set_status(app, "Running native disk & treemap scan…", false, true);
            Task::perform(
                crate::native_backend::run_native_storage_analysis(None),
                Message::NativeAnalysisLoaded,
            )
        }
        Message::AnalyzePath(path) => {
            app.native_analysis_loading = true;
            set_status(app, format!("Analyzing '{}'…", path.display()), false, true);
            Task::perform(
                crate::native_backend::run_native_storage_analysis(Some(path)),
                Message::NativeAnalysisLoaded,
            )
        }
        Message::ToggleFavorite(vp) => {
            if let Some(pos) = app.favorites.iter().position(|p| p == &vp) {
                app.favorites.remove(pos);
                set_status(app, format!("Removed '{vp}' from favorites."), false, false);
            } else {
                app.favorites.push(vp.clone());
                set_status(app, format!("Pinned '{vp}' to favorites."), false, false);
            }
            save_prefs_task(app)
        }
        Message::ClipboardCopy(paths) => {
            if paths.is_empty() {
                return Task::none();
            }
            let n = paths.len();
            app.clipboard = Some((paths, false));
            push_notice(
                app,
                NoticeSeverity::Info,
                format!("Copied {n} item(s). Navigate to destination and press Ctrl+V."),
            )
        }
        Message::ClipboardCut(paths) => {
            if paths.is_empty() {
                return Task::none();
            }
            let n = paths.len();
            app.clipboard = Some((paths, true));
            push_notice(
                app,
                NoticeSeverity::Info,
                format!("Cut {n} item(s). Navigate to destination and press Ctrl+V to move."),
            )
        }
        Message::ClipboardPaste => {
            let Some((sources, is_cut)) = app.clipboard.clone() else {
                return Task::none();
            };
            if app.current_path == "/" || app.explorer_offline {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Open an online storage folder to paste items.".to_owned(),
                );
            }
            let dst_dir = app.current_path.trim_end_matches('/').to_owned();
            let op = if is_cut {
                TransferOpKind::Move
            } else {
                TransferOpKind::Copy
            };
            let pairs: Vec<(String, String)> = sources
                .into_iter()
                .map(|src| {
                    let dst = format!("{dst_dir}/{}", src.rsplit('/').next().unwrap_or("item"));
                    (src, dst)
                })
                .collect();
            let verb = if is_cut { "moving" } else { "copying" };
            set_status(app, format!("Queueing paste ({verb})…"), false, true);
            Task::perform(backend::enqueue_transfer_batch(op, pairs), move |result| {
                Message::TransferBatchQueued {
                    result,
                    clear_clipboard: is_cut,
                }
            })
        }
        Message::TransferBatchQueued {
            result,
            clear_clipboard,
        } => match result {
            Ok(msg) => {
                if clear_clipboard {
                    app.clipboard = None;
                }
                set_status(app, msg.clone(), false, true);
                let notice = push_notice(app, NoticeSeverity::Info, msg);
                let list = Task::perform(backend::list_transfers(), Message::TransfersLoaded);
                let run = update(app, Message::RunTransferQueue);
                Task::batch([notice, list, run])
            }
            Err(err) => {
                set_status(app, err.clone(), true, false);
                push_notice(app, NoticeSeverity::Error, err)
            }
        },
        Message::NewExplorerTab => {
            if let Some(cur) = app.explorer_tabs.get_mut(app.active_explorer_tab) {
                cur.path.clone_from(&app.current_path);
                cur.back.clone_from(&app.nav_back);
                cur.forward.clone_from(&app.nav_forward);
            }
            app.nav_back.clear();
            app.nav_forward.clear();
            app.explorer_tabs.push(ExplorerTab {
                path: app.current_path.clone(),
                back: Vec::new(),
                forward: Vec::new(),
            });
            app.active_explorer_tab = app.explorer_tabs.len() - 1;
            Task::none()
        }
        Message::SwitchExplorerTab(idx) => {
            if idx >= app.explorer_tabs.len() || idx == app.active_explorer_tab {
                return Task::none();
            }
            if let Some(cur) = app.explorer_tabs.get_mut(app.active_explorer_tab) {
                cur.path.clone_from(&app.current_path);
                cur.back.clone_from(&app.nav_back);
                cur.forward.clone_from(&app.nav_forward);
            }
            app.active_explorer_tab = idx;
            let next = app.explorer_tabs[idx].clone();
            app.nav_back = next.back;
            app.nav_forward = next.forward;
            navigate_to(app, next.path)
        }
        Message::CloseExplorerTab(idx) => {
            if app.explorer_tabs.len() <= 1 || idx >= app.explorer_tabs.len() {
                return Task::none();
            }
            app.explorer_tabs.remove(idx);
            if idx < app.active_explorer_tab {
                // Closing a preceding tab shifts the active tab left; keep its path & history intact.
                app.active_explorer_tab -= 1;
                return Task::none();
            }
            if idx > app.active_explorer_tab {
                // Closing a following tab does not affect the active tab.
                return Task::none();
            }
            if app.active_explorer_tab >= app.explorer_tabs.len() {
                app.active_explorer_tab = app.explorer_tabs.len() - 1;
            }
            let next = app.explorer_tabs[app.active_explorer_tab].clone();
            app.nav_back = next.back;
            app.nav_forward = next.forward;
            navigate_to(app, next.path)
        }
        Message::NativeAnalysisLoaded(res) => {
            app.native_analysis_loading = false;
            match res {
                Ok(data) => {
                    #[allow(clippy::cast_precision_loss)]
                    let ms = data.index_elapsed_us as f64 / 1000.0;
                    let msg = format!(
                        "Analyzed {} entries with {} in {ms:.1} ms.",
                        data.indexed_entries, data.index_backend,
                    );
                    app.native_analysis = Some(data);
                    set_status(app, msg.clone(), false, false);
                    push_notice(app, NoticeSeverity::Success, msg)
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    push_notice(app, NoticeSeverity::Error, err)
                }
            }
        }
        Message::ToggleSearchTypoTolerant => {
            app.search_typo_tolerant = !app.search_typo_tolerant;
            Task::none()
        }
        Message::ToggleSearchContentMode => {
            app.search_content_mode = !app.search_content_mode;
            app.content_search_hits.clear();
            Task::none()
        }
        Message::ContentSearchLoaded(res) => {
            app.search_loading = false;
            match res {
                Ok(hits) => {
                    let n = hits.len();
                    app.content_search_hits = hits;
                    set_status(app, format!("Found {n} content match(es)."), false, false);
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    return push_notice(app, NoticeSeverity::Error, err);
                }
            }
            Task::none()
        }
        Message::NavigateTo(_)
        | Message::NavigateBack
        | Message::NavigateForward
        | Message::NavigateUp
        | Message::ListingLoaded(_)
        | Message::SetExplorerViewMode(_)
        | Message::ToggleSort(_)
        | Message::ToggleDetailsPanel
        | Message::ExplorerScrolled(_)
        | Message::ClickEntry(_)
        | Message::ToggleSelectEntry(_)
        | Message::SelectAllEntries
        | Message::ClearSelection
        | Message::OpenContextMenu(_)
        | Message::CloseContextMenu
        | Message::ToggleNewFolderBar
        | Message::NewDirInput(_)
        | Message::CreateDir
        | Message::TransferDstInput(_)
        | Message::QueueSelected(_)
        | Message::QueueUploadDialog
        | Message::UploadFilePicked(_)
        | Message::QueueDownloadEntry(_)
        | Message::DownloadTargetPicked(_, _)
        | Message::RequestPreview(_)
        | Message::PreviewLoaded(_)
        | Message::FindFileCopies(_)
        | Message::FindIndexedFileCopies(_)
        | Message::FileCopiesLoaded(_, _)
        | Message::VerifyIndexedFile(_)
        | Message::CancelFileVerification
        | Message::RequestDelete(_) => handle_explorer(app, message),
        Message::ManageFileCopies(_)
        | Message::ManageIndexedFileCopies(_)
        | Message::CopyTargetInput(_)
        | Message::PreviewCopyPlacement
        | Message::CopyPlacementLoaded(_, _)
        | Message::QueueCopyPlacement
        | Message::CopyPlacementQueued(_, _) => handle_copy_placement(app, message),
        Message::RefreshDuplicates
        | Message::DuplicatesLoaded(_)
        | Message::ToggleCopyProtected(_, _)
        | Message::CopyProtectedDone(_)
        | Message::RequestRemoveRedundantCopy { .. }
        | Message::RedundantCopyRemoved(_)
        | Message::OpenDuplicateLocation(_, _)
        | Message::UploadDuplicateChecked(_, _, _)
        | Message::ConfirmUploadAnyway
        | Message::CancelPendingUpload => handle_duplicates(app, message),
        Message::SearchQueryChanged(_)
        | Message::ApplySearchChip(_)
        | Message::RunSearch
        | Message::SearchPageOffset(_)
        | Message::SearchLoaded(_)
        | Message::OpenSearchHit(_) => handle_search(app, message),
        Message::RefreshTransfers
        | Message::TransfersLoaded(_)
        | Message::SetTransferFilter(_)
        | Message::RunTransferQueue
        | Message::TransferEvent(_)
        | Message::ControlTransfer(_, _)
        | Message::ClearFinishedTransfers => handle_transfers(app, message),
        Message::OpenConnectModal(_)
        | Message::CloseConnectModal
        | Message::RequestRemoveProvider(_, _)
        | Message::CancelConfirm
        | Message::ExecuteConfirm
        | Message::TestConnection(_)
        | Message::ConnectionTested(_, _)
        | Message::LocalIdInput(_)
        | Message::LocalNameInput(_)
        | Message::LocalPathInput(_)
        | Message::BrowseLocalFolder
        | Message::LocalFolderPicked(_)
        | Message::AddLocalProvider
        | Message::GdriveIdInput(_)
        | Message::GdriveNameInput(_)
        | Message::GdriveFullAccessToggled(_)
        | Message::OAuthClientIdInput(_)
        | Message::OAuthClientSecretInput(_)
        | Message::SaveOAuthClient
        | Message::AddGdriveAccount
        | Message::LoginGdrive(_)
        | Message::DavIdInput(_)
        | Message::DavNameInput(_)
        | Message::DavEndpointInput(_)
        | Message::DavRootInput(_)
        | Message::DavUsernameInput(_)
        | Message::DavPasswordInput(_)
        | Message::DavAllowHttpToggled(_)
        | Message::DavTestFirstToggled(_)
        | Message::AddWebDavProvider(_) => handle_accounts(app, message),
    }
}

#[allow(clippy::too_many_lines)]
fn handle_key(app: &mut DriveQuiltApp, key: &Key) -> Task<Message> {
    if matches!(key, Key::Named(keyboard::key::Named::Escape)) {
        app.context_menu_entry = None;
        app.notifications_open = false;
        app.confirm_dialog = None;
        app.connect_modal = None;
        app.create_pool_modal = false;
        app.create_sync_modal = false;
        app.bulk_rename.open = false;
        app.archive_browser.open = false;
        app.recycle_bin.open = false;
        app.new_folder_open = false;
        app.address_edit_open = false;
        app.properties_entry = None;
        return Task::none();
    }

    if matches!(key, Key::Named(keyboard::key::Named::F5)) {
        return update(app, Message::RefreshAll);
    }

    if matches!(key, Key::Named(keyboard::key::Named::F6))
        && app.active_tab == NavTab::Files
        && app.dual_pane_enabled
    {
        app.active_pane = u8::from(app.active_pane == 0);
        return Task::none();
    }

    if matches!(key, Key::Named(keyboard::key::Named::F2))
        && app.active_tab == NavTab::Files
        && app.current_path != "/"
        && app.selected_paths.len() == 1
        && let Some(sel) = app
            .explorer_entries
            .iter()
            .find(|e| app.selected_paths.contains(&e.virtual_path))
            .cloned()
    {
        app.active_entry = Some(sel.clone());
        app.active_entry_security =
            crate::native_backend::read_local_security_summary(&sel.virtual_path);
        app.rename_input = sel.name;
        app.details_panel_open = true;
        return Task::none();
    }

    if app.modifiers.alt() && app.active_tab == NavTab::Files {
        if matches!(key, Key::Named(keyboard::key::Named::ArrowLeft)) {
            return update(app, Message::NavigateBack);
        }
        if matches!(key, Key::Named(keyboard::key::Named::ArrowRight)) {
            return update(app, Message::NavigateForward);
        }
        if matches!(key, Key::Named(keyboard::key::Named::ArrowUp)) {
            return update(app, Message::NavigateUp);
        }
    }

    let ctrl = app.modifiers.control() || app.modifiers.logo();
    if ctrl {
        if let Key::Character(c) = &key {
            match c.to_ascii_lowercase().as_str() {
                "k" | "f" => return operation::focus(UNIVERSAL_SEARCH_ID),
                "b" => {
                    app.sidebar_collapsed = !app.sidebar_collapsed;
                    app.anim_active = true;
                    app.anim_last_tick = Some(Instant::now());
                    return save_prefs_task(app);
                }
                "r" => return update(app, Message::RefreshAll),
                "a" if app.active_tab == NavTab::Files => {
                    app.selected_paths = app
                        .explorer_entries
                        .iter()
                        .map(|e| e.virtual_path.clone())
                        .collect();
                    return Task::none();
                }
                "z" if app.active_tab == NavTab::Files && app.last_rename_undo.is_some() => {
                    return update(app, Message::UndoBulkRename);
                }
                "c" if app.active_tab == NavTab::Files && !app.selected_paths.is_empty() => {
                    let paths: Vec<String> = app.selected_paths.iter().cloned().collect();
                    return update(app, Message::ClipboardCopy(paths));
                }
                "x" if app.active_tab == NavTab::Files && !app.selected_paths.is_empty() => {
                    let paths: Vec<String> = app.selected_paths.iter().cloned().collect();
                    return update(app, Message::ClipboardCut(paths));
                }
                "v" if app.active_tab == NavTab::Files && app.clipboard.is_some() => {
                    return update(app, Message::ClipboardPaste);
                }
                "h" if app.active_tab == NavTab::Files => {
                    return update(app, Message::ToggleHiddenFiles);
                }
                "l" if app.active_tab == NavTab::Files => {
                    return update(app, Message::ToggleAddressEdit);
                }
                "w" if app.active_tab == NavTab::Files && app.explorer_tabs.len() > 1 => {
                    let idx = app.active_explorer_tab;
                    return update(app, Message::CloseExplorerTab(idx));
                }
                "t" if app.active_tab == NavTab::Files => {
                    return update(app, Message::NewExplorerTab);
                }
                "d" if app.modifiers.shift() && app.active_tab == NavTab::Files => {
                    return update(app, Message::ToggleDualPane);
                }
                "1" => return update(app, Message::SwitchTab(NavTab::Home)),
                "2" => return update(app, Message::SwitchTab(NavTab::Files)),
                "3" => return update(app, Message::SwitchTab(NavTab::Recent)),
                "4" => return update(app, Message::SwitchTab(NavTab::Search)),
                "5" => return update(app, Message::SwitchTab(NavTab::Transfers)),
                "6" => return update(app, Message::SwitchTab(NavTab::Storage)),
                "7" => return update(app, Message::SwitchTab(NavTab::Pools)),
                "8" => return update(app, Message::SwitchTab(NavTab::Sync)),
                "9" => return update(app, Message::SwitchTab(NavTab::Vault)),
                "0" => return update(app, Message::SwitchTab(NavTab::Analytics)),
                "," => return update(app, Message::SwitchTab(NavTab::Settings)),
                _ => {}
            }
        }
        return Task::none();
    }

    // Explorer navigation shortcuts when no modal/overlay is open.
    if app.active_tab == NavTab::Files
        && app.connect_modal.is_none()
        && app.confirm_dialog.is_none()
        && matches!(key, Key::Named(keyboard::key::Named::Delete))
        && app.current_path != "/"
        && !app.selected_paths.is_empty()
    {
        let targets: Vec<ExplorerEntry> = app
            .explorer_entries
            .iter()
            .filter(|e| app.selected_paths.contains(&e.virtual_path))
            .cloned()
            .collect();
        if !targets.is_empty() {
            app.confirm_dialog = Some(ConfirmDialog::DeleteEntries(targets));
        }
    }
    Task::none()
}

fn handle_file_dropped(app: &mut DriveQuiltApp, path: PathBuf) -> Task<Message> {
    if !path.is_file() {
        return push_notice(
            app,
            NoticeSeverity::Warning,
            "Drop individual files (not folders) to queue uploads.".to_owned(),
        );
    }
    if app.active_tab != NavTab::Files || app.current_path == "/" {
        return push_notice(
            app,
            NoticeSeverity::Info,
            "Open a storage provider folder in All Files to drop and upload files.".to_owned(),
        );
    }
    let name = path.file_name().map_or_else(
        || "upload.bin".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let dst = join_explorer_path(&app.current_path, &name);
    set_status(app, format!("Queueing upload of {name}…"), false, true);
    Task::perform(backend::enqueue_upload(path, dst), Message::ActionDone)
}

fn handle_switch_tab(app: &mut DriveQuiltApp, tab: NavTab) -> Task<Message> {
    app.active_tab = tab;
    app.context_menu_entry = None;
    app.notifications_open = false;
    match tab {
        NavTab::Home | NavTab::Storage => Task::batch([
            Task::perform(
                crate::local_devices::discover_local_devices(),
                Message::LocalDevicesLoaded,
            ),
            Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
            Task::perform(backend::load_recent_files(40), Message::RecentLoaded),
        ]),
        NavTab::Files => {
            app.explorer_loading = true;
            Task::perform(
                backend::list_virtual_dir(app.current_path.clone()),
                Message::ListingLoaded,
            )
        }
        NavTab::Recent => {
            app.recent_loading = true;
            Task::perform(backend::load_recent_files(60), Message::RecentLoaded)
        }
        NavTab::Transfers => Task::perform(backend::list_transfers(), Message::TransfersLoaded),
        NavTab::Pools => Task::batch([
            Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
            Task::perform(crate::pool_backend::load_pools(), Message::PoolsLoaded),
        ]),
        NavTab::Sync | NavTab::Protection => Task::batch([
            Task::perform(crate::sync_backend::load_sync_pairs(), Message::SyncLoaded),
            Task::perform(
                crate::sync_backend::probe_rclone_status(),
                Message::RcloneStatusLoaded,
            ),
        ]),
        NavTab::Analytics => {
            app.analytics_loading = true;
            Task::perform(backend::load_analytics(), Message::AnalyticsLoaded)
        }
        NavTab::Duplicates => {
            app.duplicates.loading = true;
            Task::perform(
                crate::copy_backend::load_duplicate_groups(50, 0),
                Message::DuplicatesLoaded,
            )
        }
        NavTab::Search | NavTab::Vault | NavTab::Downloads | NavTab::Settings => Task::none(),
        NavTab::RecycleBin => {
            app.recycle_bin.open = true;
            app.recycle_bin.loading = true;
            Task::perform(
                crate::native_backend::load_local_recycle_bin(app.current_path.clone()),
                Message::RecycleBinLoaded,
            )
        }
    }
}

fn handle_action_done(app: &mut DriveQuiltApp, res: Result<String, String>) -> Task<Message> {
    match res {
        Ok(msg) => {
            set_status(app, msg.clone(), false, false);
            let toast_task = push_notice(app, NoticeSeverity::Success, msg);
            let refresh_analytics = if app.active_tab == NavTab::Analytics {
                Task::perform(backend::load_analytics(), Message::AnalyticsLoaded)
            } else {
                Task::none()
            };
            let refresh_recent = if app.active_tab == NavTab::Recent {
                Task::perform(backend::load_recent_files(60), Message::RecentLoaded)
            } else {
                Task::none()
            };
            let refresh_secondary = if app.dual_pane_enabled {
                Task::perform(
                    backend::list_virtual_dir(app.secondary_pane.current_path.clone()),
                    Message::SecondaryListingLoaded,
                )
            } else {
                Task::none()
            };
            Task::batch([
                toast_task,
                Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
                Task::perform(
                    backend::list_virtual_dir(app.current_path.clone()),
                    Message::ListingLoaded,
                ),
                refresh_secondary,
                Task::perform(backend::list_transfers(), Message::TransfersLoaded),
                refresh_analytics,
                refresh_recent,
            ])
        }
        Err(err) => {
            set_status(app, err.clone(), true, false);
            push_notice(app, NoticeSeverity::Error, err)
        }
    }
}

#[allow(clippy::too_many_lines)]
fn handle_explorer(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::NavigateTo(path) => {
            if path != app.current_path {
                app.nav_back.push(app.current_path.clone());
                app.nav_forward.clear();
            }
            navigate_to(app, path)
        }
        Message::NavigateBack => {
            let Some(prev) = app.nav_back.pop() else {
                return Task::none();
            };
            app.nav_forward.push(app.current_path.clone());
            navigate_to(app, prev)
        }
        Message::NavigateForward => {
            let Some(next) = app.nav_forward.pop() else {
                return Task::none();
            };
            app.nav_back.push(app.current_path.clone());
            navigate_to(app, next)
        }
        Message::NavigateUp => {
            let parent = parent_explorer_path(&app.current_path);
            if parent != app.current_path {
                app.nav_back.push(app.current_path.clone());
                app.nav_forward.clear();
            }
            navigate_to(app, parent)
        }
        Message::ListingLoaded(res) => {
            app.explorer_loading = false;
            match res {
                Ok(mut listing) => {
                    sort_entries(&mut listing.entries, app.sort_col, app.sort_dir);
                    let count = listing.entries.len();
                    let label = if listing.is_offline_cache {
                        format!("{} — {count} cached offline entries", listing.path)
                    } else {
                        format!("{} — {count} item(s)", listing.path)
                    };
                    app.current_path = listing.path;
                    app.explorer_offline = listing.is_offline_cache;
                    app.explorer_entries = listing.entries;
                    app.explorer_scroll_y = 0.0;
                    set_status(app, label, false, false);
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    return push_notice(app, NoticeSeverity::Error, err);
                }
            }
            Task::none()
        }
        Message::SetExplorerViewMode(mode) => {
            app.explorer_view_mode = mode;
            save_prefs_task(app)
        }
        Message::ToggleSort(col) => {
            if app.sort_col == col {
                app.sort_dir = if app.sort_dir == SortDir::Asc {
                    SortDir::Desc
                } else {
                    SortDir::Asc
                };
            } else {
                app.sort_col = col;
                app.sort_dir = SortDir::Asc;
            }
            sort_entries(&mut app.explorer_entries, app.sort_col, app.sort_dir);
            Task::none()
        }
        Message::ToggleDetailsPanel => {
            app.details_panel_open = !app.details_panel_open;
            Task::none()
        }
        Message::ExplorerScrolled(vp) => {
            app.explorer_scroll_y = vp.absolute_offset().y;
            Task::none()
        }
        Message::ClickEntry(entry) => {
            reset_file_copies(app);
            app.context_menu_entry = None;
            if entry.is_dir {
                app.nav_back.push(app.current_path.clone());
                app.nav_forward.clear();
                return navigate_to(app, entry.virtual_path);
            }
            if app.modifiers.control() || app.modifiers.logo() {
                if !app.selected_paths.insert(entry.virtual_path.clone()) {
                    app.selected_paths.remove(&entry.virtual_path);
                }
            } else {
                app.selected_paths.clear();
                app.selected_paths.insert(entry.virtual_path.clone());
            }
            app.transfer_dst_input.clone_from(&entry.virtual_path);
            app.file_preview = None;
            let should_preview = is_previewable_text(&entry.name);
            let vp = entry.virtual_path.clone();
            app.active_entry_security = crate::native_backend::read_local_security_summary(&vp);
            app.active_entry_hash = None;
            app.active_entry_hash_loading = false;
            app.active_entry = Some(entry);
            app.details_panel_open = true;
            if should_preview {
                app.preview_loading = true;
                Task::perform(backend::preview_file_content(vp), Message::PreviewLoaded)
            } else {
                app.preview_loading = false;
                Task::none()
            }
        }
        Message::ToggleSelectEntry(entry) => {
            reset_file_copies(app);
            if !app.selected_paths.insert(entry.virtual_path.clone()) {
                app.selected_paths.remove(&entry.virtual_path);
            }
            app.active_entry = Some(entry);
            Task::none()
        }
        Message::SelectAllEntries => {
            if app.selected_paths.len() == app.explorer_entries.len() {
                app.selected_paths.clear();
            } else {
                app.selected_paths = app
                    .explorer_entries
                    .iter()
                    .map(|e| e.virtual_path.clone())
                    .collect();
            }
            Task::none()
        }
        Message::ClearSelection => {
            reset_file_copies(app);
            app.selected_paths.clear();
            app.active_entry = None;
            app.file_preview = None;
            Task::none()
        }
        Message::OpenContextMenu(entry) => {
            reset_file_copies(app);
            app.selected_paths.clear();
            app.selected_paths.insert(entry.virtual_path.clone());
            app.active_entry = Some(entry.clone());
            app.context_menu_entry = Some(entry);
            Task::none()
        }
        Message::CloseContextMenu => {
            app.context_menu_entry = None;
            Task::none()
        }
        Message::ToggleNewFolderBar => {
            app.new_folder_open = !app.new_folder_open;
            Task::none()
        }
        Message::NewDirInput(val) => {
            app.new_dir_name = val;
            Task::none()
        }
        Message::CreateDir => {
            let name = app.new_dir_name.trim().to_owned();
            if name.is_empty() || app.current_path == "/" {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Open a provider folder and enter a folder name.".to_owned(),
                );
            }
            let target = join_explorer_path(&app.current_path, &name);
            app.new_dir_name.clear();
            app.new_folder_open = false;
            set_status(app, format!("Creating {target}…"), false, true);
            Task::perform(backend::create_virtual_dir(target), Message::ActionDone)
        }
        Message::TransferDstInput(val) => {
            app.transfer_dst_input = val;
            Task::none()
        }
        Message::QueueSelected(op) => {
            let Some(entry) = app.active_entry.as_ref() else {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Select a file first.".to_owned(),
                );
            };
            if entry.is_dir {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Select a file (not a folder) to transfer.".to_owned(),
                );
            }
            let dst = app.transfer_dst_input.trim().to_owned();
            if dst.is_empty() {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Enter a destination virtual path.".to_owned(),
                );
            }
            let src = entry.virtual_path.clone();
            set_status(app, "Queueing durable transfer job…", false, true);
            Task::perform(backend::enqueue_transfer(op, src, dst), Message::ActionDone)
        }
        Message::QueueUploadDialog => {
            if app.current_path == "/" {
                return push_notice(
                    app,
                    NoticeSeverity::Warning,
                    "Open a storage provider folder before uploading.".to_owned(),
                );
            }
            Task::perform(backend::pick_upload_file(), Message::UploadFilePicked)
        }
        Message::UploadFilePicked(Some(local_path)) => {
            let name = local_path.file_name().map_or_else(
                || "upload.bin".to_owned(),
                |s| s.to_string_lossy().into_owned(),
            );
            let dst = join_explorer_path(&app.current_path, &name);
            set_status(
                app,
                format!("Checking index for verified duplicates of {name}…"),
                false,
                true,
            );
            let check_path = local_path.clone();
            let check_dst = dst.clone();
            Task::perform(
                crate::copy_backend::check_upload_duplicates(check_path, check_dst),
                move |res| Message::UploadDuplicateChecked(local_path.clone(), dst.clone(), res),
            )
        }
        Message::QueueDownloadEntry(entry) => {
            let suggested = basename(&entry.virtual_path).to_owned();
            let src = entry.virtual_path;
            Task::perform(backend::pick_download_target(suggested), move |picked| {
                Message::DownloadTargetPicked(src.clone(), picked)
            })
        }
        Message::DownloadTargetPicked(src, Some(dst)) => {
            set_status(app, "Queueing download job…", false, true);
            Task::perform(backend::enqueue_download(src, dst), Message::ActionDone)
        }
        Message::RequestPreview(entry) => {
            reset_file_copies(app);
            app.active_entry = Some(entry.clone());
            app.details_panel_open = true;
            app.context_menu_entry = None;
            app.file_preview = None;
            app.preview_loading = true;
            Task::perform(
                backend::preview_file_content(entry.virtual_path),
                Message::PreviewLoaded,
            )
        }
        Message::PreviewLoaded(res) => {
            app.preview_loading = false;
            if let Ok(prev) = res {
                app.file_preview = Some(prev);
            }
            Task::none()
        }
        Message::FindFileCopies(path) => begin_file_copies(app, backend::FileLookup::Path(path)),
        Message::FindIndexedFileCopies(id) => {
            begin_file_copies(app, backend::FileLookup::Entry(id))
        }
        Message::FileCopiesLoaded(request, result) => {
            if request != app.copies_request_id {
                return Task::none();
            }
            app.copies_loading = false;
            app.verification_cancel = None;
            match result {
                Ok(report) => {
                    let file = &report.selected;
                    let path = format!("/{}{}", file.account_label, file.entry.logical_path);
                    app.selected_paths.clear();
                    app.selected_paths.insert(path.clone());
                    app.active_entry = Some(ExplorerEntry {
                        name: file.entry.name.clone(),
                        virtual_path: path,
                        provider_id: file.account_label.clone(),
                        is_dir: false,
                        kind_label: file.entry.entry_kind.clone(),
                        size_bytes: file.entry.size_bytes,
                        modified_at: file.entry.modified_at,
                    });
                    app.file_copies = Some(*report);
                    Task::none()
                }
                Err(error) => push_notice(app, NoticeSeverity::Error, error),
            }
        }
        Message::VerifyIndexedFile(id) => {
            if app.copies_loading || app.copy_manager.queuing {
                return Task::none();
            }
            app.copy_manager.preview = None;
            app.copy_manager.request = app.copy_manager.request.wrapping_add(1);
            app.copy_manager.loading = false;
            let Some(focus) = app
                .file_copies
                .as_ref()
                .map(|report| report.selected.entry.id)
            else {
                return Task::none();
            };
            app.copies_request_id = app.copies_request_id.wrapping_add(1);
            let request = app.copies_request_id;
            let cancel = tokio_util::sync::CancellationToken::new();
            app.verification_cancel = Some(cancel.clone());
            app.copies_loading = true;
            Task::perform(
                backend::verify_file_copies(id, focus, cancel),
                move |result| Message::FileCopiesLoaded(request, result.map(Box::new)),
            )
        }
        Message::CancelFileVerification => {
            if let Some(cancel) = &app.verification_cancel {
                cancel.cancel();
            }
            Task::none()
        }
        Message::RequestDelete(entries) => {
            app.context_menu_entry = None;
            if !entries.is_empty() {
                app.confirm_dialog = Some(ConfirmDialog::DeleteEntries(entries));
            }
            Task::none()
        }
        _ => Task::none(),
    }
}

fn navigate_to(app: &mut DriveQuiltApp, path: String) -> Task<Message> {
    reset_file_copies(app);
    app.active_tab = NavTab::Files;
    app.selected_paths.clear();
    app.active_entry = None;
    app.file_preview = None;
    app.context_menu_entry = None;
    app.explorer_loading = true;
    app.quick_search.clear();
    app.current_path.clone_from(&path);
    app.active_entry_security = None;
    app.active_entry_hash = None;
    app.active_entry_hash_loading = false;
    if let Some(tab) = app.explorer_tabs.get_mut(app.active_explorer_tab) {
        tab.path.clone_from(&path);
    }
    app.folder_history.record(path.clone());
    // Update continuous Spacedrive `FsWatcher` target for local provider directories.
    let watch_target = if path == "/" {
        None
    } else {
        crate::native_backend::resolve_local_os_path_for_watch(&path)
    };
    crate::watcher::set_watched_dir(watch_target);
    set_status(app, format!("Opening {path}…"), false, true);
    let show_hidden = app.show_hidden_files;
    if crate::local_devices::is_os_path(&path) {
        Task::perform(
            crate::local_devices::list_os_dir(path, show_hidden),
            Message::ListingLoaded,
        )
    } else {
        Task::perform(backend::list_virtual_dir(path), Message::ListingLoaded)
    }
}

fn reset_file_copies(app: &mut DriveQuiltApp) {
    app.copy_manager.open = false;
    app.copy_manager.target_input.clear();
    app.copy_manager.preview = None;
    app.copy_manager.request = app.copy_manager.request.wrapping_add(1);
    app.copy_manager.loading = false;
    app.copy_manager.queuing = false;
    if let Some(cancel) = app.verification_cancel.take() {
        cancel.cancel();
    }
    app.copies_request_id = app.copies_request_id.wrapping_add(1);
    app.file_copies = None;
    app.copies_loading = false;
}

fn begin_file_copies(app: &mut DriveQuiltApp, target: backend::FileLookup) -> Task<Message> {
    reset_file_copies(app);
    let request = app.copies_request_id;
    app.copies_loading = true;
    app.details_panel_open = true;
    app.context_menu_entry = None;
    app.active_tab = NavTab::Files;
    Task::perform(backend::lookup_file_copies(target), move |result| {
        Message::FileCopiesLoaded(request, result.map(Box::new))
    })
}

fn handle_copy_placement(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::ManageFileCopies(path) => {
            let task = begin_file_copies(app, backend::FileLookup::Path(path));
            app.copy_manager.open = true;
            task
        }
        Message::ManageIndexedFileCopies(id) => {
            let task = begin_file_copies(app, backend::FileLookup::Entry(id));
            app.copy_manager.open = true;
            task
        }
        Message::CopyTargetInput(value) => {
            if app.copy_manager.queuing {
                return Task::none();
            }
            app.copy_manager.target_input = value;
            app.copy_manager.preview = None;
            app.copy_manager.loading = false;
            app.copy_manager.request = app.copy_manager.request.wrapping_add(1);
            Task::none()
        }
        Message::PreviewCopyPlacement => {
            if app.copy_manager.queuing || app.copy_manager.loading || app.copies_loading {
                return Task::none();
            }
            let Some(id) = app
                .file_copies
                .as_ref()
                .map(|report| report.selected.entry.id)
            else {
                return Task::none();
            };
            app.copy_manager.request = app.copy_manager.request.wrapping_add(1);
            let request = app.copy_manager.request;
            app.copy_manager.loading = true;
            app.copy_manager.preview = None;
            Task::perform(
                crate::copy_backend::preview(id, app.copy_manager.target_input.clone()),
                move |result| Message::CopyPlacementLoaded(request, result.map(Box::new)),
            )
        }
        Message::CopyPlacementLoaded(request, result) => {
            if request != app.copy_manager.request {
                return Task::none();
            }
            app.copy_manager.loading = false;
            match result {
                Ok(preview) => {
                    app.copy_manager.preview = Some(preview);
                    Task::none()
                }
                Err(error) => push_notice(app, NoticeSeverity::Error, error),
            }
        }
        Message::QueueCopyPlacement => {
            if app.copy_manager.queuing || app.copy_manager.loading || app.copies_loading {
                return Task::none();
            }
            let Some(preview) = app
                .copy_manager
                .preview
                .clone()
                .filter(|preview| preview.can_queue())
            else {
                return Task::none();
            };
            let request = app.copy_manager.request;
            app.copy_manager.queuing = true;
            Task::perform(
                async move { crate::copy_backend::queue(&preview).await },
                move |result| Message::CopyPlacementQueued(request, result),
            )
        }
        Message::CopyPlacementQueued(request, result) => {
            if request == app.copy_manager.request {
                app.copy_manager.queuing = false;
                app.copy_manager.preview = None;
            }
            // A durable mutation is reported even if the user navigated away.
            match result {
                Ok(count) => {
                    let notice = push_notice(
                        app,
                        NoticeSeverity::Success,
                        format!(
                            "Queued {count} verified-content copy job(s). Open Transfers to start them."
                        ),
                    );
                    Task::batch([notice, handle_transfers(app, Message::RefreshTransfers)])
                }
                Err(error) => push_notice(app, NoticeSeverity::Error, error),
            }
        }
        _ => Task::none(),
    }
}

fn sort_entries(entries: &mut [ExplorerEntry], col: SortColumn, dir: SortDir) {
    entries.sort_by(|a, b| {
        // Directories always group cleanly above files.
        match (a.is_dir, b.is_dir) {
            (true, false) => return std::cmp::Ordering::Less,
            (false, true) => return std::cmp::Ordering::Greater,
            _ => {}
        }
        let ord = match col {
            SortColumn::Name => drivequilt_core::natural_cmp(&a.name, &b.name),
            SortColumn::Size => a.size_bytes.unwrap_or(0).cmp(&b.size_bytes.unwrap_or(0)),
            SortColumn::Modified => a.modified_at.unwrap_or(0).cmp(&b.modified_at.unwrap_or(0)),
            SortColumn::Type => a.kind_label.cmp(&b.kind_label),
        };
        if dir == SortDir::Asc {
            ord
        } else {
            ord.reverse()
        }
    });
}

fn handle_search(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::SearchQueryChanged(q) => {
            app.search_query = q;
            Task::none()
        }
        Message::ApplySearchChip(chip) => {
            if app.search_query.trim().is_empty() {
                app.search_query = chip;
            } else if !app.search_query.contains(&chip) {
                app.search_query.push(' ');
                app.search_query.push_str(&chip);
            }
            app.search_offset = 0;
            app.search_loading = true;
            let q = app.search_query.clone();
            Task::perform(backend::run_search(q, 0), Message::SearchLoaded)
        }
        Message::RunSearch => {
            app.search_offset = 0;
            app.search_loading = true;
            let q = app.search_query.clone();
            if app.search_content_mode {
                set_status(app, "Searching file contents (pure-Rust)…", false, true);
                Task::perform(
                    crate::native_backend::run_local_content_search(q),
                    Message::ContentSearchLoaded,
                )
            } else {
                app.content_search_hits.clear();
                let typo = app.search_typo_tolerant;
                set_status(app, "Searching index…", false, true);
                Task::perform(
                    crate::native_backend::run_search_ranked(q, 0, typo),
                    |res| {
                        Message::SearchLoaded(res.map(|(hits, has_more, elapsed_us)| {
                            SearchOutcome {
                                hits,
                                has_more,
                                elapsed_us,
                            }
                        }))
                    },
                )
            }
        }
        Message::SearchPageOffset(offset) => {
            app.search_offset = offset;
            app.search_loading = true;
            let q = app.search_query.clone();
            Task::perform(backend::run_search(q, offset), Message::SearchLoaded)
        }
        Message::SearchLoaded(res) => {
            app.search_loading = false;
            match res {
                Ok(out) => {
                    let count = out.hits.len();
                    #[allow(clippy::cast_precision_loss)]
                    let ms = out.elapsed_us as f64 / 1000.0;
                    app.search_outcome = Some(out);
                    set_status(
                        app,
                        format!("Found {count} result(s) in {ms:.1} ms."),
                        false,
                        false,
                    );
                }
                Err(err) => {
                    set_status(app, err.clone(), true, false);
                    return push_notice(app, NoticeSeverity::Error, err);
                }
            }
            Task::none()
        }
        Message::OpenSearchHit(vp) => {
            let parent = parent_explorer_path(&vp);
            navigate_to(app, parent)
        }
        _ => Task::none(),
    }
}

fn handle_transfers(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::RefreshTransfers => {
            Task::perform(backend::list_transfers(), Message::TransfersLoaded)
        }
        Message::TransfersLoaded(res) => {
            match res {
                Ok(jobs) => app.transfers = jobs,
                Err(err) => return push_notice(app, NoticeSeverity::Error, err),
            }
            Task::none()
        }
        Message::SetTransferFilter(f) => {
            app.transfer_filter = f;
            Task::none()
        }
        Message::RunTransferQueue => {
            if app.transfers_running {
                return Task::none();
            }
            app.transfers_running = true;
            app.transfer_live.clear();
            set_status(app, "Running durable transfer queue…", false, true);
            Task::run(backend::run_transfer_queue_stream(), Message::TransferEvent)
        }
        Message::TransferEvent(ev) => match ev {
            TransferStreamEvent::Progress {
                job_id,
                state,
                transferred_bytes,
                total_bytes,
            } => {
                let now = Instant::now();
                if let Some(job) = app.transfers.iter_mut().find(|j| j.id == job_id) {
                    job.state = state;
                    job.transferred_bytes = transferred_bytes;
                    if total_bytes.is_some() {
                        job.total_bytes = total_bytes;
                    }
                }
                if state == TransferJobState::Running {
                    let prev = app.transfer_live.get(&job_id).cloned();
                    let speed_bps = prev.as_ref().map_or(0.0, |p| {
                        let dt = now.duration_since(p.last_at).as_secs_f64();
                        if dt > 0.05 && transferred_bytes >= p.last_bytes {
                            #[allow(clippy::cast_precision_loss)]
                            let inst = (transferred_bytes - p.last_bytes) as f64 / dt;
                            if p.speed_bps > 0.0 {
                                p.speed_bps * 0.6 + inst * 0.4
                            } else {
                                inst
                            }
                        } else {
                            p.speed_bps
                        }
                    });
                    let eta_secs = total_bytes.and_then(|tot| {
                        if speed_bps > 1.0 && tot > transferred_bytes {
                            #[allow(
                                clippy::cast_precision_loss,
                                clippy::cast_possible_truncation,
                                clippy::cast_sign_loss
                            )]
                            Some(((tot - transferred_bytes) as f64 / speed_bps).ceil() as u64)
                        } else {
                            None
                        }
                    });
                    app.transfer_live.insert(
                        job_id,
                        TransferLiveStat {
                            speed_bps,
                            eta_secs,
                            last_bytes: transferred_bytes,
                            last_at: now,
                        },
                    );
                } else {
                    app.transfer_live.remove(&job_id);
                }
                Task::none()
            }
            TransferStreamEvent::Finished(res) => {
                app.transfers_running = false;
                app.transfer_live.clear();
                handle_action_done(app, res)
            }
        },
        Message::ControlTransfer(id, target) => {
            Task::perform(backend::control_transfer(id, target), Message::ActionDone)
        }
        Message::ClearFinishedTransfers => {
            Task::perform(backend::clear_finished_transfers(), Message::ActionDone)
        }
        _ => Task::none(),
    }
}

#[allow(clippy::too_many_lines)]
fn handle_accounts(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::OpenConnectModal(kind) => {
            app.connect_modal = Some(kind);
            app.notifications_open = false;
            Task::none()
        }
        Message::CloseConnectModal => {
            app.connect_modal = None;
            app.add_dav_password.clear();
            app.oauth_client_secret.clear();
            Task::none()
        }
        Message::RequestRemoveProvider(id, name) => {
            app.confirm_dialog = Some(ConfirmDialog::RemoveProvider { id, name });
            Task::none()
        }
        Message::CancelConfirm => {
            app.confirm_dialog = None;
            Task::none()
        }
        Message::ExecuteConfirm => {
            let Some(dialog) = app.confirm_dialog.take() else {
                return Task::none();
            };
            match dialog {
                ConfirmDialog::DeleteEntries(entries) => {
                    app.selected_paths.clear();
                    app.active_entry = None;
                    app.file_preview = None;
                    let targets: Vec<(String, bool)> = entries
                        .into_iter()
                        .map(|e| (e.virtual_path, e.is_dir))
                        .collect();
                    set_status(
                        app,
                        format!("Deleting {} item(s)…", targets.len()),
                        false,
                        true,
                    );
                    Task::perform(
                        crate::native_backend::delete_entries_smart(targets, false),
                        Message::ActionDone,
                    )
                }
                ConfirmDialog::RemoveProvider { id, .. } => {
                    set_status(app, format!("Disconnecting {id}…"), false, true);
                    Task::perform(backend::remove_provider(id), Message::ActionDone)
                }
                ConfirmDialog::RemoveRedundantCopy { entry_id, path, .. } => {
                    app.duplicates.busy = true;
                    set_status(
                        app,
                        format!("Verifying retained copy and removing {path}…"),
                        false,
                        true,
                    );
                    Task::perform(
                        crate::copy_backend::remove_redundant_copy(entry_id),
                        Message::RedundantCopyRemoved,
                    )
                }
                ConfirmDialog::DeleteRecycleItem(item) => {
                    set_status(app, "Permanently deleting recycled item…", false, true);
                    Task::perform(
                        crate::native_backend::delete_local_recycle_item(item),
                        Message::RecycleRestored,
                    )
                }
                ConfirmDialog::EmptyRecycleBin { drive_label, .. } => {
                    set_status(app, "Emptying Recycle Bin…", false, true);
                    Task::perform(
                        crate::native_backend::empty_local_recycle_bin(drive_label),
                        Message::RecycleRestored,
                    )
                }
            }
        }
        Message::TestConnection(id) => {
            app.testing_provider_id = Some(id.clone());
            Task::perform(backend::test_provider_connection(id.clone()), move |res| {
                Message::ConnectionTested(id.clone(), res)
            })
        }
        Message::ConnectionTested(_id, res) => {
            app.testing_provider_id = None;
            match res {
                Ok(msg) => push_notice(app, NoticeSeverity::Success, msg),
                Err(err) => push_notice(app, NoticeSeverity::Error, err),
            }
        }
        Message::LocalIdInput(v) => {
            app.add_local_id = v;
            Task::none()
        }
        Message::LocalNameInput(v) => {
            app.add_local_name = v;
            Task::none()
        }
        Message::LocalPathInput(v) => {
            app.add_local_path = v;
            Task::none()
        }
        Message::BrowseLocalFolder => {
            Task::perform(backend::pick_local_folder(), Message::LocalFolderPicked)
        }
        Message::LocalFolderPicked(Some(path)) => {
            app.add_local_path = path.display().to_string();
            if let Some(stem) = path.file_name().and_then(|s| s.to_str()) {
                if app.add_local_id.is_empty() {
                    app.add_local_id = slugify_id(stem);
                }
                if app.add_local_name.is_empty() {
                    stem.clone_into(&mut app.add_local_name);
                }
            }
            Task::none()
        }
        Message::AddLocalProvider => {
            let id = std::mem::take(&mut app.add_local_id);
            let name = std::mem::take(&mut app.add_local_name);
            let path = std::mem::take(&mut app.add_local_path);
            app.connect_modal = None;
            set_status(app, "Connecting local storage folder…", false, true);
            Task::perform(
                backend::add_local_provider(id, name, path),
                Message::ActionDone,
            )
        }
        Message::GdriveIdInput(v) => {
            app.add_gdrive_id = v;
            Task::none()
        }
        Message::GdriveNameInput(v) => {
            app.add_gdrive_name = v;
            Task::none()
        }
        Message::GdriveFullAccessToggled(v) => {
            app.add_gdrive_full = v;
            Task::none()
        }
        Message::OAuthClientIdInput(v) => {
            app.oauth_client_id = v;
            Task::none()
        }
        Message::OAuthClientSecretInput(v) => {
            app.oauth_client_secret = v;
            Task::none()
        }
        Message::SaveOAuthClient => {
            let cid = std::mem::take(&mut app.oauth_client_id);
            let secret = std::mem::take(&mut app.oauth_client_secret);
            set_status(app, "Saving OAuth client to OS keyring…", false, true);
            Task::perform(
                backend::save_google_oauth_client(cid, secret),
                Message::ActionDone,
            )
        }
        Message::AddGdriveAccount => {
            let id = std::mem::take(&mut app.add_gdrive_id);
            let name = std::mem::take(&mut app.add_gdrive_name);
            let full = app.add_gdrive_full;
            app.add_gdrive_full = false;
            app.connect_modal = None;
            set_status(app, "Adding Google Drive account…", false, true);
            Task::perform(
                backend::add_gdrive_account(id, name, full),
                Message::ActionDone,
            )
        }
        Message::LoginGdrive(id) => {
            set_status(app, "Opening browser for Google sign-in…", false, true);
            let notice = push_notice(
                app,
                NoticeSeverity::Info,
                format!("Complete sign-in for '{id}' in your browser."),
            );
            Task::batch([
                notice,
                Task::perform(backend::login_google_drive(id), Message::ActionDone),
            ])
        }
        Message::DavIdInput(v) => {
            app.add_dav_id = v;
            Task::none()
        }
        Message::DavNameInput(v) => {
            app.add_dav_name = v;
            Task::none()
        }
        Message::DavEndpointInput(v) => {
            app.add_dav_endpoint = v;
            Task::none()
        }
        Message::DavRootInput(v) => {
            app.add_dav_root = v;
            Task::none()
        }
        Message::DavUsernameInput(v) => {
            app.add_dav_username = v;
            Task::none()
        }
        Message::DavPasswordInput(v) => {
            app.add_dav_password = v;
            Task::none()
        }
        Message::DavAllowHttpToggled(v) => {
            app.add_dav_allow_http = v;
            Task::none()
        }
        Message::DavTestFirstToggled(v) => {
            app.add_dav_test_first = v;
            Task::none()
        }
        Message::AddWebDavProvider(is_alpha) => {
            let id = std::mem::take(&mut app.add_dav_id);
            let name = std::mem::take(&mut app.add_dav_name);
            let endpoint = std::mem::take(&mut app.add_dav_endpoint);
            let root = std::mem::replace(&mut app.add_dav_root, "/".to_owned());
            let username = std::mem::take(&mut app.add_dav_username);
            let password = std::mem::take(&mut app.add_dav_password);
            let allow_http = app.add_dav_allow_http;
            let test_first = app.add_dav_test_first;
            app.add_dav_allow_http = false;
            app.connect_modal = None;
            set_status(app, "Connecting WebDAV / Alpha Cloud…", false, true);
            Task::perform(
                backend::add_webdav_provider(
                    id, name, endpoint, root, username, password, allow_http, is_alpha, test_first,
                ),
                Message::ActionDone,
            )
        }
        _ => Task::none(),
    }
}

fn set_status(app: &mut DriveQuiltApp, msg: impl Into<String>, is_error: bool, busy: bool) {
    app.status_message = msg.into();
    app.status_is_error = is_error;
    app.busy = busy;
}

fn push_notice(
    app: &mut DriveQuiltApp,
    severity: NoticeSeverity,
    message: String,
) -> Task<Message> {
    let toast_id = app.next_toast_id;
    app.next_toast_id = app.next_toast_id.saturating_add(1);
    app.toasts.push(ToastItem {
        id: toast_id,
        severity,
        message: message.clone(),
    });
    if app.toasts.len() > 4 {
        app.toasts.remove(0);
    }
    app.notifications.insert(
        0,
        NotificationItem {
            severity,
            message,
            timestamp_ms: now_epoch_ms(),
            read: app.notifications_open,
        },
    );
    app.notifications.truncate(25);

    Task::perform(
        async move {
            tokio::time::sleep(Duration::from_millis(TOAST_AUTO_DISMISS_MS)).await;
            toast_id
        },
        Message::DismissToast,
    )
}

fn save_prefs_task(app: &DriveQuiltApp) -> Task<Message> {
    Task::perform(backend::save_ui_prefs(app.to_prefs()), Message::PrefsSaved)
}

fn default_view_mode(prefs: &UiPreferences) -> ExplorerViewMode {
    match prefs.explorer_view.as_str() {
        "compact" => ExplorerViewMode::Compact,
        "grid" => ExplorerViewMode::Grid,
        _ => ExplorerViewMode::List,
    }
}

fn handle_duplicates(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::RefreshDuplicates => {
            app.duplicates.loading = true;
            set_status(app, "Loading verified duplicate groups…", false, true);
            Task::perform(
                crate::copy_backend::load_duplicate_groups(50, 0),
                Message::DuplicatesLoaded,
            )
        }
        Message::DuplicatesLoaded(res) => {
            app.duplicates.loading = false;
            app.busy = false;
            match res {
                Ok(summary) => {
                    let count = summary.group_count;
                    app.duplicates.summary = Some(summary);
                    set_status(
                        app,
                        format!("Loaded {count} verified duplicate group(s)."),
                        false,
                        false,
                    );
                    Task::none()
                }
                Err(err) => push_notice(app, NoticeSeverity::Error, err),
            }
        }
        Message::ToggleCopyProtected(entry_id, protected) => {
            app.duplicates.busy = true;
            Task::perform(
                crate::copy_backend::set_copy_protected(entry_id, protected, None),
                Message::CopyProtectedDone,
            )
        }
        Message::CopyProtectedDone(res) => {
            app.duplicates.busy = false;
            match res {
                Ok(msg) => Task::batch([
                    push_notice(app, NoticeSeverity::Success, msg),
                    Task::perform(
                        crate::copy_backend::load_duplicate_groups(50, 0),
                        Message::DuplicatesLoaded,
                    ),
                ]),
                Err(err) => push_notice(app, NoticeSeverity::Error, err),
            }
        }
        Message::RequestRemoveRedundantCopy {
            entry_id,
            path,
            size_bytes,
        } => {
            app.confirm_dialog = Some(ConfirmDialog::RemoveRedundantCopy {
                entry_id,
                path,
                size_bytes,
            });
            Task::none()
        }
        Message::RedundantCopyRemoved(res) => handle_redundant_copy_removed(app, res),
        Message::OpenDuplicateLocation(account_label, logical_path) => {
            let vp = format!("/{account_label}{logical_path}");
            app.active_tab = NavTab::Files;
            update(app, Message::NavigateTo(parent_explorer_path(&vp)))
        }
        other => handle_upload_duplicate_event(app, other),
    }
}

fn handle_redundant_copy_removed(
    app: &mut DriveQuiltApp,
    res: Result<drivequilt_transfer::RemovedCopyReport, String>,
) -> Task<Message> {
    app.duplicates.busy = false;
    match res {
        Ok(report) => {
            let (severity, msg) = if let Some(warn) = report.index_warning {
                (
                    NoticeSeverity::Warning,
                    format!(
                        "Removed {} (retained verified copy at {}). Warning: {warn}",
                        report.removed, report.retained_verified
                    ),
                )
            } else {
                (
                    NoticeSeverity::Success,
                    format!(
                        "Removed {} (retained verified copy at {}).",
                        report.removed, report.retained_verified
                    ),
                )
            };
            Task::batch([
                push_notice(app, severity, msg),
                Task::perform(
                    crate::copy_backend::load_duplicate_groups(50, 0),
                    Message::DuplicatesLoaded,
                ),
            ])
        }
        Err(err) => push_notice(app, NoticeSeverity::Error, err),
    }
}

fn handle_upload_duplicate_event(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::UploadDuplicateChecked(local_path, dst, res) => {
            app.busy = false;
            match res {
                Ok(check) if check.has_matches() => {
                    app.duplicates.pending_upload_warning = Some(PendingUploadWarning {
                        local_path,
                        dst_virtual_path: dst,
                        check,
                    });
                    set_status(
                        app,
                        "Identical verified copy found; waiting for upload confirmation.",
                        false,
                        false,
                    );
                    Task::none()
                }
                Ok(_) => {
                    set_status(app, format!("Queueing upload to {dst}…"), false, true);
                    Task::perform(
                        backend::enqueue_upload(local_path, dst),
                        Message::ActionDone,
                    )
                }
                Err(err) => push_notice(
                    app,
                    NoticeSeverity::Error,
                    format!("Could not check upload for duplicates: {err}"),
                ),
            }
        }
        Message::ConfirmUploadAnyway => {
            let Some(pending) = app.duplicates.pending_upload_warning.take() else {
                return Task::none();
            };
            set_status(
                app,
                format!("Queueing upload to {}…", pending.dst_virtual_path),
                false,
                true,
            );
            Task::perform(
                backend::enqueue_upload(pending.local_path, pending.dst_virtual_path),
                Message::ActionDone,
            )
        }
        Message::CancelPendingUpload => {
            app.duplicates.pending_upload_warning = None;
            set_status(app, "Upload skipped.", false, false);
            Task::none()
        }
        _ => Task::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_copy_destination_invalidates_preview_and_ignores_late_reply() {
        let mut app = DriveQuiltApp::default();
        app.copy_manager.open = true;
        app.copy_manager.request = 10;
        app.copy_manager.loading = true;
        let _ = update(
            &mut app,
            Message::CopyTargetInput("/other/new-name".to_owned()),
        );
        assert_eq!(app.copy_manager.request, 11);
        assert!(!app.copy_manager.loading);
        let _ = update(
            &mut app,
            Message::CopyPlacementLoaded(10, Err("old destination".to_owned())),
        );
        assert!(app.notifications.is_empty());
        assert!(app.copy_manager.preview.is_none());
        let _ = update(&mut app, Message::QueueCopyPlacement);
        assert!(
            !app.copy_manager.queuing,
            "queue confirmation requires a valid preview"
        );
        app.copy_manager.queuing = true;
        let _ = update(
            &mut app,
            Message::CopyTargetInput("/changed/while-queueing".to_owned()),
        );
        assert_eq!(app.copy_manager.target_input, "/other/new-name");
    }

    #[test]
    fn durable_copy_queue_result_is_reported_after_navigation() {
        let mut app = DriveQuiltApp::default();
        app.copy_manager.request = 10;
        let _ = update(&mut app, Message::NavigateTo("/another".to_owned()));
        let _ = update(&mut app, Message::CopyPlacementQueued(10, Ok(1)));
        assert_eq!(app.notifications.len(), 1);
        assert_eq!(app.notifications[0].severity, NoticeSeverity::Success);
        assert!(app.notifications[0].message.contains("Queued 1"));
        assert!(app.copy_manager.preview.is_none());
    }

    #[test]
    fn file_verification_cancels_on_navigation_and_stale_replies_are_ignored() {
        let cancel = tokio_util::sync::CancellationToken::new();
        let mut app = DriveQuiltApp {
            copies_request_id: 7,
            copies_loading: true,
            verification_cancel: Some(cancel.clone()),
            ..DriveQuiltApp::default()
        };
        let _ = update(&mut app, Message::CancelFileVerification);
        assert!(cancel.is_cancelled());
        let _ = update(&mut app, Message::NavigateTo("/files".to_owned()));
        assert!(!app.copies_loading);
        assert!(app.verification_cancel.is_none());
        // A late failure from the old selection must not interrupt the new one.
        app.copies_loading = true;
        let _ = update(
            &mut app,
            Message::FileCopiesLoaded(7, Err("stale".to_owned())),
        );
        assert!(app.copies_loading);
        assert!(app.notifications.is_empty());
        assert!(app.file_copies.is_none());
    }

    #[test]
    fn favorites_tabs_and_clipboard_state_transitions_work() {
        let mut app = DriveQuiltApp::default();
        assert_eq!(app.explorer_tabs.len(), 1);
        let _ = update(&mut app, Message::ToggleFavorite("/local/docs".to_owned()));
        assert_eq!(app.favorites, vec!["/local/docs".to_owned()]);
        let _ = update(&mut app, Message::ToggleFavorite("/local/docs".to_owned()));
        assert_eq!(app.favorites, Vec::<String>::new());

        let _ = update(&mut app, Message::NewExplorerTab);
        assert_eq!(app.explorer_tabs.len(), 2);
        assert_eq!(app.active_explorer_tab, 1);
        let _ = update(&mut app, Message::CloseExplorerTab(1));
        assert_eq!(app.explorer_tabs.len(), 1);
        assert_eq!(app.active_explorer_tab, 0);

        let _ = update(
            &mut app,
            Message::ClipboardCopy(vec!["/local/a.txt".to_owned()]),
        );
        assert_eq!(
            app.clipboard,
            Some((vec!["/local/a.txt".to_owned()], false))
        );
        let _ = update(
            &mut app,
            Message::ClipboardCut(vec!["/local/b.txt".to_owned()]),
        );
        assert_eq!(app.clipboard, Some((vec!["/local/b.txt".to_owned()], true)));
    }

    #[test]
    fn close_explorer_tab_preserves_active_index_and_history_in_all_scenarios() {
        let mut app = DriveQuiltApp {
            explorer_tabs: vec![
                ExplorerTab {
                    path: "/local/a".to_owned(),
                    back: vec!["/".to_owned()],
                    forward: Vec::new(),
                },
                ExplorerTab {
                    path: "/local/b".to_owned(),
                    back: vec!["/".to_owned(), "/local".to_owned()],
                    forward: Vec::new(),
                },
                ExplorerTab {
                    path: "/local/c".to_owned(),
                    back: vec!["/".to_owned()],
                    forward: vec!["/local/c/sub".to_owned()],
                },
            ],
            active_explorer_tab: 2,
            current_path: "/local/c".to_owned(),
            nav_back: vec!["/".to_owned()],
            nav_forward: vec!["/local/c/sub".to_owned()],
            ..DriveQuiltApp::default()
        };

        // Out-of-bounds close is a no-op.
        let _ = update(&mut app, Message::CloseExplorerTab(9));
        assert_eq!(app.explorer_tabs.len(), 3);
        assert_eq!(app.active_explorer_tab, 2);

        // Closing a preceding tab (idx 0) shifts active index from 2 -> 1 and stays on tab C.
        let _ = update(&mut app, Message::CloseExplorerTab(0));
        assert_eq!(app.explorer_tabs.len(), 2);
        assert_eq!(app.active_explorer_tab, 1);
        assert_eq!(app.current_path, "/local/c");
        assert_eq!(app.nav_forward, vec!["/local/c/sub".to_owned()]);

        // Re-add a tab so we have [B, C, D] and focus middle tab C (idx 1).
        let _ = update(&mut app, Message::NewExplorerTab);
        app.explorer_tabs[2].path = "/local/d".to_owned();
        let _ = update(&mut app, Message::SwitchExplorerTab(1));
        assert_eq!(app.active_explorer_tab, 1);
        assert_eq!(app.current_path, "/local/c");

        // Closing a following tab (idx 2) leaves active index and path untouched.
        let _ = update(&mut app, Message::CloseExplorerTab(2));
        assert_eq!(app.explorer_tabs.len(), 2);
        assert_eq!(app.active_explorer_tab, 1);
        assert_eq!(app.current_path, "/local/c");

        // Closing the active last tab (idx 1) falls back cleanly to tab B (idx 0) with its history.
        let _ = update(&mut app, Message::CloseExplorerTab(1));
        assert_eq!(app.explorer_tabs.len(), 1);
        assert_eq!(app.active_explorer_tab, 0);
        assert_eq!(app.current_path, "/local/b");
        assert_eq!(app.nav_back, vec!["/".to_owned(), "/local".to_owned()]);

        // Closing the sole remaining tab is a no-op.
        let _ = update(&mut app, Message::CloseExplorerTab(0));
        assert_eq!(app.explorer_tabs.len(), 1);
        assert_eq!(app.active_explorer_tab, 0);
    }

    #[test]
    fn preference_save_failure_is_visible() {
        let mut app = DriveQuiltApp::default();
        let _ = update(
            &mut app,
            Message::PrefsSaved(Err("disk is full".to_owned())),
        );
        assert_eq!(app.notifications.len(), 1);
        assert_eq!(app.notifications[0].severity, NoticeSeverity::Error);
        assert!(app.notifications[0].message.contains("disk is full"));
    }

    #[test]
    fn theme_toggle_and_delete_confirmation_safety() {
        let mut app = DriveQuiltApp {
            theme_mode: ThemeMode::AmoledBlack,
            ..DriveQuiltApp::default()
        };
        assert!(app.is_dark());
        let _ = update(&mut app, Message::CycleTheme);
        assert_eq!(app.theme_mode, ThemeMode::LiquidGlass);
        assert!(app.is_dark());
        let _ = update(&mut app, Message::CycleTheme);
        assert_eq!(app.theme_mode, ThemeMode::FrozenGlass);
        assert!(!app.is_dark());
        let _ = update(&mut app, Message::CycleTheme);
        assert_eq!(app.theme_mode, ThemeMode::White);
        assert!(!app.is_dark());
        let _ = update(&mut app, Message::CycleTheme);
        assert_eq!(app.theme_mode, ThemeMode::AmoledBlack);

        let entry = ExplorerEntry {
            name: "important.pdf".to_owned(),
            virtual_path: "/docs/important.pdf".to_owned(),
            provider_id: "docs".to_owned(),
            is_dir: false,
            kind_label: "file".to_owned(),
            size_bytes: Some(128),
            modified_at: None,
        };
        let _ = update(&mut app, Message::RequestDelete(vec![entry]));
        assert!(matches!(
            app.confirm_dialog,
            Some(ConfirmDialog::DeleteEntries(_))
        ));

        let _ = update(&mut app, Message::CancelConfirm);
        assert!(app.confirm_dialog.is_none());
    }

    #[test]
    fn sorting_keeps_directories_above_files() {
        let mut items = vec![
            ExplorerEntry {
                name: "a.txt".to_owned(),
                virtual_path: "/p/a.txt".to_owned(),
                provider_id: "p".to_owned(),
                is_dir: false,
                kind_label: "file".to_owned(),
                size_bytes: Some(10),
                modified_at: Some(200),
            },
            ExplorerEntry {
                name: "z-folder".to_owned(),
                virtual_path: "/p/z-folder".to_owned(),
                provider_id: "p".to_owned(),
                is_dir: true,
                kind_label: "dir".to_owned(),
                size_bytes: None,
                modified_at: Some(100),
            },
        ];
        sort_entries(&mut items, SortColumn::Name, SortDir::Asc);
        assert!(items[0].is_dir);
        assert_eq!(items[0].name, "z-folder");
    }

    #[test]
    fn duplicate_upload_warning_and_redundant_remove_confirmation_guard_state() {
        let mut app = DriveQuiltApp::default();
        let check = drivequilt_transfer::UploadDuplicateCheck {
            local_path: "C:/tmp/a.txt".to_owned(),
            size_bytes: 42,
            blake3_hex: "a".repeat(64),
            at_destination: vec![drivequilt_metadata::ContentCopy {
                entry_id: 1,
                account_label: "local".to_owned(),
                logical_path: "/a.txt".to_owned(),
                name: "a.txt".to_owned(),
                health_state: "online".to_owned(),
                indexed_at: 0,
                verified_at: Some(1),
                is_protected: false,
            }],
            elsewhere: Vec::new(),
        };
        let _ = update(
            &mut app,
            Message::UploadDuplicateChecked(
                PathBuf::from("C:/tmp/a.txt"),
                "/local/a.txt".to_owned(),
                Ok(check),
            ),
        );
        assert!(app.duplicates.pending_upload_warning.is_some());
        let _ = update(&mut app, Message::CancelPendingUpload);
        assert!(app.duplicates.pending_upload_warning.is_none());

        let _ = update(
            &mut app,
            Message::RequestRemoveRedundantCopy {
                entry_id: 9,
                path: "/backup/dup.txt".to_owned(),
                size_bytes: 42,
            },
        );
        assert!(matches!(
            app.confirm_dialog,
            Some(ConfirmDialog::RemoveRedundantCopy { entry_id: 9, .. })
        ));
    }
}
