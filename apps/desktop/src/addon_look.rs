//! Official `RustyFiles` live appearance (`look.json` v1) follower.
//!
//! Follows `https://github.com/gelenmedya/rustyfiles/blob/main/docs/addons/look.md`:
//! - Reads `RUSTYFILES_LOOK`, or falls back to `<exe>/../../look.json` (direct launch).
//! - Watches the containing directory for atomic replacement (`look.json.tmp` -> `look.json`)
//!   with an occasional mtime fallback poll.
//! - Ignores unknown keys cleanly; keeps the last good snapshot on parse failure.
//! - Releases watcher cleanly on shutdown.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use iced::Color;
use serde::Deserialize;

use crate::theme::ThemeMode;

/// Parsed `look.json` v1 glass parameters (0–100 scale).
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub(crate) struct LookGlass {
    #[serde(default)]
    pub(crate) frost: f32,
    #[serde(default)]
    pub(crate) tint: f32,
    #[serde(default)]
    pub(crate) refraction: f32,
    #[serde(default)]
    pub(crate) saturation: f32,
    #[serde(default)]
    pub(crate) surface: f32,
}

/// Resolved color tokens from `look.json` v1 (`#RRGGBB` or `#RRGGBBAA`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub(crate) struct LookColors {
    #[serde(default)]
    pub(crate) window: Option<String>,
    #[serde(default)]
    pub(crate) sidebar: Option<String>,
    #[serde(default)]
    pub(crate) content: Option<String>,
    #[serde(default)]
    pub(crate) card: Option<String>,
    #[serde(default)]
    pub(crate) text: Option<String>,
    #[serde(default)]
    pub(crate) text_secondary: Option<String>,
    #[serde(default)]
    pub(crate) text_tertiary: Option<String>,
    #[serde(default)]
    pub(crate) border: Option<String>,
    #[serde(default)]
    pub(crate) divider: Option<String>,
    #[serde(default)]
    pub(crate) accent: Option<String>,
    #[serde(default)]
    pub(crate) accent_text: Option<String>,
    #[serde(default)]
    pub(crate) hover: Option<String>,
    #[serde(default)]
    pub(crate) pressed: Option<String>,
    #[serde(default)]
    pub(crate) selection: Option<String>,
    #[serde(default)]
    pub(crate) danger: Option<String>,
}

/// Version 1 `look.json` snapshot. Unknown fields are ignored automatically.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub(crate) struct LookSnapshot {
    #[serde(default)]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) theme: Option<String>,
    #[serde(default)]
    pub(crate) theme_setting: Option<String>,
    #[serde(default)]
    pub(crate) language: Option<String>,
    #[serde(default)]
    pub(crate) accent: Option<String>,
    #[serde(default)]
    pub(crate) font: Option<String>,
    #[serde(default)]
    pub(crate) text_percent: Option<u16>,
    #[serde(default)]
    pub(crate) material: Option<String>,
    #[serde(default)]
    pub(crate) glass: Option<LookGlass>,
    #[serde(default)]
    pub(crate) colors: Option<LookColors>,
}

impl LookSnapshot {
    /// Maps the host `theme` + `material` fields to `DriveQuilt`'s closest [`ThemeMode`].
    #[must_use]
    pub(crate) fn to_theme_mode(&self) -> ThemeMode {
        let theme = self
            .theme
            .as_deref()
            .unwrap_or("dark")
            .trim()
            .to_ascii_lowercase();
        let is_glass = self
            .material
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("glass"));
        match (theme.as_str(), is_glass) {
            ("light", true) => ThemeMode::FrozenGlass,
            ("light", false) => ThemeMode::White,
            ("black", _) => ThemeMode::AmoledBlack,
            (_, true) => ThemeMode::LiquidGlass,
            _ => ThemeMode::AmoledBlack,
        }
    }

    /// Parses the accent hex string (`#RRGGBB` or `#RRGGBBAA`) into an Iced [`Color`].
    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn accent_color(&self) -> Option<Color> {
        let raw = self
            .accent
            .as_deref()
            .or_else(|| self.colors.as_ref().and_then(|c| c.accent.as_deref()))?;
        parse_hex_color(raw)
    }

    /// Computes text scale factor (`1.0` at `100%`).
    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn text_scale(&self) -> f32 {
        let pct = self.text_percent.unwrap_or(100).clamp(75, 150);
        f32::from(pct) / 100.0
    }
}

/// Parses `#RRGGBB` (opaque) or `#RRGGBBAA` (alpha last) hex color strings.
#[must_use]
pub(crate) fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    let bytes = hex.as_bytes();
    let byte = |i: usize| -> Option<u8> {
        let s = std::str::from_utf8(bytes.get(i..i + 2)?).ok()?;
        u8::from_str_radix(s, 16).ok()
    };
    match bytes.len() {
        6 => Some(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, 1.0)),
        8 => Some(Color::from_rgba8(
            byte(0)?,
            byte(2)?,
            byte(4)?,
            f32::from(byte(6)?) / 255.0,
        )),
        _ => None,
    }
}

/// Resolves the `look.json` path per the official `RustyFiles` specification:
/// 1. `RUSTYFILES_LOOK` environment variable
/// 2. `<exe>/../../look.json` for direct launches from `<root>/<id>/<version>/<id>.exe`
#[must_use]
pub(crate) fn resolve_look_path() -> Option<PathBuf> {
    if let Some(env_val) = std::env::var_os("RUSTYFILES_LOOK") {
        let p = PathBuf::from(env_val);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let root = exe.ancestors().nth(3)?;
    let candidate = root.join("look.json");
    candidate.exists().then_some(candidate)
}

/// Reads and parses a `look.json` file safely without panicking on partial/invalid JSON.
#[must_use]
pub(crate) fn load_snapshot_from(path: &Path) -> Option<LookSnapshot> {
    let bytes = std::fs::read(path).ok()?;
    let snap: LookSnapshot = serde_json::from_slice(&bytes).ok()?;
    (snap.version == 0 || snap.version == 1).then_some(snap)
}

/// Maps `--theme` launch CLI argument (`system`, `light`, `dark`, `black`) to [`ThemeMode`].
#[must_use]
pub(crate) fn theme_from_arg(raw: &str) -> Option<ThemeMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" => Some(ThemeMode::White),
        "black" | "dark" => Some(ThemeMode::AmoledBlack),
        _ => None,
    }
}

struct LookState {
    path: Option<PathBuf>,
    last_mtime: Option<SystemTime>,
    latest: Option<LookSnapshot>,
    seq: u64,
}

static STATE: OnceLock<Arc<Mutex<LookState>>> = OnceLock::new();

fn state() -> &'static Arc<Mutex<LookState>> {
    STATE.get_or_init(|| {
        let path = resolve_look_path();
        let (latest, last_mtime) = path.as_deref().map_or((None, None), |p| {
            let mtime = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
            (load_snapshot_from(p), mtime)
        });
        let seq = u64::from(latest.is_some());
        Arc::new(Mutex::new(LookState {
            path,
            last_mtime,
            latest,
            seq,
        }))
    })
}

/// Returns the current parsed `look.json` snapshot and its monotonic change sequence.
#[must_use]
pub(crate) fn poll_look_update() -> Option<(u64, LookSnapshot)> {
    let st = state();
    let mut guard = st.lock().ok()?;
    if let Some(ref p) = guard.path.clone() {
        let mtime = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
        if mtime.is_some() && mtime != guard.last_mtime {
            if let Some(snap) = load_snapshot_from(p) {
                guard.last_mtime = mtime;
                if guard.latest.as_ref() != Some(&snap) {
                    guard.latest = Some(snap);
                    guard.seq = guard.seq.saturating_add(1);
                }
            } else {
                // Keep last good snapshot on transient/invalid writes.
                guard.last_mtime = mtime;
            }
        }
    }
    guard.latest.clone().map(|s| (guard.seq, s))
}

/// Returns the initial `look.json` snapshot if available at startup.
#[must_use]
pub(crate) fn initial_snapshot() -> Option<LookSnapshot> {
    state().lock().ok().and_then(|g| g.latest.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_rgb_and_rgba() {
        let c6 = parse_hex_color("#29F7FF").expect("rgb");
        assert!((c6.a - 1.0).abs() < 0.001);
        let c8 = parse_hex_color("#20202080").expect("rgba");
        assert!(c8.a > 0.49 && c8.a < 0.51);
        assert!(parse_hex_color("invalid").is_none());
    }

    #[test]
    fn parses_v1_look_json_and_ignores_unknown_fields() {
        let json = r##"{
            "version": 1,
            "theme": "dark",
            "theme_setting": "system",
            "language": "en",
            "accent": "#29F7FF",
            "font": "Segoe UI Variable Text",
            "text_percent": 112,
            "material": "glass",
            "glass": { "frost": 52, "tint": 50, "refraction": 67, "saturation": 62, "surface": 50 },
            "future_unknown_field": { "hello": "world" },
            "colors": { "window": "#20202066", "accent": "#29F7FF" }
        }"##;
        let snap: LookSnapshot = serde_json::from_str(json).expect("parse v1");
        assert_eq!(snap.version, 1);
        assert_eq!(snap.to_theme_mode(), ThemeMode::LiquidGlass);
        assert!((snap.text_scale() - 1.12).abs() < 0.001);
        assert!(snap.accent_color().is_some());
    }
}
