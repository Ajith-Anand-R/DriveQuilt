//! Calm, high-contrast Light & Dark theme definitions for `DriveQuilt` Desktop.

use iced::{Color, Theme, theme::Palette};

/// Returns the active [`Theme`] based on user preference.
#[must_use]
pub(crate) fn active_theme(dark_mode: bool) -> Theme {
    if dark_mode {
        Theme::custom(
            "DriveQuilt Dark".to_owned(),
            Palette {
                background: Color::from_rgb8(0x0F, 0x17, 0x2A), // Slate 900
                text: Color::from_rgb8(0xE2, 0xE8, 0xF0),       // Slate 200
                primary: Color::from_rgb8(0x63, 0x66, 0xF1),    // Indigo 500
                success: Color::from_rgb8(0x22, 0xC5, 0x5E),    // Green 500
                warning: Color::from_rgb8(0xF5, 0x9E, 0x0B),    // Amber 500
                danger: Color::from_rgb8(0xEF, 0x44, 0x44),     // Red 500
            },
        )
    } else {
        Theme::custom(
            "DriveQuilt Light".to_owned(),
            Palette {
                background: Color::from_rgb8(0xF8, 0xFA, 0xFC), // Slate 50
                text: Color::from_rgb8(0x0F, 0x17, 0x2A),       // Slate 900
                primary: Color::from_rgb8(0x4F, 0x46, 0xE5),    // Indigo 600
                success: Color::from_rgb8(0x16, 0xA3, 0x4A),    // Green 600
                warning: Color::from_rgb8(0xB4, 0x53, 0x09),    // Amber 700
                danger: Color::from_rgb8(0xDC, 0x26, 0x26),     // Red 600
            },
        )
    }
}

/// Subtle surface tint for cards and sidebar panels.
#[must_use]
pub(crate) const fn card_bg(dark_mode: bool) -> Color {
    if dark_mode {
        Color::from_rgb(0.098, 0.137, 0.220)
    } else {
        Color::WHITE
    }
}

/// Subtle border stroke color for cards and dividers.
#[must_use]
pub(crate) const fn border_color(dark_mode: bool) -> Color {
    if dark_mode {
        Color::from_rgb(0.18, 0.24, 0.35)
    } else {
        Color::from_rgb(0.84, 0.87, 0.91)
    }
}

/// Muted secondary text color maintaining high readability.
#[must_use]
pub(crate) const fn muted_text(dark_mode: bool) -> Color {
    if dark_mode {
        Color::from_rgb(0.58, 0.64, 0.72)
    } else {
        Color::from_rgb(0.39, 0.45, 0.55)
    }
}
