//! Centralized design system and visual tokens for `DriveQuilt` Desktop.
//!
//! Aesthetic direction: calm, restrained neutral canvas inspired by Linear,
//! Windows 11 Fluent Design, Spacedrive, and modern native desktop file managers,
//! paired with a distinctive Teal/Emerald accent and crisp accessible contrast.

use iced::widget::{button, checkbox, container, progress_bar, rule, scrollable, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector, theme::Palette};

/// User-selectable appearance preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ThemeMode {
    /// Deep neutral charcoal canvas with soft teal accents.
    #[default]
    Dark,
    /// Crisp light neutral canvas with deep teal accents.
    Light,
    /// Automatically follow the operating system light/dark appearance.
    System,
}

impl ThemeMode {
    /// Persisted string label.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    /// Parses a persisted string label cleanly.
    #[must_use]
    pub(crate) fn from_str_lossy(raw: &str) -> Self {
        match raw {
            "light" => Self::Light,
            "system" => Self::System,
            _ => Self::Dark,
        }
    }
}

/// Complete design token palette for the active theme.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tokens {
    // Surfaces (neutral hierarchy)
    /// Deepest application background behind main content.
    pub(crate) window_bg: Color,
    /// Navigation sidebar surface.
    pub(crate) sidebar_bg: Color,
    /// Top toolbar surface.
    pub(crate) topbar_bg: Color,
    /// Primary card / panel surface.
    pub(crate) surface: Color,
    /// Raised interactive surface (popovers, modals, details panel).
    pub(crate) surface_elevated: Color,
    /// Subtle hover fill for rows and ghost controls.
    pub(crate) surface_hover: Color,
    /// Selected / active row fill.
    pub(crate) surface_active: Color,
    /// Sunken neutral fill (skeletons, progress tracks, chips).
    pub(crate) surface_subtle: Color,
    /// Text input field background.
    pub(crate) input_bg: Color,
    /// Translucent backdrop scrim behind modal dialogs.
    pub(crate) overlay_scrim: Color,

    // Primary & secondary accents (distinctive teal/emerald)
    /// Primary accent fill (CTAs, active indicators, key chart segments).
    pub(crate) accent: Color,
    /// Hover shade of primary accent.
    pub(crate) accent_hover: Color,
    /// Pressed shade of primary accent.
    pub(crate) accent_pressed: Color,
    /// Soft tinted accent background (active nav item, info badges, selected row).
    pub(crate) accent_soft: Color,
    /// Accessible foreground text/icon drawn directly on `accent`.
    pub(crate) accent_text: Color,
    /// Secondary emerald accent for capacity / healthy emphasis.
    pub(crate) emerald: Color,

    // Text hierarchy
    /// Highest-contrast titles, filenames, primary values.
    pub(crate) text_primary: Color,
    /// Standard body copy and secondary labels.
    pub(crate) text_secondary: Color,
    /// Metadata, timestamps, subtle captions.
    pub(crate) text_muted: Color,
    /// Disabled controls.
    pub(crate) text_disabled: Color,

    // Semantic status colors (always paired with text/icon)
    /// Online / verified / completed.
    pub(crate) success: Color,
    /// Soft background tint for success badges.
    pub(crate) success_soft: Color,
    /// Warning / offline cache / shared quota / paused.
    pub(crate) warning: Color,
    /// Soft background tint for warning badges.
    pub(crate) warning_soft: Color,
    /// Error / destructive / failed.
    pub(crate) danger: Color,
    /// Soft background tint for danger badges.
    pub(crate) danger_soft: Color,
    /// Neutral informational highlight (sky/slate blue).
    pub(crate) info: Color,
    /// Soft background tint for info badges.
    pub(crate) info_soft: Color,

    // Provider chart & avatar accents (restrained, distinguishable)
    /// Local filesystem color.
    pub(crate) prov_local: Color,
    /// Google Drive color.
    pub(crate) prov_gdrive: Color,
    /// Alpha Cloud color.
    pub(crate) prov_alpha: Color,
    /// `WebDAV` color.
    pub(crate) prov_webdav: Color,
    /// Planned / unimplemented provider muted color.
    pub(crate) prov_planned: Color,

    // Borders & focus
    /// Hairline dividers and quiet card edges.
    pub(crate) border_subtle: Color,
    /// Default control/card border.
    pub(crate) border_default: Color,
    /// Focused/hovered crisp border.
    pub(crate) border_strong: Color,
    /// Keyboard focus ring tint.
    pub(crate) focus_ring: Color,

    // Shadows
    /// Subtle elevation shadow for primary cards.
    pub(crate) shadow_card: Shadow,
    /// Floating shadow for popovers, dropdowns, and toasts.
    pub(crate) shadow_popover: Shadow,
    /// Deep shadow for centered modal dialogs.
    pub(crate) shadow_modal: Shadow,
}

// Spacing tokens (4 px base grid)
pub(crate) const SP_XS: f32 = 4.0;
pub(crate) const SP_SM: f32 = 8.0;
pub(crate) const SP_MD: f32 = 12.0;
pub(crate) const SP_LG: f32 = 16.0;
pub(crate) const SP_XL: f32 = 20.0;

// Corner radii tokens
pub(crate) const R_XS: f32 = 4.0;
pub(crate) const R_SM: f32 = 6.0;
pub(crate) const R_MD: f32 = 8.0;
pub(crate) const R_LG: f32 = 12.0;
pub(crate) const R_XL: f32 = 16.0;
pub(crate) const R_PILL: f32 = 999.0;

// Typography scale tokens
pub(crate) const FS_DISPLAY: f32 = 28.0;
pub(crate) const FS_TITLE: f32 = 20.0;
pub(crate) const FS_KPI: f32 = 22.0;
pub(crate) const FS_HEADING: f32 = 15.0;
pub(crate) const FS_BODY: f32 = 13.0;
pub(crate) const FS_SMALL: f32 = 12.0;
pub(crate) const FS_CAPTION: f32 = 11.0;
pub(crate) const FS_MICRO: f32 = 10.0;

// Icon size tokens
pub(crate) const ICON_SM: f32 = 14.0;
pub(crate) const ICON_MD: f32 = 16.0;
pub(crate) const ICON_LG: f32 = 20.0;

// Layout dimension tokens
pub(crate) const SIDEBAR_WIDTH: f32 = 244.0;
pub(crate) const SIDEBAR_COLLAPSED_WIDTH: f32 = 62.0;
pub(crate) const TOPBAR_HEIGHT: f32 = 56.0;
pub(crate) const DETAILS_WIDTH: f32 = 300.0;
pub(crate) const STATUSBAR_HEIGHT: f32 = 28.0;
pub(crate) const EXPLORER_ROW_HEIGHT: f32 = 38.0;
pub(crate) const EXPLORER_GRID_ROW_HEIGHT: f32 = 122.0;

// Lightweight timing constants (milliseconds)
pub(crate) const TOAST_AUTO_DISMISS_MS: u64 = 4_500;

/// Returns the complete [`Tokens`] palette for dark or light mode.
#[must_use]
pub(crate) const fn tokens(dark: bool) -> Tokens {
    if dark { DARK_TOKENS } else { LIGHT_TOKENS }
}

/// Calm deep neutral charcoal dark palette with crisp Teal 500 accent.
const DARK_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(0.051, 0.063, 0.075), // #0D1013
    sidebar_bg: Color::from_rgb(0.071, 0.086, 0.106), // #12161B
    topbar_bg: Color::from_rgb(0.063, 0.078, 0.094), // #101418
    surface: Color::from_rgb(0.086, 0.106, 0.133),   // #161B22
    surface_elevated: Color::from_rgb(0.110, 0.133, 0.165), // #1C222A
    surface_hover: Color::from_rgb(0.133, 0.161, 0.200), // #222933
    surface_active: Color::from_rgb(0.082, 0.180, 0.180), // subtle teal-tinted active #152E2E
    surface_subtle: Color::from_rgb(0.125, 0.149, 0.184), // #20262F
    input_bg: Color::from_rgb(0.063, 0.078, 0.098),  // #101419
    overlay_scrim: Color::from_rgba(0.02, 0.03, 0.04, 0.64),

    accent: Color::from_rgb(0.078, 0.722, 0.651), // #14B8A6 Teal 500
    accent_hover: Color::from_rgb(0.176, 0.831, 0.749), // #2DD4BF Teal 400
    accent_pressed: Color::from_rgb(0.051, 0.580, 0.533), // #0D9488 Teal 600
    accent_soft: Color::from_rgba(0.078, 0.722, 0.651, 0.14),
    accent_text: Color::from_rgb(0.020, 0.145, 0.133), // #052522 (>8:1 contrast on #14B8A6)
    emerald: Color::from_rgb(0.063, 0.725, 0.506),     // #10B981 Emerald 500

    text_primary: Color::from_rgb(0.925, 0.945, 0.961), // #ECF1F5
    text_secondary: Color::from_rgb(0.663, 0.710, 0.769), // #A9B5C4
    text_muted: Color::from_rgb(0.478, 0.533, 0.600),   // #7A8899
    text_disabled: Color::from_rgb(0.322, 0.369, 0.427), // #525E6D

    success: Color::from_rgb(0.204, 0.827, 0.600), // #34D399
    success_soft: Color::from_rgba(0.204, 0.827, 0.600, 0.13),
    warning: Color::from_rgb(0.961, 0.620, 0.043), // #F59E0B
    warning_soft: Color::from_rgba(0.961, 0.620, 0.043, 0.14),
    danger: Color::from_rgb(0.973, 0.443, 0.443), // #F87171
    danger_soft: Color::from_rgba(0.973, 0.443, 0.443, 0.14),
    info: Color::from_rgb(0.376, 0.647, 0.980), // #60A5FA
    info_soft: Color::from_rgba(0.376, 0.647, 0.980, 0.14),

    prov_local: Color::from_rgb(0.078, 0.722, 0.651), // Teal
    prov_gdrive: Color::from_rgb(0.231, 0.510, 0.965), // Calm Blue
    prov_alpha: Color::from_rgb(0.063, 0.725, 0.506), // Emerald
    prov_webdav: Color::from_rgb(0.922, 0.608, 0.145), // Warm Amber
    prov_planned: Color::from_rgb(0.420, 0.470, 0.535), // Slate

    border_subtle: Color::from_rgb(0.125, 0.153, 0.188), // #202730
    border_default: Color::from_rgb(0.165, 0.204, 0.251), // #2A3440
    border_strong: Color::from_rgb(0.243, 0.298, 0.365), // #3E4C5D
    focus_ring: Color::from_rgb(0.176, 0.831, 0.749),    // Teal 400

    shadow_card: Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 8.0,
    },
    shadow_popover: Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.44),
        offset: Vector::new(0.0, 8.0),
        blur_radius: 24.0,
    },
    shadow_modal: Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.58),
        offset: Vector::new(0.0, 14.0),
        blur_radius: 36.0,
    },
};

/// Crisp light neutral palette inspired by Fluent Light + Linear Light with deep Teal 600 accent.
const LIGHT_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(0.961, 0.969, 0.976), // #F5F7F9
    sidebar_bg: Color::from_rgb(0.929, 0.941, 0.953), // #EDF0F3
    topbar_bg: Color::from_rgb(1.0, 1.0, 1.0),       // #FFFFFF
    surface: Color::from_rgb(1.0, 1.0, 1.0),         // #FFFFFF
    surface_elevated: Color::from_rgb(1.0, 1.0, 1.0), // #FFFFFF
    surface_hover: Color::from_rgb(0.941, 0.953, 0.965), // #F0F3F6
    surface_active: Color::from_rgb(0.878, 0.949, 0.941), // soft teal tint #E0F2F0
    surface_subtle: Color::from_rgb(0.933, 0.945, 0.957), // #EEF1F4
    input_bg: Color::from_rgb(0.969, 0.976, 0.984),  // #F7F9FB
    overlay_scrim: Color::from_rgba(0.06, 0.09, 0.13, 0.36),

    accent: Color::from_rgb(0.051, 0.580, 0.533), // #0D9488 Teal 600
    accent_hover: Color::from_rgb(0.059, 0.463, 0.431), // #0F766E Teal 700
    accent_pressed: Color::from_rgb(0.067, 0.369, 0.349), // #115E59 Teal 800
    accent_soft: Color::from_rgba(0.051, 0.580, 0.533, 0.10),
    accent_text: Color::WHITE, // >3.7–5.4:1 crisp white on deep teal
    emerald: Color::from_rgb(0.020, 0.588, 0.412), // #059669 Emerald 600

    text_primary: Color::from_rgb(0.067, 0.094, 0.125), // #111820
    text_secondary: Color::from_rgb(0.278, 0.333, 0.412), // #475569
    text_muted: Color::from_rgb(0.392, 0.455, 0.545),   // #64748B
    text_disabled: Color::from_rgb(0.580, 0.639, 0.722), // #94A3B8

    success: Color::from_rgb(0.016, 0.471, 0.341), // #047857
    success_soft: Color::from_rgba(0.020, 0.588, 0.412, 0.11),
    warning: Color::from_rgb(0.706, 0.325, 0.035), // #B45309
    warning_soft: Color::from_rgba(0.851, 0.467, 0.024, 0.12),
    danger: Color::from_rgb(0.780, 0.149, 0.149), // #C72626
    danger_soft: Color::from_rgba(0.863, 0.149, 0.149, 0.10),
    info: Color::from_rgb(0.114, 0.306, 0.847), // #1D4ED8
    info_soft: Color::from_rgba(0.145, 0.388, 0.922, 0.10),

    prov_local: Color::from_rgb(0.051, 0.580, 0.533), // Teal 600
    prov_gdrive: Color::from_rgb(0.145, 0.388, 0.922), // Blue 600
    prov_alpha: Color::from_rgb(0.020, 0.588, 0.412), // Emerald 600
    prov_webdav: Color::from_rgb(0.851, 0.467, 0.024), // Amber 600
    prov_planned: Color::from_rgb(0.478, 0.533, 0.600), // Slate 500

    border_subtle: Color::from_rgb(0.898, 0.918, 0.937), // #E5EAEF
    border_default: Color::from_rgb(0.831, 0.859, 0.890), // #D4DBE3
    border_strong: Color::from_rgb(0.718, 0.761, 0.812), // #B7C2CF
    focus_ring: Color::from_rgb(0.051, 0.580, 0.533),    // Teal 600

    shadow_card: Shadow {
        color: Color::from_rgba(0.06, 0.09, 0.13, 0.06),
        offset: Vector::new(0.0, 1.0),
        blur_radius: 4.0,
    },
    shadow_popover: Shadow {
        color: Color::from_rgba(0.06, 0.09, 0.13, 0.14),
        offset: Vector::new(0.0, 8.0),
        blur_radius: 22.0,
    },
    shadow_modal: Shadow {
        color: Color::from_rgba(0.06, 0.09, 0.13, 0.22),
        offset: Vector::new(0.0, 14.0),
        blur_radius: 36.0,
    },
};

/// Builds the global Iced [`Theme`] aligned with `DriveQuilt` tokens.
#[must_use]
pub(crate) fn active_theme(dark: bool) -> Theme {
    let t = tokens(dark);
    Theme::custom(
        if dark {
            "DriveQuilt Dark".to_owned()
        } else {
            "DriveQuilt Light".to_owned()
        },
        Palette {
            background: t.window_bg,
            text: t.text_primary,
            primary: t.accent,
            success: t.success,
            warning: t.warning,
            danger: t.danger,
        },
    )
}

/// Distinct harmonious chart palette so multiple providers of the same kind stay distinguishable.
#[must_use]
pub(crate) const fn chart_series_color(index: usize, dark: bool) -> Color {
    if dark {
        match index % 6 {
            0 => Color::from_rgb(0.078, 0.722, 0.651), // Teal
            1 => Color::from_rgb(0.231, 0.510, 0.965), // Blue
            2 => Color::from_rgb(0.063, 0.725, 0.506), // Emerald
            3 => Color::from_rgb(0.922, 0.608, 0.145), // Amber
            4 => Color::from_rgb(0.890, 0.365, 0.443), // Coral
            _ => Color::from_rgb(0.478, 0.565, 0.675), // Slate
        }
    } else {
        match index % 6 {
            0 => Color::from_rgb(0.051, 0.580, 0.533), // Teal 600
            1 => Color::from_rgb(0.145, 0.388, 0.922), // Blue 600
            2 => Color::from_rgb(0.020, 0.588, 0.412), // Emerald 600
            3 => Color::from_rgb(0.851, 0.467, 0.024), // Amber 600
            4 => Color::from_rgb(0.820, 0.239, 0.341), // Rose 600
            _ => Color::from_rgb(0.392, 0.455, 0.545), // Slate 500
        }
    }
}

/// Maps a provider kind string to its restrained brand accent color.
#[must_use]
pub(crate) const fn provider_color(kind: &str, dark: bool) -> Color {
    let t = tokens(dark);
    let b = kind.as_bytes();
    if b.len() >= 5 && b[0] == b'l' {
        t.prov_local
    } else if b.len() >= 6 && (b[0] == b'g') {
        t.prov_gdrive
    } else if b.len() >= 5 && b[0] == b'a' {
        t.prov_alpha
    } else if b.len() >= 6 && b[0] == b'w' {
        t.prov_webdav
    } else {
        t.prov_planned
    }
}

// ---------------------------------------------------------------------------
// Container Styles
// ---------------------------------------------------------------------------

/// Primary bordered card container.
pub(crate) fn card_style(dark: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface)),
            border: Border {
                color: t.border_subtle,
                width: 1.0,
                radius: R_LG.into(),
            },
            shadow: t.shadow_card,
            ..container::Style::default()
        }
    }
}

/// Elevated floating panel style (popovers, context menus, inspector).
pub(crate) fn elevated_style(dark: bool, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface_elevated)),
            border: Border {
                color: t.border_default,
                width: 1.0,
                radius: radius.into(),
            },
            shadow: t.shadow_popover,
            ..container::Style::default()
        }
    }
}

/// Modal dialog surface style.
pub(crate) fn modal_style(dark: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface_elevated)),
            border: Border {
                color: t.border_default,
                width: 1.0,
                radius: R_XL.into(),
            },
            shadow: t.shadow_modal,
            ..container::Style::default()
        }
    }
}

/// Solid flat surface style with optional single-side border simulated cleanly.
pub(crate) fn flat_surface(
    bg: Color,
    border_color: Color,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: if radius > 0.0 { 1.0 } else { 0.0 },
            radius: radius.into(),
        },
        ..container::Style::default()
    }
}

/// Pill badge style with soft tinted background.
pub(crate) fn badge_style(bg: Color, border: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border,
            width: 1.0,
            radius: R_PILL.into(),
        },
        ..container::Style::default()
    }
}

// ---------------------------------------------------------------------------
// Button Styles (complete hover / pressed / disabled states)
// ---------------------------------------------------------------------------

/// High-emphasis primary teal button.
pub(crate) fn btn_primary(dark: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = match status {
            button::Status::Active => (t.accent, t.accent_text, Color::TRANSPARENT),
            button::Status::Hovered => (t.accent_hover, t.accent_text, t.focus_ring),
            button::Status::Pressed => (t.accent_pressed, t.accent_text, Color::TRANSPARENT),
            button::Status::Disabled => (t.surface_subtle, t.text_disabled, t.border_subtle),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: R_MD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Secondary outlined surface button.
pub(crate) fn btn_secondary(dark: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = match status {
            button::Status::Active => (t.surface_elevated, t.text_primary, t.border_default),
            button::Status::Hovered => (t.surface_hover, t.text_primary, t.border_strong),
            button::Status::Pressed => (t.surface_active, t.text_primary, t.accent),
            button::Status::Disabled => (t.surface_subtle, t.text_disabled, t.border_subtle),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: R_MD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Subtle ghost / toolbar icon button.
pub(crate) fn btn_ghost(
    dark: bool,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = match status {
            button::Status::Active if active => (t.accent_soft, t.accent, Color::TRANSPARENT),
            button::Status::Active => (Color::TRANSPARENT, t.text_secondary, Color::TRANSPARENT),
            button::Status::Hovered if active => (t.accent_soft, t.accent_hover, t.accent),
            button::Status::Hovered => (t.surface_hover, t.text_primary, Color::TRANSPARENT),
            button::Status::Pressed => (t.surface_active, t.text_primary, Color::TRANSPARENT),
            button::Status::Disabled => (Color::TRANSPARENT, t.text_disabled, Color::TRANSPARENT),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: if active && matches!(status, button::Status::Hovered) {
                    1.0
                } else {
                    0.0
                },
                radius: R_MD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Destructive soft-outlined danger button.
pub(crate) fn btn_danger(
    dark: bool,
    solid: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = if solid {
            match status {
                button::Status::Active => (t.danger, Color::WHITE, Color::TRANSPARENT),
                button::Status::Hovered => (
                    Color::from_rgb(0.863, 0.149, 0.149),
                    Color::WHITE,
                    Color::TRANSPARENT,
                ),
                button::Status::Pressed => (
                    Color::from_rgb(0.725, 0.110, 0.110),
                    Color::WHITE,
                    Color::TRANSPARENT,
                ),
                button::Status::Disabled => (t.surface_subtle, t.text_disabled, t.border_subtle),
            }
        } else {
            match status {
                button::Status::Active => (t.danger_soft, t.danger, Color::TRANSPARENT),
                button::Status::Hovered => (t.danger_soft, t.danger, t.danger),
                button::Status::Pressed => (t.danger, Color::WHITE, t.danger),
                button::Status::Disabled => (t.surface_subtle, t.text_disabled, Color::TRANSPARENT),
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: R_MD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Sidebar navigation item button.
pub(crate) fn btn_nav(
    dark: bool,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg) = match (active, status) {
            (true, _) => (t.accent_soft, t.accent),
            (false, button::Status::Hovered) => (t.surface_hover, t.text_primary),
            (false, button::Status::Pressed) => (t.surface_active, t.text_primary),
            _ => (Color::TRANSPARENT, t.text_secondary),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: R_MD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Interactive row/card button (Explorer rows, Grid tiles, Recent files, Provider cards).
pub(crate) fn btn_row(
    dark: bool,
    selected: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, border_c) = match (selected, status) {
            (true, button::Status::Hovered) => (t.surface_active, t.accent),
            (true, _) => (t.surface_active, t.accent_soft),
            (false, button::Status::Hovered) => (t.surface_hover, Color::TRANSPARENT),
            (false, button::Status::Pressed) => (t.surface_active, Color::TRANSPARENT),
            (false, _) => (Color::TRANSPARENT, Color::TRANSPARENT),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: t.text_primary,
            border: Border {
                color: border_c,
                width: if selected { 1.0 } else { 0.0 },
                radius: radius.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Interactive card button with subtle border & hover lift.
pub(crate) fn btn_card(
    dark: bool,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, border_c) = match (selected, status) {
            (true, _) | (false, button::Status::Pressed) => (t.surface_active, t.accent),
            (false, button::Status::Hovered) => (t.surface_hover, t.border_strong),
            (false, _) => (t.surface, t.border_subtle),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: t.text_primary,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: R_LG.into(),
            },
            shadow: t.shadow_card,
            snap: true,
        }
    }
}

/// Segmented pill tab / filter chip button.
pub(crate) fn btn_chip(
    dark: bool,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = match (active, status) {
            (true, _) => (t.accent_soft, t.accent, t.accent),
            (false, button::Status::Hovered) => (t.surface_hover, t.text_primary, t.border_strong),
            (false, button::Status::Pressed) => (t.surface_active, t.text_primary, t.accent),
            _ => (t.surface_subtle, t.text_secondary, t.border_subtle),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: R_PILL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Input, Scrollable, Progress, Rule, Checkbox, PickList Styles
// ---------------------------------------------------------------------------

/// Borderless embedded text input for rounded pill search bars (avoids double borders).
pub(crate) fn borderless_input(
    dark: bool,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let t = tokens(dark);
        text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 0.0.into(),
            },
            icon: t.text_muted,
            placeholder: t.text_muted,
            value: if matches!(status, text_input::Status::Disabled) {
                t.text_disabled
            } else {
                t.text_primary
            },
            selection: t.accent_soft,
        }
    }
}

/// Styled rounded text input with crisp focus ring.
pub(crate) fn styled_input(
    dark: bool,
    radius: f32,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let t = tokens(dark);
        let border_c = match status {
            text_input::Status::Active => t.border_default,
            text_input::Status::Hovered => t.border_strong,
            text_input::Status::Focused { .. } => t.focus_ring,
            text_input::Status::Disabled => t.border_subtle,
        };
        text_input::Style {
            background: Background::Color(if matches!(status, text_input::Status::Disabled) {
                t.surface_subtle
            } else {
                t.input_bg
            }),
            border: Border {
                color: border_c,
                width: if matches!(status, text_input::Status::Focused { .. }) {
                    1.5
                } else {
                    1.0
                },
                radius: radius.into(),
            },
            icon: t.text_muted,
            placeholder: t.text_muted,
            value: t.text_primary,
            selection: t.accent_soft,
        }
    }
}

/// Restrained slim scrollbar matching the active theme.
pub(crate) fn styled_scrollable(
    dark: bool,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |_, status| {
        let t = tokens(dark);
        let scroller_color = match status {
            scrollable::Status::Active { .. } => {
                Color::from_rgba(t.text_muted.r, t.text_muted.g, t.text_muted.b, 0.28)
            }
            scrollable::Status::Hovered { .. } => {
                Color::from_rgba(t.text_muted.r, t.text_muted.g, t.text_muted.b, 0.50)
            }
            scrollable::Status::Dragged { .. } => t.accent,
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: Background::Color(scroller_color),
                border: Border {
                    radius: R_PILL.into(),
                    width: 0.0,
                    color: Color::TRANSPARENT,
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
            auto_scroll: scrollable::AutoScroll {
                background: Background::Color(t.surface_elevated),
                border: Border::default(),
                shadow: t.shadow_popover,
                icon: t.text_secondary,
            },
        }
    }
}

/// Rounded thin progress bar style.
pub(crate) fn styled_progress(
    dark: bool,
    bar_color: Color,
) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_| {
        let t = tokens(dark);
        progress_bar::Style {
            background: Background::Color(t.surface_subtle),
            bar: Background::Color(bar_color),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: R_PILL.into(),
            },
        }
    }
}

/// Hairline horizontal/vertical rule matching subtle borders.
pub(crate) fn subtle_rule(dark: bool) -> impl Fn(&Theme) -> rule::Style {
    move |_| {
        let t = tokens(dark);
        rule::Style {
            color: t.border_subtle,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        }
    }
}

/// Styled checkbox matching teal accent and crisp borders.
pub(crate) fn styled_checkbox(dark: bool) -> impl Fn(&Theme, checkbox::Status) -> checkbox::Style {
    move |_, status| {
        let t = tokens(dark);
        let (is_checked, hovered) = match status {
            checkbox::Status::Active { is_checked } => (is_checked, false),
            checkbox::Status::Hovered { is_checked } => (is_checked, true),
            checkbox::Status::Disabled { is_checked: _ } => {
                return checkbox::Style {
                    background: Background::Color(t.surface_subtle),
                    icon_color: t.text_disabled,
                    border: Border {
                        color: t.border_subtle,
                        width: 1.0,
                        radius: R_XS.into(),
                    },
                    text_color: Some(t.text_disabled),
                };
            }
        };
        checkbox::Style {
            background: Background::Color(if is_checked {
                if hovered { t.accent_hover } else { t.accent }
            } else if hovered {
                t.surface_hover
            } else {
                t.input_bg
            }),
            icon_color: t.accent_text,
            border: Border {
                color: if is_checked || hovered {
                    t.accent
                } else {
                    t.border_default
                },
                width: 1.0,
                radius: R_XS.into(),
            },
            text_color: Some(t.text_primary),
        }
    }
}
