//! Elm-architecture application state, navigation tabs, and message definitions.

use std::path::PathBuf;

use drivequilt_metadata::{TransferJobRecord, TransferJobState, TransferOpKind};
use iced::Task;

use crate::backend::{self, DashboardSnapshot, ExplorerEntry, ExplorerListing, SearchOutcome};
use crate::format::{join_virtual_path, parent_virtual_path};

/// Primary navigation sections inside the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NavTab {
    /// Combined storage summary, provider health, and index status.
    #[default]
    Dashboard,
    /// Unified virtual file explorer across online & offline providers.
    Explorer,
    /// Global `SQLite` FTS5 search.
    Search,
    /// Persistent `transfer_jobs` queue manager.
    Transfers,
    /// Connect/remove accounts and toggle light/dark theme.
    Accounts,
}

/// Confirmable pending destructive action (prevents accidental deletes).
#[derive(Debug, Clone)]
pub(crate) struct PendingDelete {
    /// Unified virtual path to delete.
    pub(crate) virtual_path: String,
    /// Whether target is an empty directory.
    pub(crate) is_dir: bool,
}

/// Root state for the `DriveQuilt` native `Iced` desktop application.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct DriveQuiltApp {
    /// Active navigation section.
    pub(crate) active_tab: NavTab,
    /// Theme toggle (`true` = dark Slate/Indigo).
    pub(crate) dark_mode: bool,
    /// Status banner message (shown subtly in footer).
    pub(crate) status_message: String,
    /// Whether the last status message represents an error.
    pub(crate) status_is_error: bool,
    /// Whether an async backend operation is currently running.
    pub(crate) busy: bool,

    // Dashboard state
    /// Last loaded dashboard snapshot.
    pub(crate) dashboard: Option<DashboardSnapshot>,

    // Explorer state
    /// Current virtual directory path.
    pub(crate) current_path: String,
    /// Current directory entries.
    pub(crate) explorer_entries: Vec<ExplorerEntry>,
    /// True if explorer listing came from offline `SQLite` cache.
    pub(crate) explorer_offline: bool,
    /// Currently selected entry for metadata inspector.
    pub(crate) selected_entry: Option<ExplorerEntry>,
    /// New folder name input.
    pub(crate) new_dir_name: String,
    /// Destination virtual path for queueing Copy/Move from explorer.
    pub(crate) transfer_dst_input: String,
    /// Explicit confirmation state before deleting.
    pub(crate) pending_delete: Option<PendingDelete>,

    // Search state
    /// Current search query input.
    pub(crate) search_query: String,
    /// Last search outcome from `drivequilt_search`.
    pub(crate) search_outcome: Option<SearchOutcome>,
    /// Pagination offset for search results.
    pub(crate) search_offset: usize,

    // Transfer queue state
    /// Current rows from `transfer_jobs`.
    pub(crate) transfers: Vec<TransferJobRecord>,

    // Accounts wizard inputs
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
}

impl Default for DriveQuiltApp {
    fn default() -> Self {
        Self {
            active_tab: NavTab::Dashboard,
            dark_mode: true,
            status_message: "Loading DriveQuilt storage overview…".to_owned(),
            status_is_error: false,
            busy: true,
            dashboard: None,
            current_path: "/".to_owned(),
            explorer_entries: Vec::new(),
            explorer_offline: false,
            selected_entry: None,
            new_dir_name: String::new(),
            transfer_dst_input: String::new(),
            pending_delete: None,
            search_query: String::new(),
            search_outcome: None,
            search_offset: 0,
            transfers: Vec::new(),
            add_local_id: String::new(),
            add_local_name: String::new(),
            add_local_path: String::new(),
            add_gdrive_id: String::new(),
            add_gdrive_name: String::new(),
            add_gdrive_full: false,
        }
    }
}

/// Messages processed by [`update`].
#[derive(Debug, Clone)]
pub(crate) enum Message {
    /// Switch active sidebar tab.
    SwitchTab(NavTab),
    /// Toggle between Dark and Light themes.
    ToggleTheme,
    /// Refresh Dashboard, Explorer, and Transfer queue.
    RefreshAll,
    /// Async dashboard load completed.
    DashboardLoaded(Result<DashboardSnapshot, String>),
    /// Trigger indexing of all online providers into `SQLite` + FTS5.
    IndexAll,
    /// Indexing finished.
    ActionDone(Result<String, String>),

    // Explorer
    /// Navigate to a virtual directory path.
    NavigateTo(String),
    /// Navigate one directory level up.
    NavigateUp,
    /// Directory listing completed.
    ListingLoaded(Result<ExplorerListing, String>),
    /// Select an entry to inspect metadata / actions.
    SelectEntry(ExplorerEntry),
    /// Clear selected entry inspector.
    ClearSelection,
    /// Update new folder input.
    NewDirInput(String),
    /// Create new folder inside `current_path`.
    CreateDir,
    /// Update copy/move destination input.
    TransferDstInput(String),
    /// Queue a durable copy or move for selected entry.
    QueueSelected(TransferOpKind),
    /// Ask user to confirm deletion.
    RequestDelete(ExplorerEntry),
    /// Cancel pending delete confirmation.
    CancelDelete,
    /// Confirm and execute pending deletion.
    ConfirmDelete,

    // Search
    /// Update search query input.
    SearchQueryChanged(String),
    /// Execute search at page offset 0.
    RunSearch,
    /// Paginate search results forward/backward.
    SearchPageOffset(usize),
    /// Search completed.
    SearchLoaded(Result<SearchOutcome, String>),
    /// Jump to Explorer parent directory of a search hit.
    OpenSearchHit(String),

    // Transfers
    /// Reload transfer queue from `SQLite`.
    RefreshTransfers,
    /// Transfer list loaded.
    TransfersLoaded(Result<Vec<TransferJobRecord>, String>),
    /// Execute all ready queued jobs.
    RunTransferQueue,
    /// Pause/resume/cancel/retry one job.
    ControlTransfer(String, TransferJobState),
    /// Delete finished jobs from journal.
    ClearFinishedTransfers,

    // Accounts
    /// Update local provider ID input.
    LocalIdInput(String),
    /// Update local provider display name input.
    LocalNameInput(String),
    /// Update local provider path input.
    LocalPathInput(String),
    /// Open native OS folder dialog (`rfd`).
    BrowseLocalFolder,
    /// Native folder picker returned a path.
    LocalFolderPicked(Option<PathBuf>),
    /// Save new local filesystem provider.
    AddLocalProvider,
    /// Update Google Drive account ID slug input.
    GdriveIdInput(String),
    /// Update Google Drive display name input.
    GdriveNameInput(String),
    /// Toggle Google Drive scope between `drive.file` and `drive`.
    GdriveFullAccessToggled(bool),
    /// Register new Google Drive account entry.
    AddGdriveAccount,
    /// Remove a configured provider (never deletes files).
    RemoveProvider(String),
}

/// Initializes state and fires initial non-blocking backend loads.
pub(crate) fn boot() -> (DriveQuiltApp, Task<Message>) {
    let app = DriveQuiltApp::default();
    let task = Task::batch([
        Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
        Task::perform(
            backend::list_virtual_dir("/".to_owned()),
            Message::ListingLoaded,
        ),
        Task::perform(backend::list_transfers(), Message::TransfersLoaded),
    ]);
    (app, task)
}

/// Handles a [`Message`] and returns any follow-up async [`Task`].
pub(crate) fn update(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::SwitchTab(tab) => handle_switch_tab(app, tab),
        Message::ToggleTheme => {
            app.dark_mode = !app.dark_mode;
            Task::none()
        }
        Message::RefreshAll => {
            set_status(app, "Refreshing storage state…", false, true);
            Task::batch([
                Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
                Task::perform(
                    backend::list_virtual_dir(app.current_path.clone()),
                    Message::ListingLoaded,
                ),
                Task::perform(backend::list_transfers(), Message::TransfersLoaded),
            ])
        }
        Message::DashboardLoaded(res) => {
            app.busy = false;
            match res {
                Ok(snap) => {
                    let count = snap.providers.len();
                    app.dashboard = Some(snap);
                    set_status(app, format!("Loaded {count} provider(s)."), false, false);
                }
                Err(err) => set_status(app, err, true, false),
            }
            Task::none()
        }
        Message::IndexAll => {
            set_status(app, "Indexing online providers into SQLite…", false, true);
            Task::perform(backend::index_all_providers(), Message::ActionDone)
        }
        Message::ActionDone(res) => handle_action_done(app, res),
        Message::NavigateTo(_)
        | Message::NavigateUp
        | Message::ListingLoaded(_)
        | Message::SelectEntry(_)
        | Message::ClearSelection
        | Message::NewDirInput(_)
        | Message::CreateDir
        | Message::TransferDstInput(_)
        | Message::QueueSelected(_)
        | Message::RequestDelete(_)
        | Message::CancelDelete
        | Message::ConfirmDelete => handle_explorer(app, message),
        Message::SearchQueryChanged(_)
        | Message::RunSearch
        | Message::SearchPageOffset(_)
        | Message::SearchLoaded(_)
        | Message::OpenSearchHit(_) => handle_search(app, message),
        Message::RefreshTransfers
        | Message::TransfersLoaded(_)
        | Message::RunTransferQueue
        | Message::ControlTransfer(_, _)
        | Message::ClearFinishedTransfers => handle_transfers(app, message),
        Message::LocalIdInput(_)
        | Message::LocalNameInput(_)
        | Message::LocalPathInput(_)
        | Message::BrowseLocalFolder
        | Message::LocalFolderPicked(_)
        | Message::AddLocalProvider
        | Message::GdriveIdInput(_)
        | Message::GdriveNameInput(_)
        | Message::GdriveFullAccessToggled(_)
        | Message::AddGdriveAccount
        | Message::RemoveProvider(_) => handle_accounts(app, message),
    }
}

fn handle_switch_tab(app: &mut DriveQuiltApp, tab: NavTab) -> Task<Message> {
    app.active_tab = tab;
    app.pending_delete = None;
    match tab {
        NavTab::Dashboard => Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
        NavTab::Explorer => Task::perform(
            backend::list_virtual_dir(app.current_path.clone()),
            Message::ListingLoaded,
        ),
        NavTab::Transfers => Task::perform(backend::list_transfers(), Message::TransfersLoaded),
        NavTab::Search | NavTab::Accounts => Task::none(),
    }
}

fn handle_action_done(app: &mut DriveQuiltApp, res: Result<String, String>) -> Task<Message> {
    match res {
        Ok(msg) => {
            set_status(app, msg, false, false);
            Task::batch([
                Task::perform(backend::load_dashboard(), Message::DashboardLoaded),
                Task::perform(
                    backend::list_virtual_dir(app.current_path.clone()),
                    Message::ListingLoaded,
                ),
                Task::perform(backend::list_transfers(), Message::TransfersLoaded),
            ])
        }
        Err(err) => {
            set_status(app, err, true, false);
            Task::none()
        }
    }
}

fn handle_explorer(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::NavigateTo(path) => {
            app.selected_entry = None;
            app.pending_delete = None;
            set_status(app, format!("Opening {path}…"), false, true);
            Task::perform(backend::list_virtual_dir(path), Message::ListingLoaded)
        }
        Message::NavigateUp => {
            let parent = parent_virtual_path(&app.current_path);
            app.selected_entry = None;
            app.pending_delete = None;
            Task::perform(backend::list_virtual_dir(parent), Message::ListingLoaded)
        }
        Message::ListingLoaded(res) => {
            match res {
                Ok(listing) => {
                    let count = listing.entries.len();
                    let label = if listing.is_offline_cache {
                        format!("{} ({count} cached offline entries)", listing.path)
                    } else {
                        format!("{} ({count} entries)", listing.path)
                    };
                    app.current_path = listing.path;
                    app.explorer_offline = listing.is_offline_cache;
                    app.explorer_entries = listing.entries;
                    set_status(app, label, false, false);
                }
                Err(err) => set_status(app, err, true, false),
            }
            Task::none()
        }
        Message::SelectEntry(entry) => {
            app.transfer_dst_input.clone_from(&entry.virtual_path);
            app.selected_entry = Some(entry);
            app.pending_delete = None;
            Task::none()
        }
        Message::ClearSelection => {
            app.selected_entry = None;
            app.pending_delete = None;
            Task::none()
        }
        Message::NewDirInput(val) => {
            app.new_dir_name = val;
            Task::none()
        }
        Message::CreateDir => {
            let name = app.new_dir_name.trim().to_owned();
            if name.is_empty() || app.current_path == "/" {
                set_status(app, "Open a provider and enter a folder name.", true, false);
                return Task::none();
            }
            let target = join_virtual_path(&app.current_path, &name);
            app.new_dir_name.clear();
            set_status(app, format!("Creating {target}…"), false, true);
            Task::perform(backend::create_virtual_dir(target), Message::ActionDone)
        }
        Message::TransferDstInput(val) => {
            app.transfer_dst_input = val;
            Task::none()
        }
        Message::QueueSelected(op) => {
            let Some(entry) = app.selected_entry.as_ref() else {
                set_status(app, "Select a file first.", true, false);
                return Task::none();
            };
            if entry.is_dir {
                set_status(
                    app,
                    "Select a file (not a folder) to transfer.",
                    true,
                    false,
                );
                return Task::none();
            }
            let dst = app.transfer_dst_input.trim().to_owned();
            if dst.is_empty() {
                set_status(app, "Enter a destination virtual path.", true, false);
                return Task::none();
            }
            let src = entry.virtual_path.clone();
            set_status(app, "Queueing transfer job…", false, true);
            Task::perform(backend::enqueue_transfer(op, src, dst), Message::ActionDone)
        }
        Message::RequestDelete(entry) => {
            app.pending_delete = Some(PendingDelete {
                virtual_path: entry.virtual_path,
                is_dir: entry.is_dir,
            });
            Task::none()
        }
        Message::CancelDelete => {
            app.pending_delete = None;
            Task::none()
        }
        Message::ConfirmDelete => {
            let Some(pending) = app.pending_delete.take() else {
                return Task::none();
            };
            app.selected_entry = None;
            set_status(
                app,
                format!("Deleting {}…", pending.virtual_path),
                false,
                true,
            );
            Task::perform(
                backend::delete_virtual_entry(pending.virtual_path, pending.is_dir),
                Message::ActionDone,
            )
        }
        _ => Task::none(),
    }
}

fn handle_search(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
        Message::SearchQueryChanged(q) => {
            app.search_query = q;
            Task::none()
        }
        Message::RunSearch => {
            app.search_offset = 0;
            let q = app.search_query.clone();
            set_status(app, "Searching metadata index…", false, true);
            Task::perform(backend::run_search(q, 0), Message::SearchLoaded)
        }
        Message::SearchPageOffset(offset) => {
            app.search_offset = offset;
            let q = app.search_query.clone();
            Task::perform(backend::run_search(q, offset), Message::SearchLoaded)
        }
        Message::SearchLoaded(res) => {
            match res {
                Ok(out) => {
                    let count = out.hits.len();
                    let ms = out.elapsed_us / 1000;
                    app.search_outcome = Some(out);
                    set_status(
                        app,
                        format!("Found {count} hit(s) in {ms} ms."),
                        false,
                        false,
                    );
                }
                Err(err) => set_status(app, err, true, false),
            }
            Task::none()
        }
        Message::OpenSearchHit(vp) => {
            let parent = parent_virtual_path(&vp);
            app.active_tab = NavTab::Explorer;
            Task::perform(backend::list_virtual_dir(parent), Message::ListingLoaded)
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
                Err(err) => set_status(app, err, true, false),
            }
            Task::none()
        }
        Message::RunTransferQueue => {
            set_status(app, "Running durable transfer queue…", false, true);
            Task::perform(backend::run_transfer_queue(), Message::ActionDone)
        }
        Message::ControlTransfer(id, target) => {
            Task::perform(backend::control_transfer(id, target), Message::ActionDone)
        }
        Message::ClearFinishedTransfers => {
            Task::perform(backend::clear_finished_transfers(), Message::ActionDone)
        }
        _ => Task::none(),
    }
}

fn handle_accounts(app: &mut DriveQuiltApp, message: Message) -> Task<Message> {
    match message {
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
            if app.add_local_id.is_empty()
                && let Some(stem) = path.file_name().and_then(|s| s.to_str())
            {
                app.add_local_id = stem
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
            }
            Task::none()
        }
        Message::AddLocalProvider => {
            let id = std::mem::take(&mut app.add_local_id);
            let name = std::mem::take(&mut app.add_local_name);
            let path = std::mem::take(&mut app.add_local_path);
            set_status(app, "Adding local provider…", false, true);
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
        Message::AddGdriveAccount => {
            let id = std::mem::take(&mut app.add_gdrive_id);
            let name = std::mem::take(&mut app.add_gdrive_name);
            let full = app.add_gdrive_full;
            app.add_gdrive_full = false;
            Task::perform(
                backend::add_gdrive_account(id, name, full),
                Message::ActionDone,
            )
        }
        Message::RemoveProvider(id) => {
            Task::perform(backend::remove_provider(id), Message::ActionDone)
        }
        _ => Task::none(),
    }
}

fn set_status(app: &mut DriveQuiltApp, msg: impl Into<String>, is_error: bool, busy: bool) {
    app.status_message = msg.into();
    app.status_is_error = is_error;
    app.busy = busy;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_toggle_and_delete_confirmation_safety() {
        let mut app = DriveQuiltApp::default();
        assert!(app.dark_mode);
        let _ = update(&mut app, Message::ToggleTheme);
        assert!(!app.dark_mode);

        let entry = ExplorerEntry {
            name: "important.pdf".to_owned(),
            virtual_path: "/docs/important.pdf".to_owned(),
            is_dir: false,
            kind_label: "file".to_owned(),
            size_bytes: Some(128),
            modified_at: None,
        };
        let _ = update(&mut app, Message::RequestDelete(entry));
        assert!(app.pending_delete.is_some());

        let _ = update(&mut app, Message::CancelDelete);
        assert!(app.pending_delete.is_none());
    }
}
