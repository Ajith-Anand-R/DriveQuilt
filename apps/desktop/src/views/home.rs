//! File Explorer Home screen — the primary landing experience for `DriveQuilt`.
//!
//! Prioritizes immediate file exploration over administrative KPI dashboards:
//! Quick Access folders, pinned Favorites, auto-discovered Local & Removable drives,
//! connected Cloud/Remote accounts, and filterable Recent files.
//! Detailed capacity KPIs, utilization charts, and treemaps live in Storage Analytics.

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};

use crate::backend::ProviderSummary;
use crate::charts;
use crate::components::{self, badge, h_divider, status_dot};
use crate::format::{
    format_bytes, format_opt_bytes, format_relative_ms, now_epoch_ms, provider_kind_label,
    usage_percent,
};
use crate::icons::{self, Icon};
use crate::local_devices::{QuickAccessFolder, QuickFolderKind, explorer_tab_label};
use crate::state::{DriveQuiltApp, HomeRecentFilter, Message, NavTab};
use crate::theme::{
    self, FS_CAPTION, FS_MICRO, FS_SMALL, ICON_MD, ICON_SM, R_MD, R_SM, SP_LG, SP_MD, SP_SM,
};

/// Renders the primary Explorer Home screen.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let mut page = column![].spacing(SP_LG).width(Length::Fill);

    // 1. Quick Access folders
    page = page.push(build_quick_access_section(app, dark));

    // 2. Pinned Favorites (only when user has pinned items)
    if !app.favorites.is_empty() {
        page = page.push(build_favorites_section(app, dark));
    }

    // 3. Drives & Devices (auto-discovered Local + Removable + Network)
    page = page.push(build_drives_section(app, dark));

    // 4. Connected Cloud & Remote Storage
    page = page.push(build_cloud_section(app, dark));

    // 5. Recent Files with inline filter pills
    page = page.push(build_recent_section(app, now_ms, dark));

    let body = container(page)
        .padding([16, 22])
        .width(Length::Fill)
        .style(theme::flat_surface(t.window_bg, Color::TRANSPARENT, 0.0));

    components::slim_scroll(body, dark)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn section_title<'a>(
    label: &'static str,
    trailing: Option<Element<'a, Message>>,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut r = row![
        text(label)
            .size(FS_SMALL)
            .color(t.text_secondary)
            .width(Length::Fill),
    ]
    .align_y(Alignment::Center);
    if let Some(tr) = trailing {
        r = r.push(tr);
    }
    r.into()
}

fn quick_folder_visual(kind: QuickFolderKind, dark: bool) -> (Icon, Color) {
    match kind {
        QuickFolderKind::Desktop => (
            Icon::Desktop,
            if dark {
                Color::from_rgb(0.396, 0.647, 0.969)
            } else {
                Color::from_rgb(0.145, 0.388, 0.922)
            },
        ),
        QuickFolderKind::Downloads => (
            Icon::Downloads,
            if dark {
                Color::from_rgb(0.098, 0.722, 0.651)
            } else {
                Color::from_rgb(0.051, 0.506, 0.463)
            },
        ),
        QuickFolderKind::Documents => (
            Icon::FileText,
            if dark {
                Color::from_rgb(0.898, 0.706, 0.302)
            } else {
                Color::from_rgb(0.769, 0.525, 0.114)
            },
        ),
        QuickFolderKind::Pictures => (
            Icon::FileImage,
            if dark {
                Color::from_rgb(0.204, 0.827, 0.600)
            } else {
                Color::from_rgb(0.020, 0.549, 0.384)
            },
        ),
        QuickFolderKind::Music => (
            Icon::Music,
            if dark {
                Color::from_rgb(0.929, 0.643, 0.165)
            } else {
                Color::from_rgb(0.706, 0.325, 0.035)
            },
        ),
        QuickFolderKind::Videos => (
            Icon::Videos,
            if dark {
                Color::from_rgb(0.686, 0.545, 0.969)
            } else {
                Color::from_rgb(0.478, 0.255, 0.851)
            },
        ),
    }
}

fn build_quick_access_section<'a>(app: &'a DriveQuiltApp, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let folders = &app.local_devices.quick_access;

    let grid: Element<'a, Message> = if folders.is_empty() {
        container(
            text("No standard user folders detected.")
                .size(FS_CAPTION)
                .color(t.text_muted),
        )
        .padding([10, 12])
        .style(theme::card_style(dark))
        .into()
    } else {
        let cols = if app.window_width >= 1320.0 {
            6
        } else if app.window_width >= 1000.0 {
            3
        } else {
            2
        };
        let mut grid_col = column![].spacing(SP_SM);
        for chunk in folders.chunks(cols) {
            let mut r = row![].spacing(SP_SM);
            for folder in chunk {
                r = r.push(quick_access_tile(folder, dark));
            }
            for _ in 0..(cols - chunk.len()) {
                r = r.push(space().width(Length::Fill));
            }
            grid_col = grid_col.push(r);
        }
        grid_col.into()
    };

    column![section_title("Quick access", None, dark), grid]
        .spacing(SP_SM)
        .into()
}

fn quick_access_tile(folder: &QuickAccessFolder, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let (ic, color) = quick_folder_visual(folder.kind, dark);
    let icon_bg = Color::from_rgba(color.r, color.g, color.b, if dark { 0.14 } else { 0.10 });
    let content = row![
        container(icons::icon(ic, ICON_MD, color))
            .width(34)
            .height(34)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::flat_surface(icon_bg, Color::TRANSPARENT, R_SM)),
        column![
            text(folder.label)
                .size(FS_SMALL)
                .color(t.text_primary)
                .wrapping(text::Wrapping::None),
            text("Folder").size(FS_MICRO).color(t.text_muted),
        ]
        .spacing(1)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    button(content)
        .width(Length::Fill)
        .padding([10, 12])
        .style(theme::btn_card(dark, false))
        .on_press(Message::NavigateTo(folder.path.clone()))
        .into()
}

fn build_favorites_section(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut r = row![].spacing(SP_SM);
    for fav in app.favorites.iter().take(6) {
        let label = explorer_tab_label(fav);
        r = r.push(
            button(
                row![
                    icons::icon(Icon::Pin, 13.0, t.accent),
                    text(label)
                        .size(FS_CAPTION)
                        .color(t.text_primary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([6, 11])
            .style(theme::btn_card(dark, false))
            .on_press(Message::NavigateTo(fav.clone())),
        );
    }
    column![section_title("Favorites", None, dark), r.wrap()]
        .spacing(SP_SM)
        .into()
}

fn build_drives_section<'a>(app: &'a DriveQuiltApp, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut all_vols: Vec<&drivequilt_native_ops::VolumeInfo> = Vec::new();
    all_vols.extend(app.local_devices.local_drives.iter());
    all_vols.extend(app.local_devices.removable_drives.iter());
    all_vols.extend(app.local_devices.network_drives.iter());

    let trailing = button(
        row![
            icons::icon(Icon::BarChart, 13.0, t.text_muted),
            text("Storage Analytics")
                .size(FS_CAPTION)
                .color(t.text_secondary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([3, 7])
    .style(theme::btn_ghost(dark, false))
    .on_press(Message::SwitchTab(NavTab::Analytics));

    let body: Element<'a, Message> = if all_vols.is_empty() {
        container(
            text("Detecting local storage devices…")
                .size(FS_CAPTION)
                .color(t.text_muted),
        )
        .padding([10, 12])
        .style(theme::card_style(dark))
        .into()
    } else {
        let cols = if app.window_width >= 1150.0 { 3 } else { 2 };
        let mut grid_col = column![].spacing(SP_SM);
        for chunk in all_vols.chunks(cols) {
            let mut r = row![].spacing(SP_SM);
            for vol in chunk {
                r = r.push(volume_card(vol, dark));
            }
            for _ in 0..(cols - chunk.len()) {
                r = r.push(space().width(Length::Fill));
            }
            grid_col = grid_col.push(r);
        }
        grid_col.into()
    };

    column![section_title("Drives", Some(trailing.into()), dark), body]
        .spacing(SP_SM)
        .into()
}

fn volume_card(vol: &drivequilt_native_ops::VolumeInfo, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let pct = usage_percent(vol.used_bytes(), vol.total_bytes);
    let bar_color = if pct.is_some_and(|p| p >= 90.0) {
        t.danger
    } else if pct.is_some_and(|p| p >= 78.0) {
        t.warning
    } else {
        t.accent
    };
    let ic = match vol.kind {
        drivequilt_native_ops::VolumeKind::Removable => Icon::Usb,
        drivequilt_native_ops::VolumeKind::Remote => Icon::Network,
        _ => Icon::HardDrive,
    };
    let root_str = vol.root.to_string_lossy().into_owned();

    let space_line = match (vol.free_bytes, vol.total_bytes) {
        (Some(free), Some(total)) => {
            format!("{} free of {}", format_bytes(free), format_bytes(total))
        }
        _ => "Space unavailable".to_owned(),
    };

    let mut meta_col = column![
        row![
            text(&vol.label)
                .size(FS_SMALL)
                .color(t.text_primary)
                .wrapping(text::Wrapping::None)
                .width(Length::Fill),
            if let Some(ref fs) = vol.fs_name {
                badge(fs.clone(), t.text_muted, t.surface_subtle)
            } else {
                space().width(0).into()
            },
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(6)
    .width(Length::Fill);

    if let Some(p) = pct {
        meta_col = meta_col.push(charts::mini_capacity_bar(p / 100.0, bar_color, dark));
        meta_col = meta_col.push(
            row![
                text(space_line)
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(Length::Fill),
                text(format!("{p:.0}%")).size(FS_MICRO).color(if p >= 90.0 {
                    t.danger
                } else {
                    t.text_secondary
                }),
            ]
            .align_y(Alignment::Center),
        );
    } else {
        meta_col = meta_col.push(text(space_line).size(FS_MICRO).color(t.text_muted));
    }

    let card_body = row![
        container(icons::icon(ic, 20.0, t.text_secondary))
            .width(38)
            .height(38)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::flat_surface(
                t.surface_subtle,
                Color::TRANSPARENT,
                R_SM
            )),
        meta_col,
    ]
    .spacing(SP_MD)
    .align_y(Alignment::Center);

    button(card_body)
        .width(Length::Fill)
        .padding([12, 14])
        .style(theme::btn_card(dark, false))
        .on_press(Message::NavigateTo(root_str))
        .into()
}

fn build_cloud_section<'a>(app: &'a DriveQuiltApp, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let providers: Vec<&ProviderSummary> = app
        .dashboard
        .as_ref()
        .map_or_else(Vec::new, |d| d.providers.iter().collect());

    let trailing = button(
        row![
            icons::icon(Icon::Plus, 13.0, t.accent),
            text("Connect account").size(FS_CAPTION).color(t.accent),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([3, 7])
    .style(theme::btn_ghost(dark, false))
    .on_press(Message::SwitchTab(NavTab::Storage));

    let body: Element<'a, Message> = if providers.is_empty() {
        button(
            row![
                icons::icon(Icon::Cloud, ICON_SM, t.text_muted),
                text("Connect Google Drive, Alpha Cloud, WebDAV, S3, or another local folder")
                    .size(FS_CAPTION)
                    .color(t.text_secondary)
                    .width(Length::Fill),
                text("Manage →").size(FS_CAPTION).color(t.accent),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .style(theme::btn_card(dark, false))
        .on_press(Message::SwitchTab(NavTab::Storage))
        .into()
    } else {
        let cols = if app.window_width >= 1150.0 { 3 } else { 2 };
        let mut grid_col = column![].spacing(SP_SM);
        for chunk in providers.chunks(cols) {
            let mut r = row![].spacing(SP_SM);
            for p in chunk {
                r = r.push(provider_mini_card(p, dark));
            }
            for _ in 0..(cols - chunk.len()) {
                r = r.push(space().width(Length::Fill));
            }
            grid_col = grid_col.push(r);
        }
        grid_col.into()
    };

    column![
        section_title("Connected storage & cloud", Some(trailing.into()), dark),
        body
    ]
    .spacing(SP_SM)
    .into()
}

fn provider_mini_card(p: &ProviderSummary, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let prov_c = theme::provider_color(&p.kind, dark);
    let dot_c = if p.is_online { t.success } else { t.warning };
    let pct = usage_percent(p.used_bytes, p.total_bytes);

    let mut info = column![
        row![
            text(&p.name)
                .size(FS_SMALL)
                .color(t.text_primary)
                .wrapping(text::Wrapping::None)
                .width(Length::Fill),
            status_dot(dot_c, 6.0),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        text(
            p.remote_email
                .clone()
                .unwrap_or_else(|| provider_kind_label(&p.kind).to_owned()),
        )
        .size(FS_MICRO)
        .color(t.text_muted)
        .wrapping(text::Wrapping::None),
    ]
    .spacing(3)
    .width(Length::Fill);

    if let Some(percent) = pct {
        info = info.push(charts::mini_capacity_bar(percent / 100.0, prov_c, dark));
    }

    let body = row![components::provider_avatar(&p.kind, 34.0, dark), info,]
        .spacing(10)
        .align_y(Alignment::Center);

    button(body)
        .width(Length::Fill)
        .padding([10, 12])
        .style(theme::btn_card(dark, false))
        .on_press(Message::NavigateTo(format!("/{}", p.id)))
        .into()
}

#[allow(clippy::too_many_lines)]
fn build_recent_section<'a>(
    app: &'a DriveQuiltApp,
    now_ms: i64,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);

    let chips: [(HomeRecentFilter, &'static str); 7] = [
        (HomeRecentFilter::All, "All"),
        (HomeRecentFilter::Last24h, "24h"),
        (HomeRecentFilter::Last7d, "7 days"),
        (HomeRecentFilter::Last30d, "30 days"),
        (HomeRecentFilter::Under1Mb, "< 1 MB"),
        (HomeRecentFilter::Mid1To100Mb, "1–100 MB"),
        (HomeRecentFilter::Over100Mb, "> 100 MB"),
    ];
    let mut filter_row = row![
        text("Recent").size(FS_SMALL).color(t.text_secondary),
        space().width(8),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    for (f, label) in chips {
        let active = app.home_recent_filter == f;
        filter_row = filter_row.push(
            button(text(label).size(FS_MICRO))
                .padding([3, 8])
                .style(theme::btn_chip(dark, active))
                .on_press(Message::SetHomeRecentFilter(f)),
        );
    }
    filter_row = filter_row.push(space().width(Length::Fill));
    filter_row = filter_row.push(
        button(text("View all").size(FS_CAPTION).color(t.accent))
            .padding([2, 6])
            .style(theme::btn_ghost(dark, false))
            .on_press(Message::SwitchTab(NavTab::Recent)),
    );

    let source = if !app.recent_files.is_empty() {
        app.recent_files.as_slice()
    } else if let Some(d) = &app.dashboard {
        d.recent_files.as_slice()
    } else {
        &[]
    };

    let filtered: Vec<_> = source
        .iter()
        .filter(|item| {
            matches_recent_filter(
                item.modified_at,
                item.size_bytes,
                now_ms,
                app.home_recent_filter,
            )
        })
        .take(15)
        .collect();

    let table: Element<'a, Message> = if filtered.is_empty() {
        container(
            row![
                icons::icon(Icon::Clock, ICON_SM, t.text_muted),
                text(if source.is_empty() {
                    "No indexed recent files yet. Browse any local drive above or run indexing from Storage Analytics."
                } else {
                    "No recent files match the active filter."
                })
                .size(FS_CAPTION)
                .color(t.text_muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([16, 14])
        .style(theme::card_style(dark))
        .into()
    } else {
        let header = container(
            row![
                space().width(24),
                text("Name")
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(Length::FillPortion(4)),
                text("Location")
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(Length::FillPortion(4)),
                text("Size").size(FS_MICRO).color(t.text_muted).width(84),
                text("Modified")
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(116),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::flat_surface(
            t.surface_subtle,
            Color::TRANSPARENT,
            0.0,
        ));

        let mut list = column![header, h_divider(dark)].width(Length::Fill);
        for (idx, item) in filtered.iter().enumerate() {
            let parent = crate::local_devices::parent_explorer_path(&item.virtual_path);
            let r = row![
                components::file_icon_plain(&item.name, false, "file", 16.0, dark),
                text(&item.name)
                    .size(FS_CAPTION)
                    .color(t.text_primary)
                    .wrapping(text::Wrapping::None)
                    .width(Length::FillPortion(4)),
                text(parent.clone())
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .wrapping(text::Wrapping::None)
                    .width(Length::FillPortion(4)),
                text(format_opt_bytes(item.size_bytes))
                    .size(FS_MICRO)
                    .color(t.text_secondary)
                    .width(84),
                text(format_relative_ms(item.modified_at, now_ms))
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(116),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            list = list.push(
                button(r)
                    .width(Length::Fill)
                    .padding([6, 12])
                    .style(theme::btn_row(dark, false, 0.0))
                    .on_press(Message::NavigateTo(parent)),
            );
            if idx + 1 < filtered.len() {
                list = list.push(h_divider(dark));
            }
        }
        container(list)
            .width(Length::Fill)
            .style(theme::flat_surface(t.surface, t.border_subtle, R_MD))
            .into()
    };

    column![filter_row, table].spacing(SP_SM).into()
}

fn matches_recent_filter(
    modified_at: Option<i64>,
    size_bytes: Option<u64>,
    now_ms: i64,
    filter: HomeRecentFilter,
) -> bool {
    match filter {
        HomeRecentFilter::All => true,
        HomeRecentFilter::Last24h => modified_at.is_some_and(|m| now_ms - m <= 86_400_000),
        HomeRecentFilter::Last7d => modified_at.is_some_and(|m| now_ms - m <= 7 * 86_400_000),
        HomeRecentFilter::Last30d => modified_at.is_some_and(|m| now_ms - m <= 30 * 86_400_000),
        HomeRecentFilter::Under1Mb => size_bytes.is_some_and(|s| s < 1_048_576),
        HomeRecentFilter::Mid1To100Mb => {
            size_bytes.is_some_and(|s| (1_048_576..=104_857_600).contains(&s))
        }
        HomeRecentFilter::Over100Mb => size_bytes.is_some_and(|s| s > 104_857_600),
    }
}
