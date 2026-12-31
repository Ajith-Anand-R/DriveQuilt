//! `DriveQuilt` native GPU-accelerated `Iced` desktop application.
//!
//! Zero Electron, zero Node.js, zero bundled browser runtime.
//! All disk, network, keyring, OAuth, and `SQLite` work executes off the UI thread.

// Suppress the blank Windows console window in release GUI builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addon_look;
mod backend;
mod backup_service;
#[cfg(feature = "ui-capture")]
mod capture;
mod charts;
mod components;
mod copy_backend;
mod downloads_backend;
mod dual_pane;
mod format;
mod icons;
mod local_devices;
mod native_backend;
mod pool_backend;
mod rclone_backend;
mod single_instance;
mod state;
mod sync_backend;
mod theme;
mod tray;
mod vault_backend;
mod views;
mod watcher;

use iced::{Size, Theme, window};
use state::DriveQuiltApp;

fn title(app: &DriveQuiltApp) -> String {
    let section = match app.active_tab {
        state::NavTab::Home => {
            if app.has_no_providers() && !app.onboarding_dismissed {
                "Welcome"
            } else {
                "Home"
            }
        }
        state::NavTab::Files => "All Files",
        state::NavTab::Recent => "Recent Files",
        state::NavTab::Search => "Global Search",
        state::NavTab::Duplicates => "Verified Duplicates",
        state::NavTab::Transfers => "Transfers",
        state::NavTab::Storage => "Connected Storage",
        state::NavTab::Pools => "Storage Pools",
        state::NavTab::Sync => "Sync & Backup",
        state::NavTab::Protection => "Protection",
        state::NavTab::Vault => "Encryption Vault",
        state::NavTab::Analytics => "Storage Analytics",
        state::NavTab::Downloads => "QuiltFetch",
        state::NavTab::RecycleBin => "Recycle Bin",
        state::NavTab::Settings => "Settings",
    };
    format!("DriveQuilt — {section}")
}

fn app_theme(app: &DriveQuiltApp) -> Theme {
    theme::set_active_mode(app.theme_mode);
    theme::active_theme(app.is_dark())
}

/// Loads the official `DriveQuilt` 32×32 RGBA window icon from the embedded asset.
fn build_app_icon() -> Option<window::Icon> {
    const BYTES: &[u8] = include_bytes!("../assets/drivequilt-icon-32.rgba");
    window::icon::from_rgba(BYTES.to_vec(), 32, 32).ok()
}

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let launch_opts = single_instance::LaunchOptions::from_args(std::env::args());
    if launch_opts.uninstall {
        single_instance::run_uninstall();
        return Ok(());
    }

    #[cfg(feature = "ui-capture")]
    if capture::CapturePlan::from_env().is_some() {
        return iced::application(
            || {
                let plan =
                    capture::CapturePlan::from_env().unwrap_or_else(capture::CapturePlan::empty);
                capture::CaptureApp::boot(plan)
            },
            capture::CaptureApp::update,
            capture::CaptureApp::view,
        )
        .default_font(theme::ui_font())
        .theme(capture::CaptureApp::theme)
        .scale_factor(capture::CaptureApp::scale_factor)
        .window(window::Settings {
            size: Size::new(1280.0, 720.0),
            position: window::Position::Centered,
            ..window::Settings::default()
        })
        .run();
    }

    if matches!(
        single_instance::acquire_or_forward(&launch_opts),
        single_instance::InstanceAcquire::ForwardedAndExit
    ) {
        return Ok(());
    }

    backup_service::ensure_started();
    tray::ensure_created();

    let boot_opts = launch_opts.clone();
    let res = iced::application(
        move || state::boot_with_options(&boot_opts),
        state::update,
        views::view,
    )
    .title(title)
    .default_font(theme::ui_font())
    .theme(app_theme)
    .subscription(state::subscription)
    .window(window::Settings {
        size: Size::new(1280.0, 780.0),
        min_size: Some(Size::new(920.0, 600.0)),
        position: window::Position::Centered,
        icon: build_app_icon(),
        exit_on_close_request: false,
        ..window::Settings::default()
    })
    .run();
    tray::destroy();
    backup_service::shutdown();
    watcher::shutdown();
    single_instance::cleanup_lock();
    res
}
