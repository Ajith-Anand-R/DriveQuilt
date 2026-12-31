//! Settings screen: Theme mode, layout preferences, indexing defaults,
//! metadata DB maintenance, OS keyring status, keyboard shortcuts, and About.

use iced::widget::{button, checkbox, column, container, row, space, text};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider, kv_row};
use crate::format::format_bytes;
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, ExplorerViewMode, Message, NavTab};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_MICRO, FS_SMALL, FS_TITLE, ICON_SM, R_LG, R_MD,
    SP_LG, SP_MD, SP_SM, ThemeMode,
};

const SHORTCUTS: [(&str, &str); 14] = [
    ("Ctrl + K / Ctrl + F", "Focus universal search bar"),
    ("Ctrl + B", "Collapse or expand sidebar"),
    ("Ctrl + R / F5", "Refresh storage status & files"),
    ("Ctrl + A", "Select all entries in Explorer"),
    ("Ctrl + T", "Open a new Explorer tab"),
    ("Ctrl + Shift + D", "Toggle dual-pane Explorer mode"),
    ("F6", "Switch active pane in dual-pane mode"),
    (
        "Ctrl + C / X / V",
        "Copy, cut, and paste via transfer queue",
    ),
    ("F2", "Rename selected file or folder"),
    ("Ctrl + Z", "Undo last bulk rename"),
    ("Alt + Left/Right/Up", "Back, forward, or parent folder"),
    ("Delete", "Confirm delete selected items"),
    ("Escape", "Close menus, dialogs, or modals"),
    ("Ctrl + 1 .. 9, 0 / ,", "Jump between views or Settings"),
];

/// Renders the Settings screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = column![
        text("Settings").size(FS_TITLE).color(t.text_primary),
        text("Appearance, workspace behavior, metadata database, security, and shortcuts.")
            .size(FS_SMALL)
            .color(t.text_muted),
    ]
    .spacing(2);

    // Appearance Card (4 signature DriveQuilt themes)
    let appearance = card(
        column![
            text("Appearance").size(FS_HEADING).color(t.text_primary),
            text("Choose from 4 native DriveQuilt themes. Changes apply instantly and persist locally.")
                .size(FS_CAPTION)
                .color(t.text_muted),
            h_divider(dark),
            row![
                theme_option(
                    ThemeMode::AmoledBlack,
                    app.theme_mode,
                    iced::Color::from_rgb(0.0, 0.0, 0.0),
                    iced::Color::from_rgb(0.878, 0.388, 0.176),
                    dark,
                ),
                theme_option(
                    ThemeMode::LiquidGlass,
                    app.theme_mode,
                    iced::Color::from_rgb(0.047, 0.086, 0.165),
                    iced::Color::from_rgb(0.220, 0.741, 0.973),
                    dark,
                ),
            ]
            .spacing(SP_MD),
            row![
                theme_option(
                    ThemeMode::FrozenGlass,
                    app.theme_mode,
                    iced::Color::from_rgb(0.898, 0.937, 0.976),
                    iced::Color::from_rgb(0.008, 0.518, 0.780),
                    dark,
                ),
                theme_option(
                    ThemeMode::White,
                    app.theme_mode,
                    iced::Color::from_rgb(1.0, 1.0, 1.0),
                    iced::Color::from_rgb(0.769, 0.282, 0.086),
                    dark,
                ),
            ]
            .spacing(SP_MD),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill);

    // Workspace & Indexing Preferences
    let workspace = card(
        column![
            text("Workspace & Indexing").size(FS_HEADING).color(t.text_primary),
            h_divider(dark),
            row![
                column![
                    text("Default Explorer View").size(FS_SMALL).color(t.text_primary),
                    text("Switch between compact list, comfortable table, and visual tile grid.")
                        .size(FS_MICRO)
                        .color(t.text_muted),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(text("Compact").size(FS_CAPTION))
                    .padding([6, 12])
                    .style(theme::btn_chip(dark, app.explorer_view_mode == ExplorerViewMode::Compact))
                    .on_press(Message::SetExplorerViewMode(ExplorerViewMode::Compact)),
                button(text("List").size(FS_CAPTION))
                    .padding([6, 12])
                    .style(theme::btn_chip(dark, app.explorer_view_mode == ExplorerViewMode::List))
                    .on_press(Message::SetExplorerViewMode(ExplorerViewMode::List)),
                button(text("Grid").size(FS_CAPTION))
                    .padding([6, 12])
                    .style(theme::btn_chip(dark, app.explorer_view_mode == ExplorerViewMode::Grid))
                    .on_press(Message::SetExplorerViewMode(ExplorerViewMode::Grid)),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            h_divider(dark),
            checkbox(app.dual_pane_enabled)
                .label("Enable dual-pane side-by-side browsing in Explorer (Ctrl+Shift+D)")
                .size(15)
                .text_size(FS_SMALL)
                .style(theme::styled_checkbox(dark))
                .on_toggle(|_| Message::ToggleDualPane),
            checkbox(app.sidebar_collapsed)
                .label("Start with compact icon-only sidebar")
                .size(15)
                .text_size(FS_SMALL)
                .style(theme::styled_checkbox(dark))
                .on_toggle(|_| Message::ToggleSidebar),
            checkbox(app.index_content_mode)
                .label("Enable content fingerprinting during indexing (slower; computes BLAKE3 partial hashes)")
                .size(15)
                .text_size(FS_SMALL)
                .style(theme::styled_checkbox(dark))
                .on_toggle(Message::SetIndexContentMode),
            checkbox(app.close_to_tray)
                .label("Keep scheduled backups running in the system tray when closing the window")
                .size(15)
                .text_size(FS_SMALL)
                .style(theme::styled_checkbox(dark))
                .on_toggle(Message::ToggleCloseToTray),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill);

    // Security & Data Card
    let (vault_ok, db_path, cfg_path, db_size_str, schema_str) = if let Some(snap) = &app.dashboard
    {
        let db_sz = snap.db_stats.as_ref().map_or_else(
            || "—".to_owned(),
            |s| format_bytes(s.disk_usage.total_bytes()),
        );
        let sv = snap
            .db_stats
            .as_ref()
            .map_or_else(|| "—".to_owned(), |s| format!("v{}", s.schema_version));
        (
            snap.vault_available,
            snap.db_path.clone(),
            snap.config_path.clone(),
            db_sz,
            sv,
        )
    } else {
        (
            false,
            "—".to_owned(),
            "—".to_owned(),
            "—".to_owned(),
            "—".to_owned(),
        )
    };

    let data_card = card(
        column![
            row![
                text("Security & Metadata Database")
                    .size(FS_HEADING)
                    .color(t.text_primary)
                    .width(Length::Fill),
                badge(
                    if vault_ok {
                        "Keyring ready"
                    } else {
                        "Keyring unavailable"
                    },
                    if vault_ok { t.success } else { t.warning },
                    if vault_ok {
                        t.success_soft
                    } else {
                        t.warning_soft
                    },
                ),
            ]
            .align_y(Alignment::Center),
            h_divider(dark),
            kv_row("Config File", cfg_path, dark),
            kv_row("Metadata DB", db_path, dark),
            kv_row(
                "DB Size",
                format!("{db_size_str} (schema {schema_str})"),
                dark
            ),
            kv_row("Secrets", "Zero plaintext credentials stored on disk", dark),
            row![
                space().width(Length::Fill),
                components::secondary_btn(
                    Icon::Database,
                    "Checkpoint SQLite WAL",
                    dark,
                    Some(Message::CheckpointDb),
                ),
            ],
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill);

    // Keyboard shortcuts card
    let mut sc_col = column![
        text("Keyboard Shortcuts")
            .size(FS_HEADING)
            .color(t.text_primary),
        h_divider(dark),
    ]
    .spacing(6);
    for (keys, desc) in SHORTCUTS {
        sc_col = sc_col.push(
            row![
                container(
                    text(keys)
                        .size(FS_MICRO)
                        .font(iced::Font::MONOSPACE)
                        .color(t.accent),
                )
                .padding([3, 8])
                .width(176)
                .style(theme::flat_surface(t.accent_soft, t.border_subtle, R_MD)),
                text(desc).size(FS_CAPTION).color(t.text_secondary),
            ]
            .spacing(SP_MD)
            .align_y(Alignment::Center),
        );
    }
    let shortcuts_card = card(sc_col, dark).width(Length::Fill);

    // About DriveQuilt
    let about_card = card(
        row![
            container(icons::brand_logo(32.0, dark))
                .width(52)
                .height(52)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::flat_surface(t.surface_elevated, t.border_subtle, R_LG)),
            column![
                text(format!("DriveQuilt {}", env!("CARGO_PKG_VERSION")))
                    .size(FS_BODY)
                    .color(t.text_primary),
                text("Unified Storage. Engineered in Rust.")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text("Native desktop storage manager powered by Iced 0.14, Apache OpenDAL, and SQLite FTS5. MIT OR Apache-2.0 · Zero Electron, zero telemetry.")
                    .size(FS_MICRO)
                    .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
        dark,
    )
    .width(Length::Fill);

    // Storage Tools launcher (keeps advanced features out of the main Explorer sidebar)
    let storage_tools_card = card(
        column![
            row![
                text("Storage Tools")
                    .size(FS_HEADING)
                    .color(t.text_primary)
                    .width(Length::Fill),
                badge("All tools ready", t.accent, t.accent_soft),
            ]
            .align_y(Alignment::Center),
            text("Launch full-featured storage utilities without cluttering normal file browsing.")
                .size(FS_MICRO)
                .color(t.text_muted),
            h_divider(dark),
            row![
                tool_launcher_tile(
                    Icon::BarChart,
                    "Storage Analytics",
                    "Usage, treemap & history",
                    Message::SwitchTab(NavTab::Analytics),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::Copy,
                    "Duplicate Manager",
                    "Verified BLAKE3 dedup",
                    Message::SwitchTab(NavTab::Duplicates),
                    dark,
                ),
            ]
            .spacing(SP_SM),
            row![
                tool_launcher_tile(
                    Icon::Layers,
                    "Storage Pools",
                    "Multi-account pooling",
                    Message::SwitchTab(NavTab::Pools),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::Refresh,
                    "Sync & Backup",
                    "Mirror & scheduled jobs",
                    Message::SwitchTab(NavTab::Sync),
                    dark,
                ),
            ]
            .spacing(SP_SM),
            row![
                tool_launcher_tile(
                    Icon::Lock,
                    "Encryption Vault",
                    "XChaCha20-Poly1305",
                    Message::SwitchTab(NavTab::Vault),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::HardDrive,
                    "Connected Storage",
                    "Cloud & provider setup",
                    Message::SwitchTab(NavTab::Storage),
                    dark,
                ),
            ]
            .spacing(SP_SM),
            row![
                tool_launcher_tile(
                    Icon::Transfer,
                    "Transfers",
                    "Queue & speed controls",
                    Message::SwitchTab(NavTab::Transfers),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::Search,
                    "Global Search",
                    "SQLite FTS5 & content",
                    Message::SwitchTab(NavTab::Search),
                    dark,
                ),
            ]
            .spacing(SP_SM),
            row![
                tool_launcher_tile(
                    Icon::Clock,
                    "Recent Files",
                    "Full activity timeline",
                    Message::SwitchTab(NavTab::Recent),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::Database,
                    "Index All Now",
                    "Rebuild FTS5 index",
                    Message::IndexAll,
                    dark,
                ),
            ]
            .spacing(SP_SM),
            row![
                tool_launcher_tile(
                    Icon::Download,
                    "QuiltFetch",
                    "Multi-connection downloads",
                    Message::SwitchTab(NavTab::Downloads),
                    dark,
                ),
                tool_launcher_tile(
                    Icon::Trash,
                    "Recycle Bin",
                    "Full-page recovery & empty",
                    Message::OpenRecycleBin,
                    dark,
                ),
            ]
            .spacing(SP_SM),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill);

    components::slim_scroll(
        container(
            column![
                header,
                appearance,
                storage_tools_card,
                workspace,
                data_card,
                shortcuts_card,
                about_card
            ]
            .spacing(SP_LG)
            .max_width(880)
            .width(Length::Fill),
        )
        .padding([20, 24])
        .width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}

fn tool_launcher_tile(
    ic: Icon,
    title: &'static str,
    subtitle: &'static str,
    msg: Message,
    dark: bool,
) -> Element<'static, Message> {
    let t = theme::tokens(dark);
    button(
        row![
            container(icons::icon(ic, ICON_SM, t.accent))
                .width(32)
                .height(32)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::flat_surface(
                    t.accent_soft,
                    iced::Color::TRANSPARENT,
                    R_MD,
                )),
            column![
                text(title).size(FS_SMALL).color(t.text_primary),
                text(subtitle).size(FS_MICRO).color(t.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            icons::icon(Icon::ChevronRight, 13.0, t.text_disabled),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 12])
    .style(theme::btn_card(dark, false))
    .on_press(msg)
    .into()
}

fn theme_option<'a>(
    mode: ThemeMode,
    current: ThemeMode,
    swatch_bg: iced::Color,
    swatch_accent: iced::Color,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let active = mode == current;
    let swatch = container(
        row![
            container(space().width(10).height(10)).style(theme::flat_surface(
                swatch_accent,
                iced::Color::TRANSPARENT,
                999.0,
            )),
        ]
        .align_y(Alignment::End),
    )
    .width(40)
    .height(32)
    .padding(5)
    .align_x(Alignment::End)
    .align_y(Alignment::End)
    .style(theme::flat_surface(swatch_bg, t.border_strong, R_MD));

    button(
        row![
            swatch,
            column![
                text(mode.label()).size(FS_SMALL).color(if active {
                    t.accent
                } else {
                    t.text_primary
                }),
                text(mode.subtitle()).size(FS_MICRO).color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            if active {
                icons::icon(Icon::CheckCircle, ICON_SM, t.accent)
            } else {
                space().width(ICON_SM).into()
            },
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 14])
    .style(theme::btn_card(dark, active))
    .on_press(Message::SetThemeMode(mode))
    .into()
}
