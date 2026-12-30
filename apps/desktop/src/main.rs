//! `DriveQuilt` native GPU-accelerated `Iced` desktop application.
//!
//! Zero Electron, zero Node.js, zero bundled browser runtime.
//! All disk, network, keyring, and `SQLite` work executes off the UI thread.

// Suppress the blank Windows console window in release GUI builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod format;
mod state;
mod theme;
mod views;

use iced::{Size, Theme};
use state::DriveQuiltApp;

fn title(_app: &DriveQuiltApp) -> String {
    format!("DriveQuilt {}", env!("CARGO_PKG_VERSION"))
}

fn app_theme(app: &DriveQuiltApp) -> Theme {
    theme::active_theme(app.dark_mode)
}

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    iced::application(state::boot, state::update, views::view)
        .title(title)
        .theme(app_theme)
        .window_size(Size::new(1180.0, 740.0))
        .centered()
        .run()
}
