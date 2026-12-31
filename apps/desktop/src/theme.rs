//! Centralized design system and visual tokens for `DriveQuilt` Desktop.
//!
//! Aesthetic direction: calm, restrained neutral canvas inspired by Linear,
//! Windows 11 Fluent Design, Spacedrive, and modern native desktop file managers,
//! paired with a distinctive Teal/Emerald accent and crisp accessible contrast.

use std::sync::atomic::{AtomicU8, Ordering};

use iced::widget::{button, checkbox, container, progress_bar, rule, scrollable, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, theme::Palette};

/// Crisp geometric sans-serif UI font matching modern dark desktop shells.
#[must_use]
pub(crate) const fn ui_font() -> Font {
    #[cfg(windows)]
    {
        Font::with_name("Segoe UI Variable Text")
    }
    #[cfg(not(windows))]
    {
        Font::DEFAULT
    }
}

/// Crisp monospace font for hashes, file sizes, paths, and keyboard shortcuts.
#[must_use]
#[allow(dead_code)]
pub(crate) const fn mono_font() -> Font {
    #[cfg(windows)]
    {
        Font::with_name("Cascadia Mono")
    }
    #[cfg(not(windows))]
    {
        Font::MONOSPACE
    }
}

/// User-selectable appearance theme (4 signature `DriveQuilt` themes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ThemeMode {
    /// 1. Pure `#000000` AMOLED black with crisp bright text & Rust orange accent (default).
    #[default]
    AmoledBlack,
    /// 2. Deep luminous sapphire/obsidian glass aesthetic with specular cyan-tinted edges.
    LiquidGlass,
    /// 3. Cool arctic frosted-glass light aesthetic with icy blue-silver borders.
    FrozenGlass,
    /// 4. Crisp pure `#FFFFFF` daylight theme with Rust orange accent.
    White,
}

static ACTIVE_THEME_CODE: AtomicU8 = AtomicU8::new(0);

impl ThemeMode {
    /// All 4 selectable themes in canonical order.
    #[allow(dead_code)]
    pub(crate) const ALL: [Self; 4] = [
        Self::AmoledBlack,
        Self::LiquidGlass,
        Self::FrozenGlass,
        Self::White,
    ];

    /// Whether this theme uses a dark background surface.
    #[must_use]
    pub(crate) const fn is_dark(self) -> bool {
        matches!(self, Self::AmoledBlack | Self::LiquidGlass)
    }

    /// Human-readable display label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::AmoledBlack => "AMOLED Black",
            Self::LiquidGlass => "Liquid Glass",
            Self::FrozenGlass => "Frozen Glass",
            Self::White => "White",
        }
    }

    /// Short subtitle describing the theme feel.
    #[must_use]
    pub(crate) const fn subtitle(self) -> &'static str {
        match self {
            Self::AmoledBlack => "True #000000 black · Rust orange",
            Self::LiquidGlass => "Deep sapphire glass · Specular edges",
            Self::FrozenGlass => "Arctic frost · Glacier blue",
            Self::White => "Pure white canvas · Rust orange",
        }
    }

    /// Persisted string label.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AmoledBlack => "amoled",
            Self::LiquidGlass => "liquid_glass",
            Self::FrozenGlass => "frozen_glass",
            Self::White => "white",
        }
    }

    /// Parses a persisted string label cleanly (backward-compatible with legacy values).
    #[must_use]
    pub(crate) fn from_str_lossy(raw: &str) -> Self {
        match raw {
            "liquid_glass" => Self::LiquidGlass,
            "frozen_glass" => Self::FrozenGlass,
            "white" | "light" => Self::White,
            _ => Self::AmoledBlack,
        }
    }

    /// Cycles cleanly to the next theme in the 4-theme suite.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::AmoledBlack => Self::LiquidGlass,
            Self::LiquidGlass => Self::FrozenGlass,
            Self::FrozenGlass => Self::White,
            Self::White => Self::AmoledBlack,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::AmoledBlack => 0,
            Self::LiquidGlass => 1,
            Self::FrozenGlass => 2,
            Self::White => 3,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::LiquidGlass,
            2 => Self::FrozenGlass,
            3 => Self::White,
            _ => Self::AmoledBlack,
        }
    }
}

/// Records the active [`ThemeMode`] before building the frame widget tree.
pub(crate) fn set_active_mode(mode: ThemeMode) {
    ACTIVE_THEME_CODE.store(mode.code(), Ordering::Relaxed);
}

/// Returns the currently active [`ThemeMode`].
#[must_use]
pub(crate) fn active_mode() -> ThemeMode {
    ThemeMode::from_code(ACTIVE_THEME_CODE.load(Ordering::Relaxed))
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
}

// Spacing tokens (4 px base grid)
pub(crate) const SP_XS: f32 = 4.0;
pub(crate) const SP_SM: f32 = 8.0;
pub(crate) const SP_MD: f32 = 12.0;
pub(crate) const SP_LG: f32 = 16.0;
pub(crate) const SP_XL: f32 = 20.0;

// Corner radii tokens (smooth curved corners across every surface and control)
pub(crate) const R_XS: f32 = 6.0;
pub(crate) const R_SM: f32 = 10.0;
pub(crate) const R_MD: f32 = 12.0;
pub(crate) const R_LG: f32 = 16.0;
pub(crate) const R_XL: f32 = 20.0;
pub(crate) const R_PILL: f32 = 999.0;

// Typography scale tokens (generous, high-readability native desktop scale matching ref #3)
pub(crate) const FS_DISPLAY: f32 = 30.0;
pub(crate) const FS_TITLE: f32 = 23.0;
pub(crate) const FS_KPI: f32 = 24.0;
pub(crate) const FS_HEADING: f32 = 17.0;
pub(crate) const FS_BODY: f32 = 15.0;
pub(crate) const FS_SMALL: f32 = 14.0;
pub(crate) const FS_CAPTION: f32 = 13.0;
pub(crate) const FS_MICRO: f32 = 12.0;

// Icon size tokens
pub(crate) const ICON_SM: f32 = 15.0;
pub(crate) const ICON_MD: f32 = 17.0;
pub(crate) const ICON_LG: f32 = 21.0;

// Layout dimension tokens (native desktop density with comfortable readability)
pub(crate) const SIDEBAR_WIDTH: f32 = 250.0;
pub(crate) const SIDEBAR_COLLAPSED_WIDTH: f32 = 58.0;
pub(crate) const TABBAR_HEIGHT: f32 = 38.0;
pub(crate) const TOPBAR_HEIGHT: f32 = 46.0;
pub(crate) const TOOLBAR_HEIGHT: f32 = 42.0;
pub(crate) const DETAILS_WIDTH: f32 = 304.0;
pub(crate) const STATUSBAR_HEIGHT: f32 = 28.0;
pub(crate) const EXPLORER_COMPACT_ROW_HEIGHT: f32 = 32.0;
pub(crate) const EXPLORER_ROW_HEIGHT: f32 = 40.0;
pub(crate) const EXPLORER_GRID_ROW_HEIGHT: f32 = 122.0;

// Lightweight timing constants (milliseconds)
pub(crate) const TOAST_AUTO_DISMISS_MS: u64 = 4_500;

/// Returns the complete [`Tokens`] palette for the active theme variant matching `dark`.
#[must_use]
pub(crate) fn tokens(dark: bool) -> Tokens {
    let mode = active_mode();
    match (dark, mode) {
        (true, ThemeMode::LiquidGlass) => LIQUID_GLASS_TOKENS,
        (true, _) => AMOLED_TOKENS,
        (false, ThemeMode::FrozenGlass) => FROZEN_GLASS_TOKENS,
        (false, _) => WHITE_TOKENS,
    }
}

/// 1. AMOLED Black — pure `#000000` canvas matching reference #3, ultra-crisp white text,
///    obsidian surfaces, and `DriveQuilt` Rust orange interactive highlights.
const AMOLED_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(0.0, 0.0, 0.0), // #000000 true AMOLED black
    sidebar_bg: Color::from_rgb(0.035, 0.035, 0.047), // #09090C obsidian sidebar
    topbar_bg: Color::from_rgb(0.020, 0.020, 0.027), // #050507 near-black chrome
    surface: Color::from_rgb(0.059, 0.063, 0.078), // #0F1014 crisp dark card
    surface_elevated: Color::from_rgb(0.090, 0.094, 0.118), // #17181E modals & menus
    surface_hover: Color::from_rgb(0.125, 0.133, 0.161), // #202229 hover pill
    surface_active: Color::from_rgb(0.196, 0.098, 0.055), // #32190E warm rust active
    surface_subtle: Color::from_rgb(0.082, 0.086, 0.106), // #15161B tracks & chips
    input_bg: Color::from_rgb(0.051, 0.055, 0.067), // #0D0E11 pill input
    overlay_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.80),

    accent: Color::from_rgb(0.878, 0.388, 0.176), // #E0632D DriveQuilt Rust orange
    accent_hover: Color::from_rgb(0.933, 0.467, 0.259), // #EE7742
    accent_pressed: Color::from_rgb(0.722, 0.282, 0.102), // #B8481A
    accent_soft: Color::from_rgba(0.878, 0.388, 0.176, 0.17),
    accent_text: Color::WHITE,
    emerald: Color::from_rgb(0.204, 0.827, 0.600),

    // High-contrast readable text matching reference #2 & #3
    text_primary: Color::from_rgb(0.953, 0.957, 0.969), // #F3F4F7 crisp near-white
    text_secondary: Color::from_rgb(0.776, 0.796, 0.835), // #C6CBD5
    text_muted: Color::from_rgb(0.561, 0.588, 0.639),   // #8F96A3
    text_disabled: Color::from_rgb(0.353, 0.373, 0.416), // #5A5F6A

    success: Color::from_rgb(0.204, 0.827, 0.600),
    success_soft: Color::from_rgba(0.204, 0.827, 0.600, 0.15),
    warning: Color::from_rgb(0.961, 0.690, 0.239),
    warning_soft: Color::from_rgba(0.961, 0.690, 0.239, 0.15),
    danger: Color::from_rgb(0.969, 0.443, 0.443),
    danger_soft: Color::from_rgba(0.969, 0.443, 0.443, 0.16),
    info: Color::from_rgb(0.420, 0.678, 0.988),
    info_soft: Color::from_rgba(0.420, 0.678, 0.988, 0.16),

    prov_local: Color::from_rgb(0.878, 0.388, 0.176),
    prov_gdrive: Color::from_rgb(0.400, 0.667, 0.988),
    prov_alpha: Color::from_rgb(0.204, 0.827, 0.600),
    prov_webdav: Color::from_rgb(0.961, 0.690, 0.239),
    prov_planned: Color::from_rgb(0.502, 0.529, 0.580),

    border_subtle: Color::from_rgb(0.125, 0.129, 0.157), // #202128 hairline
    border_default: Color::from_rgb(0.176, 0.184, 0.220), // #2D2F38
    border_strong: Color::from_rgb(0.263, 0.278, 0.325), // #434753
    focus_ring: Color::from_rgb(0.933, 0.467, 0.259),
};

/// 2. Liquid Glass — layered translucent sapphire/obsidian panels with luminous specular edges.
const LIQUID_GLASS_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(0.024, 0.039, 0.075), // #060A13 deep liquid obsidian
    sidebar_bg: Color::from_rgba(0.047, 0.078, 0.141, 0.90), // frosted sapphire glass
    topbar_bg: Color::from_rgba(0.039, 0.067, 0.125, 0.88),
    surface: Color::from_rgba(0.078, 0.122, 0.208, 0.66), // translucent glass card
    surface_elevated: Color::from_rgba(0.102, 0.157, 0.263, 0.88),
    surface_hover: Color::from_rgba(0.180, 0.278, 0.431, 0.48),
    surface_active: Color::from_rgba(0.220, 0.741, 0.973, 0.20),
    surface_subtle: Color::from_rgba(0.118, 0.180, 0.298, 0.56),
    input_bg: Color::from_rgba(0.055, 0.094, 0.165, 0.78),
    overlay_scrim: Color::from_rgba(0.012, 0.024, 0.055, 0.74),

    accent: Color::from_rgb(0.220, 0.741, 0.973), // #38BDF8 luminous liquid cyan
    accent_hover: Color::from_rgb(0.420, 0.824, 0.992),
    accent_pressed: Color::from_rgb(0.055, 0.580, 0.855),
    accent_soft: Color::from_rgba(0.220, 0.741, 0.973, 0.18),
    accent_text: Color::from_rgb(0.024, 0.051, 0.098),
    emerald: Color::from_rgb(0.204, 0.827, 0.600),

    text_primary: Color::from_rgb(0.941, 0.969, 1.0), // #F0F7FF ice white
    text_secondary: Color::from_rgb(0.749, 0.816, 0.906),
    text_muted: Color::from_rgb(0.541, 0.635, 0.761),
    text_disabled: Color::from_rgb(0.353, 0.431, 0.545),

    success: Color::from_rgb(0.204, 0.827, 0.600),
    success_soft: Color::from_rgba(0.204, 0.827, 0.600, 0.16),
    warning: Color::from_rgb(0.980, 0.749, 0.259),
    warning_soft: Color::from_rgba(0.980, 0.749, 0.259, 0.16),
    danger: Color::from_rgb(0.980, 0.443, 0.471),
    danger_soft: Color::from_rgba(0.980, 0.443, 0.471, 0.17),
    info: Color::from_rgb(0.376, 0.647, 0.980),
    info_soft: Color::from_rgba(0.376, 0.647, 0.980, 0.18),

    prov_local: Color::from_rgb(0.220, 0.741, 0.973),
    prov_gdrive: Color::from_rgb(0.506, 0.686, 0.996),
    prov_alpha: Color::from_rgb(0.204, 0.827, 0.600),
    prov_webdav: Color::from_rgb(0.980, 0.749, 0.259),
    prov_planned: Color::from_rgb(0.541, 0.635, 0.761),

    border_subtle: Color::from_rgba(0.620, 0.808, 1.0, 0.14), // specular glass rim
    border_default: Color::from_rgba(0.620, 0.808, 1.0, 0.24),
    border_strong: Color::from_rgba(0.451, 0.788, 1.0, 0.42),
    focus_ring: Color::from_rgb(0.420, 0.824, 0.992),
};

/// 3. Frozen Glass — cool arctic frosted glass aesthetic with icy translucent cards.
const FROZEN_GLASS_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(0.898, 0.937, 0.976), // #E5EFF9 glacial mist
    sidebar_bg: Color::from_rgba(0.941, 0.969, 0.996, 0.88),
    topbar_bg: Color::from_rgba(0.969, 0.984, 1.0, 0.92),
    surface: Color::from_rgba(1.0, 1.0, 1.0, 0.78), // frosted glass card
    surface_elevated: Color::from_rgba(1.0, 1.0, 1.0, 0.94),
    surface_hover: Color::from_rgba(0.827, 0.898, 0.969, 0.65),
    surface_active: Color::from_rgba(0.008, 0.518, 0.780, 0.14),
    surface_subtle: Color::from_rgba(0.867, 0.918, 0.965, 0.72),
    input_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.88),
    overlay_scrim: Color::from_rgba(0.06, 0.12, 0.22, 0.40),

    accent: Color::from_rgb(0.008, 0.518, 0.780), // #0284C7 glacier blue
    accent_hover: Color::from_rgb(0.012, 0.412, 0.631),
    accent_pressed: Color::from_rgb(0.027, 0.349, 0.522),
    accent_soft: Color::from_rgba(0.008, 0.518, 0.780, 0.13),
    accent_text: Color::WHITE,
    emerald: Color::from_rgb(0.020, 0.549, 0.384),

    text_primary: Color::from_rgb(0.059, 0.090, 0.165), // #0F172A deep slate
    text_secondary: Color::from_rgb(0.200, 0.255, 0.333),
    text_muted: Color::from_rgb(0.392, 0.455, 0.545),
    text_disabled: Color::from_rgb(0.580, 0.639, 0.722),

    success: Color::from_rgb(0.016, 0.471, 0.341),
    success_soft: Color::from_rgba(0.020, 0.588, 0.412, 0.12),
    warning: Color::from_rgb(0.706, 0.325, 0.035),
    warning_soft: Color::from_rgba(0.851, 0.467, 0.024, 0.12),
    danger: Color::from_rgb(0.761, 0.149, 0.149),
    danger_soft: Color::from_rgba(0.863, 0.149, 0.149, 0.11),
    info: Color::from_rgb(0.145, 0.388, 0.922),
    info_soft: Color::from_rgba(0.145, 0.388, 0.922, 0.11),

    prov_local: Color::from_rgb(0.008, 0.518, 0.780),
    prov_gdrive: Color::from_rgb(0.145, 0.388, 0.922),
    prov_alpha: Color::from_rgb(0.020, 0.549, 0.384),
    prov_webdav: Color::from_rgb(0.820, 0.451, 0.024),
    prov_planned: Color::from_rgb(0.392, 0.455, 0.545),

    border_subtle: Color::from_rgba(0.569, 0.690, 0.816, 0.42),
    border_default: Color::from_rgba(0.451, 0.600, 0.753, 0.52),
    border_strong: Color::from_rgba(0.282, 0.475, 0.678, 0.68),
    focus_ring: Color::from_rgb(0.008, 0.518, 0.780),
};

/// 4. White — crisp pure `#FFFFFF` daylight theme paired with `DriveQuilt` Rust orange accent.
const WHITE_TOKENS: Tokens = Tokens {
    window_bg: Color::from_rgb(1.0, 1.0, 1.0), // #FFFFFF pure white
    sidebar_bg: Color::from_rgb(0.965, 0.965, 0.969), // #F6F6F7 subtle sidebar
    topbar_bg: Color::from_rgb(0.988, 0.988, 0.992), // #FCFCFD
    surface: Color::from_rgb(0.980, 0.980, 0.984), // #FAFAFB soft card
    surface_elevated: Color::from_rgb(1.0, 1.0, 1.0), // #FFFFFF
    surface_hover: Color::from_rgb(0.937, 0.937, 0.945), // #EFEFF1
    surface_active: Color::from_rgb(0.988, 0.925, 0.894), // #FCECE4 warm rust tint
    surface_subtle: Color::from_rgb(0.949, 0.949, 0.957), // #F2F2F4
    input_bg: Color::from_rgb(0.976, 0.976, 0.980), // #F9F9FA
    overlay_scrim: Color::from_rgba(0.05, 0.05, 0.06, 0.45),

    accent: Color::from_rgb(0.769, 0.282, 0.086), // #C44816 DriveQuilt Rust orange
    accent_hover: Color::from_rgb(0.663, 0.227, 0.059),
    accent_pressed: Color::from_rgb(0.557, 0.184, 0.043),
    accent_soft: Color::from_rgba(0.769, 0.282, 0.086, 0.11),
    accent_text: Color::WHITE,
    emerald: Color::from_rgb(0.020, 0.549, 0.384),

    text_primary: Color::from_rgb(0.067, 0.094, 0.153), // #111827 crisp black-slate
    text_secondary: Color::from_rgb(0.247, 0.275, 0.325),
    text_muted: Color::from_rgb(0.420, 0.447, 0.502),
    text_disabled: Color::from_rgb(0.612, 0.639, 0.686),

    success: Color::from_rgb(0.016, 0.471, 0.341),
    success_soft: Color::from_rgba(0.020, 0.588, 0.412, 0.11),
    warning: Color::from_rgb(0.706, 0.325, 0.035),
    warning_soft: Color::from_rgba(0.851, 0.467, 0.024, 0.12),
    danger: Color::from_rgb(0.761, 0.149, 0.149),
    danger_soft: Color::from_rgba(0.863, 0.149, 0.149, 0.10),
    info: Color::from_rgb(0.145, 0.388, 0.922),
    info_soft: Color::from_rgba(0.145, 0.388, 0.922, 0.10),

    prov_local: Color::from_rgb(0.769, 0.282, 0.086),
    prov_gdrive: Color::from_rgb(0.145, 0.388, 0.922),
    prov_alpha: Color::from_rgb(0.020, 0.549, 0.384),
    prov_webdav: Color::from_rgb(0.820, 0.451, 0.024),
    prov_planned: Color::from_rgb(0.478, 0.533, 0.600),

    border_subtle: Color::from_rgb(0.894, 0.894, 0.906), // #E4E4E7
    border_default: Color::from_rgb(0.827, 0.827, 0.847),
    border_strong: Color::from_rgb(0.698, 0.706, 0.733),
    focus_ring: Color::from_rgb(0.769, 0.282, 0.086),
};

/// Builds the global Iced [`Theme`] aligned with the active `DriveQuilt` theme mode.
#[must_use]
pub(crate) fn active_theme(dark: bool) -> Theme {
    let t = tokens(dark);
    Theme::custom(
        format!("DriveQuilt {}", active_mode().label()),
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
pub(crate) fn provider_color(kind: &str, dark: bool) -> Color {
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

/// Primary bordered card container with smooth curved corners (zero SDF blur shadow).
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
            shadow: Shadow::default(),
            ..container::Style::default()
        }
    }
}

/// Elevated floating panel style (popovers, context menus, inspector) with curved corners.
pub(crate) fn elevated_style(dark: bool, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface_elevated)),
            border: Border {
                color: t.border_strong,
                width: 1.0,
                radius: radius.into(),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        }
    }
}

/// Modal dialog surface style with strong hairline border and curved corners.
pub(crate) fn modal_style(dark: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface_elevated)),
            border: Border {
                color: t.border_strong,
                width: 1.0,
                radius: R_XL.into(),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        }
    }
}

/// Bordered flat surface helper with explicit border width and curved corners.
pub(crate) fn pane_style(dark: bool, focused: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tokens(dark);
        container::Style {
            background: Some(Background::Color(t.surface)),
            border: Border {
                color: if focused { t.accent } else { t.border_subtle },
                width: 1.0,
                radius: R_LG.into(),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        }
    }
}

/// Solid flat surface style with crisp optional border.
pub(crate) fn flat_surface(
    bg: Color,
    border_color: Color,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: if border_color.a > 0.0 { 1.0 } else { 0.0 },
            radius: radius.into(),
        },
        shadow: Shadow::default(),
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

/// Interactive card button with crisp border & hover state (zero shadow halo).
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
            shadow: Shadow::default(),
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

/// Explorer tab item style inside the unified top window tab strip.
pub(crate) fn btn_tab(
    dark: bool,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tokens(dark);
        let (bg, fg, border_c) = match (active, status) {
            (true, _) => (t.topbar_bg, t.text_primary, t.border_default),
            (false, button::Status::Hovered) => {
                (t.surface_hover, t.text_primary, Color::TRANSPARENT)
            }
            _ => (Color::TRANSPARENT, t.text_muted, Color::TRANSPARENT),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: if active { 1.0 } else { 0.0 },
                radius: R_SM.into(),
            },
            shadow: Shadow::default(),
            snap: true,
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
                Color::from_rgba(t.text_muted.r, t.text_muted.g, t.text_muted.b, 0.24)
            }
            scrollable::Status::Hovered { .. } => {
                Color::from_rgba(t.text_muted.r, t.text_muted.g, t.text_muted.b, 0.48)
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
                border: Border {
                    color: t.border_default,
                    width: 1.0,
                    radius: R_SM.into(),
                },
                shadow: Shadow::default(),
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
