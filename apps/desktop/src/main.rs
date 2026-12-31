//! `DriveQuilt` native GPU-accelerated `Iced` desktop application.
//!
//! Zero Electron, zero Node.js, zero bundled browser runtime.
//! All disk, network, keyring, OAuth, and `SQLite` work executes off the UI thread.

// Suppress the blank Windows console window in release GUI builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
#[cfg(feature = "ui-capture")]
mod capture;
mod charts;
mod components;
mod copy_backend;
mod dual_pane;
mod format;
mod icons;
mod native_backend;
mod pool_backend;
mod state;
mod sync_backend;
mod theme;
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
        state::NavTab::Vault => "Encryption Vault",
        state::NavTab::Analytics => "Storage Analytics",
        state::NavTab::Settings => "Settings",
    };
    format!("DriveQuilt — {section}")
}

fn app_theme(app: &DriveQuiltApp) -> Theme {
    theme::active_theme(app.is_dark())
}

/// Generates a crisp 32×32 RGBA `DriveQuilt` geometric quilt emblem window icon.
fn build_app_icon() -> Option<window::Icon> {
    const S: usize = 32;
    let mut rgba = vec![0u8; S * S * 4];
    let tiles = [
        (3usize, 3usize, 14usize, 14usize, [0x14u8, 0xB8, 0xA6, 0xFF]),
        (17, 3, 28, 14, [0x14, 0xB8, 0xA6, 0xB8]),
        (3, 17, 14, 28, [0x14, 0xB8, 0xA6, 0xB8]),
        (17, 17, 28, 28, [0x0D, 0x94, 0x88, 0x7A]),
    ];
    for (x0, y0, x1, y1, color) in tiles {
        for y in y0..y1 {
            for x in x0..x1 {
                let corner = (x == x0 || x == x1 - 1) && (y == y0 || y == y1 - 1);
                if corner {
                    continue;
                }
                let idx = (y * S + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        }
    }
    // Bright emerald center dot in the lower-right tile.
    for y in 20..25usize {
        for x in 20..25usize {
            if (x == 20 || x == 24) && (y == 20 || y == 24) {
                continue;
            }
            let idx = (y * S + x) * 4;
            rgba[idx..idx + 4].copy_from_slice(&[0x5E, 0xEA, 0xD4, 0xFF]);
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let dim = S as u32;
    window::icon::from_rgba(rgba, dim, dim).ok()
}

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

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
        .theme(capture::CaptureApp::theme)
        .scale_factor(capture::CaptureApp::scale_factor)
        .window(window::Settings {
            size: Size::new(1280.0, 720.0),
            position: window::Position::Centered,
            ..window::Settings::default()
        })
        .run();
    }

    let res = iced::application(state::boot, state::update, views::view)
        .title(title)
        .theme(app_theme)
        .subscription(state::subscription)
        .window(window::Settings {
            size: Size::new(1280.0, 780.0),
            min_size: Some(Size::new(920.0, 600.0)),
            position: window::Position::Centered,
            icon: build_app_icon(),
            ..window::Settings::default()
        })
        .run();
    watcher::shutdown();
    res
}
