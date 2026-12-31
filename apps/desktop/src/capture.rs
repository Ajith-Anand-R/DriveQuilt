//! Opt-in framebuffer screenshot capture driver (`--features ui-capture`) for visual QA.
//!
//! Never compiled into default production builds. Reads `DRIVEQUILT_CAPTURE_DIR` and
//! `DRIVEQUILT_CAPTURE_MODE` (`onboarding`, `populated`, `hidpi`, `file-intelligence`
//! or `copy-placement`), navigates selected screens
//! in both Dark and Light themes at `1280×720`, `1920×1080`, and simulated `1.5×` DPI,
//! captures rendered framebuffer RGBA images via `iced::window::screenshot`, and exits.

use std::path::PathBuf;
use std::time::Duration;

use iced::{Size, Task, window};

use crate::state::{self, ConnectProviderKind, DriveQuiltApp, ExplorerViewMode, Message, NavTab};
use crate::theme::ThemeMode;

/// One scripted UI step before taking a real GPU screenshot.
struct Shot {
    name: &'static str,
    size: Option<Size>,
    delay_ms: u64,
    actions: Vec<Action>,
}

enum Action {
    Theme(ThemeMode),
    Tab(NavTab),
    Nav(String),
    ViewMode(ExplorerViewMode),
    Sidebar(bool),
    Search(String),
    SelectFirstFile,
    FindSelectedCopies,
    ManageSelectedCopies,
    CopyDestination(String),
    PreviewCopyPlacement,
    ConnectModal(Option<ConnectProviderKind>),
    ToggleDualPane,
    OpenRecycleBin,
    RunNativeAnalysis,
    OpenContextFirstFile,
    OpenPropertiesFirstFile,
    CloseOverlays,
}

/// Active screenshot script state.
pub(crate) struct CapturePlan {
    out_dir: PathBuf,
    shots: Vec<Shot>,
    index: usize,
    scale_factor: f32,
}

impl CapturePlan {
    /// Returns a capture plan if `DRIVEQUILT_CAPTURE_DIR` is set.
    pub(crate) fn from_env() -> Option<Self> {
        let dir = std::env::var_os("DRIVEQUILT_CAPTURE_DIR")?;
        let mode =
            std::env::var("DRIVEQUILT_CAPTURE_MODE").unwrap_or_else(|_| "populated".to_owned());
        let scale_factor: f32 = std::env::var("DRIVEQUILT_CAPTURE_SCALE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1.0);
        let out_dir = PathBuf::from(dir);
        if let Err(error) = std::fs::create_dir_all(&out_dir) {
            tracing::error!(%error, "could not create screenshot output directory");
            std::process::exit(1);
        }
        let shots = if mode == "onboarding" {
            onboarding_shots()
        } else if mode == "copy-placement" {
            copy_placement_shots()
        } else if mode == "file-intelligence" {
            file_intelligence_shots()
        } else if mode == "hidpi" {
            hidpi_shots()
        } else {
            populated_shots()
        };
        Some(Self {
            out_dir,
            shots,
            index: 0,
            scale_factor,
        })
    }

    pub(crate) fn empty() -> Self {
        Self {
            out_dir: PathBuf::from("."),
            shots: Vec::new(),
            index: 0,
            scale_factor: 1.0,
        }
    }

    pub(crate) const fn scale_factor(&self) -> f32 {
        self.scale_factor
    }
}

fn onboarding_shots() -> Vec<Shot> {
    vec![
        Shot {
            name: "onboarding_dark_1280x720",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 900,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Home),
            ],
        },
        Shot {
            name: "onboarding_light_1280x720",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
    ]
}

fn file_intelligence_shots() -> Vec<Shot> {
    vec![
        Shot {
            name: "file_intelligence_explorer",
            size: Some(Size::new(1440.0, 900.0)),
            delay_ms: 1200,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Nav("/workspace".to_owned()),
            ],
        },
        Shot {
            name: "file_intelligence_dark",
            size: None,
            delay_ms: 1200,
            actions: vec![Action::SelectFirstFile, Action::FindSelectedCopies],
        },
        Shot {
            name: "file_intelligence_light",
            size: None,
            delay_ms: 600,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
    ]
}

fn copy_placement_shots() -> Vec<Shot> {
    vec![
        Shot {
            name: "copy_placement_explorer",
            size: Some(Size::new(1600.0, 1100.0)),
            delay_ms: 1200,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Nav("/workspace".to_owned()),
            ],
        },
        Shot {
            name: "copy_placement_open",
            size: None,
            delay_ms: 1000,
            actions: vec![Action::SelectFirstFile, Action::ManageSelectedCopies],
        },
        Shot {
            name: "copy_placement_dark",
            size: None,
            delay_ms: 1200,
            actions: vec![
                Action::CopyDestination("/backup/new-copy.md".to_owned()),
                Action::PreviewCopyPlacement,
            ],
        },
        Shot {
            name: "copy_placement_light",
            size: None,
            delay_ms: 600,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "copy_placement_conflict",
            size: None,
            delay_ms: 1200,
            actions: vec![
                Action::CopyDestination("/backup/report-backup.md".to_owned()),
                Action::PreviewCopyPlacement,
            ],
        },
    ]
}

fn hidpi_shots() -> Vec<Shot> {
    vec![
        Shot {
            name: "dashboard_dark_hidpi_150",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 1000,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Home),
            ],
        },
        Shot {
            name: "explorer_light_hidpi_150",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 600,
            actions: vec![
                Action::Theme(ThemeMode::White),
                Action::Tab(NavTab::Files),
                Action::Nav("/workspace".to_owned()),
            ],
        },
    ]
}

fn populated_explorer_shots() -> Vec<Shot> {
    vec![
        Shot {
            name: "dashboard_dark_1280x720",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 1100,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Home),
            ],
        },
        Shot {
            name: "dashboard_light_1280x720",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 400,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "dashboard_dark_1920x1080",
            size: Some(Size::new(1920.0, 1080.0)),
            delay_ms: 450,
            actions: vec![Action::Theme(ThemeMode::AmoledBlack)],
        },
        Shot {
            name: "sidebar_collapsed_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Sidebar(true)],
        },
        Shot {
            name: "explorer_list_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 700,
            actions: vec![
                Action::Sidebar(false),
                Action::ViewMode(ExplorerViewMode::List),
                Action::Nav("/workspace".to_owned()),
            ],
        },
        Shot {
            name: "explorer_details_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 450,
            actions: vec![Action::SelectFirstFile],
        },
        Shot {
            name: "explorer_list_light",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "explorer_compact_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 400,
            actions: vec![
                Action::CloseOverlays,
                Action::Theme(ThemeMode::AmoledBlack),
                Action::ViewMode(ExplorerViewMode::Compact),
            ],
        },
        Shot {
            name: "context_menu_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![
                Action::ViewMode(ExplorerViewMode::List),
                Action::OpenContextFirstFile,
            ],
        },
        Shot {
            name: "properties_modal_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::OpenPropertiesFirstFile],
        },
        Shot {
            name: "explorer_grid_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![
                Action::CloseOverlays,
                Action::Theme(ThemeMode::AmoledBlack),
                Action::ViewMode(ExplorerViewMode::Grid),
            ],
        },
        Shot {
            name: "explorer_dual_pane_dark",
            size: Some(Size::new(1440.0, 820.0)),
            delay_ms: 550,
            actions: vec![
                Action::ViewMode(ExplorerViewMode::List),
                Action::ToggleDualPane,
            ],
        },
        Shot {
            name: "explorer_dual_pane_light",
            size: Some(Size::new(1440.0, 820.0)),
            delay_ms: 400,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
    ]
}

#[allow(clippy::too_many_lines)]
fn populated_shots() -> Vec<Shot> {
    let mut shots = populated_explorer_shots();
    shots.extend([
        Shot {
            name: "recent_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 600,
            actions: vec![Action::Tab(NavTab::Recent)],
        },
        Shot {
            name: "recent_light",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "search_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 650,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Search("report".to_owned()),
            ],
        },
        Shot {
            name: "transfers_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 550,
            actions: vec![Action::Tab(NavTab::Transfers)],
        },
        Shot {
            name: "transfers_light",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "storage_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 600,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Storage),
            ],
        },
        Shot {
            name: "pools_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 550,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Pools),
            ],
        },
        Shot {
            name: "sync_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 550,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Sync),
            ],
        },
        Shot {
            name: "vault_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 550,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Vault),
            ],
        },
        Shot {
            name: "connect_modal_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 300,
            actions: vec![Action::ConnectModal(Some(ConnectProviderKind::WebDav))],
        },
        Shot {
            name: "analytics_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 900,
            actions: vec![
                Action::ConnectModal(None),
                Action::Tab(NavTab::Analytics),
                Action::RunNativeAnalysis,
            ],
        },
        Shot {
            name: "analytics_light",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "settings_dark",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Settings),
            ],
        },
        Shot {
            name: "settings_light",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::White)],
        },
        Shot {
            name: "settings_liquid_glass",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::LiquidGlass)],
        },
        Shot {
            name: "settings_frozen_glass",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 350,
            actions: vec![Action::Theme(ThemeMode::FrozenGlass)],
        },
        Shot {
            name: "home_liquid_glass",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 400,
            actions: vec![
                Action::Theme(ThemeMode::LiquidGlass),
                Action::Tab(NavTab::Home),
            ],
        },
        Shot {
            name: "home_frozen_glass",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 400,
            actions: vec![Action::Theme(ThemeMode::FrozenGlass)],
        },
        Shot {
            name: "downloads_amoled",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 400,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::Tab(NavTab::Downloads),
            ],
        },
        Shot {
            name: "recycle_bin_amoled",
            size: Some(Size::new(1280.0, 720.0)),
            delay_ms: 850,
            actions: vec![
                Action::Theme(ThemeMode::AmoledBlack),
                Action::OpenRecycleBin,
            ],
        },
    ]);
    shots
}

/// Wrapper message for capture harness.
#[derive(Debug, Clone)]
pub(crate) enum CaptureMsg {
    App(Box<Message>),
    StepReady,
    GotScreenshot(window::Screenshot),
}

fn app_message(message: Message) -> CaptureMsg {
    CaptureMsg::App(Box::new(message))
}

pub(crate) struct CaptureApp {
    inner: DriveQuiltApp,
    plan: CapturePlan,
}

impl CaptureApp {
    pub(crate) fn boot(plan: CapturePlan) -> (Self, Task<CaptureMsg>) {
        let (mut inner, init_task) = state::boot();
        let first_actions = plan.shots.first().map_or(&[][..], |shot| &shot.actions);
        let mut tasks = vec![init_task.map(app_message)];
        for action in first_actions {
            tasks.push(apply_action(&mut inner, action).map(app_message));
        }
        let app = Self { inner, plan };
        let delay = app.plan.shots.first().map_or(500, |s| s.delay_ms);
        let resize_task =
            app.plan
                .shots
                .first()
                .and_then(|s| s.size)
                .map_or_else(Task::none, |sz| {
                    window::oldest()
                        .then(move |id| id.map_or_else(Task::none, |wid| window::resize(wid, sz)))
                });
        let timer = Task::perform(
            async move { tokio::time::sleep(Duration::from_millis(delay)).await },
            |()| CaptureMsg::StepReady,
        );
        tasks.push(resize_task);
        tasks.push(timer);
        (app, Task::batch(tasks))
    }

    pub(crate) fn update(app: &mut Self, msg: CaptureMsg) -> Task<CaptureMsg> {
        match msg {
            CaptureMsg::App(m) => state::update(&mut app.inner, *m).map(app_message),
            CaptureMsg::StepReady => window::oldest().then(|id| {
                id.map_or_else(iced::exit, |wid| {
                    window::screenshot(wid).map(CaptureMsg::GotScreenshot)
                })
            }),
            CaptureMsg::GotScreenshot(shot) => {
                if let Some(spec) = app.plan.shots.get(app.plan.index) {
                    let bmp_path = app.plan.out_dir.join(format!("{}.bmp", spec.name));
                    if let Err(error) =
                        write_bmp(&bmp_path, shot.size.width, shot.size.height, &shot.rgba)
                    {
                        tracing::error!(%error, "could not persist captured screenshot");
                        std::process::exit(1);
                    }
                }
                app.plan.index += 1;
                if app.plan.index >= app.plan.shots.len() {
                    return iced::exit();
                }
                let next = &app.plan.shots[app.plan.index];
                let delay = next.delay_ms;
                let size_opt = next.size;
                let mut tasks: Vec<Task<CaptureMsg>> = Vec::new();
                for act in &next.actions {
                    let t = apply_action(&mut app.inner, act);
                    tasks.push(t.map(app_message));
                }
                if let Some(sz) = size_opt {
                    tasks.push(
                        window::oldest().then(move |id| {
                            id.map_or_else(Task::none, |wid| window::resize(wid, sz))
                        }),
                    );
                }
                tasks.push(Task::perform(
                    async move { tokio::time::sleep(Duration::from_millis(delay)).await },
                    |()| CaptureMsg::StepReady,
                ));
                Task::batch(tasks)
            }
        }
    }

    pub(crate) fn view(app: &Self) -> iced::Element<'_, CaptureMsg> {
        crate::views::view(&app.inner).map(app_message)
    }

    pub(crate) fn theme(app: &Self) -> iced::Theme {
        crate::theme::set_active_mode(app.inner.theme_mode);
        crate::theme::active_theme(app.inner.is_dark())
    }

    pub(crate) fn scale_factor(app: &Self) -> f32 {
        app.plan.scale_factor()
    }
}

fn apply_action(app: &mut DriveQuiltApp, action: &Action) -> Task<Message> {
    match action {
        Action::Theme(mode) => {
            app.theme_mode = *mode;
            Task::none()
        }
        Action::Tab(tab) => state::update(app, Message::SwitchTab(*tab)),
        Action::Nav(p) => state::update(app, Message::NavigateTo(p.clone())),
        Action::ViewMode(m) => {
            app.explorer_view_mode = *m;
            Task::none()
        }
        Action::Sidebar(c) => {
            app.sidebar_collapsed = *c;
            app.sidebar_anim = if *c { 0.0 } else { 1.0 };
            app.anim_active = false;
            Task::none()
        }
        Action::Search(q) => {
            app.search_query.clone_from(q);
            app.active_tab = NavTab::Search;
            state::update(app, Message::RunSearch)
        }
        Action::SelectFirstFile => {
            if let Some(entry) = app
                .explorer_entries
                .iter()
                .find(|e| {
                    !e.is_dir
                        && std::path::Path::new(&e.name)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                })
                .or_else(|| app.explorer_entries.iter().find(|e| !e.is_dir))
                .cloned()
            {
                state::update(app, Message::ClickEntry(entry))
            } else {
                Task::none()
            }
        }
        Action::FindSelectedCopies => {
            if let Some(path) = app
                .active_entry
                .as_ref()
                .map(|entry| entry.virtual_path.clone())
            {
                state::update(app, Message::FindFileCopies(path))
            } else {
                Task::none()
            }
        }
        Action::ManageSelectedCopies => {
            if let Some(path) = app
                .active_entry
                .as_ref()
                .map(|entry| entry.virtual_path.clone())
            {
                state::update(app, Message::ManageFileCopies(path))
            } else {
                Task::none()
            }
        }
        Action::CopyDestination(path) => state::update(app, Message::CopyTargetInput(path.clone())),
        Action::PreviewCopyPlacement => state::update(app, Message::PreviewCopyPlacement),
        Action::ConnectModal(kind) => {
            app.connect_modal = *kind;
            Task::none()
        }
        Action::ToggleDualPane => state::update(app, Message::ToggleDualPane),
        Action::OpenRecycleBin => state::update(app, Message::OpenRecycleBin),
        Action::RunNativeAnalysis => state::update(app, Message::RunNativeAnalysis),
        Action::OpenContextFirstFile => {
            if let Some(e) = app.explorer_entries.iter().find(|e| !e.is_dir).cloned() {
                state::update(app, Message::OpenContextMenu(e))
            } else {
                Task::none()
            }
        }
        Action::OpenPropertiesFirstFile => {
            if let Some(e) = app.explorer_entries.iter().find(|e| !e.is_dir).cloned() {
                state::update(app, Message::OpenProperties(e))
            } else {
                Task::none()
            }
        }
        Action::CloseOverlays => {
            app.context_menu_entry = None;
            app.properties_entry = None;
            app.details_panel_open = false;
            Task::none()
        }
    }
}

/// Writes an uncompressed 24-bit bottom-up BMP (zero dependencies, converted to PNG right after).
fn write_bmp(path: &PathBuf, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let row_stride = (width * 3).div_ceil(4) * 4;
    let img_size = row_stride * height;
    let file_size = 54 + img_size;
    let mut buf = Vec::with_capacity(file_size as usize);

    // BMP file header (14 bytes)
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&file_size.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&54u32.to_le_bytes());
    // DIB header BITMAPINFOHEADER (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // planes
    buf.extend_from_slice(&24u16.to_le_bytes()); // bpp
    buf.extend_from_slice(&0u32.to_le_bytes()); // compression
    buf.extend_from_slice(&img_size.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    let pad = (row_stride - width * 3) as usize;
    for y in (0..height).rev() {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            if i + 2 < rgba.len() {
                buf.push(rgba[i + 2]); // B
                buf.push(rgba[i + 1]); // G
                buf.push(rgba[i]); // R
            } else {
                buf.extend_from_slice(&[0, 0, 0]);
            }
        }
        buf.extend(std::iter::repeat_n(0u8, pad));
    }
    std::fs::write(path, buf)
}
