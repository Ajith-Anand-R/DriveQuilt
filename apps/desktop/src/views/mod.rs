//! Root application shell assembling the collapsible navigation sidebar,
//! top toolbar, active content screen, status footer, and floating overlays.

mod analytics;
pub(crate) mod archive_browser;
pub(crate) mod bulk_rename;
mod dashboard;
mod duplicates;
mod explorer;
mod onboarding;
mod pools;
mod recent;
pub(crate) mod recycle_bin;
mod search;
mod settings;
mod storage;
mod sync;
mod transfers;
mod vault;

use iced::widget::{
    button, column, container, mouse_area, row, space, stack, text, text_input, tooltip,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::charts;
use crate::components::{self, badge, h_divider, icon_btn, status_dot, v_divider, with_tooltip};
use crate::format::{format_relative_ms, now_epoch_ms, path_breadcrumbs, usage_percent};
use crate::icons::{self, Icon};
use crate::state::{
    ConfirmDialog, DriveQuiltApp, ExplorerViewMode, Message, NavTab, NoticeSeverity,
    UNIVERSAL_SEARCH_ID,
};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_MICRO, FS_SMALL, ICON_MD, ICON_SM, R_LG, R_MD,
    SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, SP_MD, SP_SM, STATUSBAR_HEIGHT, TOPBAR_HEIGHT,
};

/// Renders the entire `DriveQuilt` desktop window.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp) -> Element<'_, Message> {
    let dark = app.is_dark();
    let t = theme::tokens(dark);

    let sidebar = build_sidebar(app, dark);
    let topbar = build_topbar(app, dark);

    let content: Element<'_, Message> = match app.active_tab {
        NavTab::Home => {
            if app.has_no_providers() && !app.onboarding_dismissed {
                onboarding::view(app, dark)
            } else {
                dashboard::view(app, dark)
            }
        }
        NavTab::Files => explorer::view(app, dark),
        NavTab::Recent => recent::view(app, dark),
        NavTab::Search => search::view(app, dark),
        NavTab::Duplicates => duplicates::view(app, dark),
        NavTab::Transfers => transfers::view(app, dark),
        NavTab::Storage => storage::view(app, dark),
        NavTab::Pools => pools::view(app, dark),
        NavTab::Sync => sync::view(app, dark),
        NavTab::Vault => vault::view(app, dark),
        NavTab::Analytics => analytics::view(app, dark),
        NavTab::Settings => settings::view(app, dark),
    };

    let statusbar = build_statusbar(app, dark);

    let main_pane = column![
        topbar,
        h_divider(dark),
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::flat_surface(t.window_bg, Color::TRANSPARENT, 0.0)),
        h_divider(dark),
        statusbar,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let base: Element<'_, Message> = row![sidebar, v_divider(dark), main_pane]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    // Compose floating overlays in clean z-order (context menu, notifications, toasts, modals).
    let mut layers = vec![base];

    if let Some(entry) = &app.context_menu_entry {
        let can_modify = app.current_path != "/" && !app.explorer_offline;
        layers.push(explorer::context_menu_overlay(entry, can_modify, dark));
    }

    if app.notifications_open {
        layers.push(build_notifications_popover(app, dark));
    }

    if !app.toasts.is_empty() {
        layers.push(build_toast_stack(app, dark));
    }

    if let Some(kind) = app.connect_modal {
        layers.push(storage::connect_modal_overlay(app, kind, dark));
    }

    if let Some(dialog) = &app.confirm_dialog {
        layers.push(build_confirm_modal(dialog, dark));
    }

    if app.create_pool_modal {
        layers.push(pools::create_pool_modal_overlay(app, dark));
    }

    if app.create_sync_modal {
        layers.push(sync::create_sync_modal_overlay(app, dark));
    }

    if app.bulk_rename.open {
        layers.push(bulk_rename::modal_overlay(app, dark));
    }

    if app.archive_browser.open {
        layers.push(archive_browser::modal_overlay(app, dark));
    }

    if app.recycle_bin.open {
        layers.push(recycle_bin::modal_overlay(app, dark));
    }

    if let Some(warning) = &app.duplicates.pending_upload_warning {
        layers.push(build_upload_duplicate_modal(warning, dark));
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[allow(clippy::too_many_lines)]
fn build_sidebar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let collapsed = app.sidebar_collapsed;
    let width = if collapsed {
        SIDEBAR_COLLAPSED_WIDTH
    } else {
        SIDEBAR_WIDTH
    };

    // Brand Header
    let logo = container(icons::icon(Icon::BrandLogo, 22.0, t.accent))
        .width(32)
        .height(32)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            t.accent_soft,
            Color::from_rgba(t.accent.r, t.accent.g, t.accent.b, 0.24),
            R_MD,
        ));

    let brand_header: Element<'_, Message> = if collapsed {
        container(logo)
            .width(Length::Fill)
            .padding([12, 0])
            .align_x(Alignment::Center)
            .into()
    } else {
        container(
            row![
                logo,
                column![
                    text("DriveQuilt").size(FS_HEADING).color(t.text_primary),
                    text("Unified Storage").size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(0)
                .width(Length::Fill),
                icon_btn(
                    Icon::SidebarToggle,
                    "Collapse Sidebar (Ctrl+B)",
                    dark,
                    false,
                    Some(Message::ToggleSidebar),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .padding([12, 12])
        .into()
    };

    let active_xfer = app.active_transfer_count();
    let dup_groups = app
        .duplicates
        .summary
        .as_ref()
        .map_or(0, |s| usize::try_from(s.group_count).unwrap_or(0));
    let nav_items: [(NavTab, Icon, &'static str, Option<usize>); 12] = [
        (NavTab::Home, Icon::Home, "Home", None),
        (NavTab::Files, Icon::Folder, "All Files", None),
        (NavTab::Recent, Icon::Clock, "Recent Files", None),
        (NavTab::Search, Icon::Search, "Global Search", None),
        (
            NavTab::Duplicates,
            Icon::Copy,
            "Duplicates",
            (dup_groups > 0).then_some(dup_groups),
        ),
        (
            NavTab::Transfers,
            Icon::Transfer,
            "Transfers",
            (active_xfer > 0).then_some(active_xfer),
        ),
        (NavTab::Storage, Icon::HardDrive, "Connected Storage", None),
        (NavTab::Pools, Icon::Layers, "Storage Pools", None),
        (NavTab::Sync, Icon::Refresh, "Sync & Backup", None),
        (NavTab::Vault, Icon::Lock, "Encryption Vault", None),
        (NavTab::Analytics, Icon::BarChart, "Storage Analytics", None),
        (NavTab::Settings, Icon::Settings, "Settings", None),
    ];

    let mut nav_col = column![].spacing(2);
    for (tab, ic, label, badge_count) in nav_items {
        nav_col = nav_col.push(nav_button(
            app,
            tab,
            ic,
            label,
            badge_count,
            collapsed,
            dark,
        ));
    }

    // Connected Storage accounts section inside sidebar
    let mut storage_section = column![].spacing(4);
    if !collapsed {
        storage_section = storage_section.push(
            container(
                row![
                    text("STORAGE")
                        .size(FS_MICRO)
                        .color(t.text_muted)
                        .width(Length::Fill),
                    button(icons::icon(Icon::Plus, 12.0, t.text_muted))
                        .padding(2)
                        .style(theme::btn_ghost(dark, false))
                        .on_press(Message::SwitchTab(NavTab::Storage)),
                ]
                .align_y(Alignment::Center),
            )
            .padding([8, 10]),
        );

        if let Some(snap) = &app.dashboard {
            if snap.providers.is_empty() {
                storage_section = storage_section.push(
                    container(
                        text("No storage connected")
                            .size(FS_MICRO)
                            .color(t.text_disabled),
                    )
                    .padding([4, 10]),
                );
            } else {
                for p in snap.providers.iter().take(6) {
                    let dot_c = if p.is_online { t.success } else { t.warning };
                    let prov_c = theme::provider_color(&p.kind, dark);
                    let pct = usage_percent(p.used_bytes, p.total_bytes);
                    let is_here = app.active_tab == NavTab::Files
                        && app.current_path.starts_with(&format!("/{}", p.id));

                    let mut info_col = column![
                        row![
                            text(&p.name)
                                .size(FS_CAPTION)
                                .color(if is_here { t.accent } else { t.text_primary })
                                .width(Length::Fill),
                            status_dot(dot_c, 6.0),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(3)
                    .width(Length::Fill);

                    if let Some(percent) = pct {
                        info_col =
                            info_col.push(charts::mini_capacity_bar(percent / 100.0, prov_c, dark));
                    }

                    storage_section = storage_section.push(
                        button(
                            row![
                                icons::icon(icons::icon_for_provider(&p.kind), 14.0, prov_c),
                                info_col,
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(theme::btn_nav(dark, is_here))
                        .on_press(Message::NavigateTo(format!("/{}", p.id))),
                    );
                }
            }
        }
    }

    // Bottom quick controls
    let bottom: Element<'_, Message> = if collapsed {
        column![
            icon_btn(
                Icon::SidebarToggle,
                "Expand Sidebar (Ctrl+B)",
                dark,
                false,
                Some(Message::ToggleSidebar),
            ),
            icon_btn(
                if dark { Icon::Sun } else { Icon::Moon },
                "Toggle Theme",
                dark,
                false,
                Some(Message::CycleTheme),
            ),
        ]
        .spacing(4)
        .align_x(Alignment::Center)
        .into()
    } else {
        row![
            button(
                row![
                    icons::icon(
                        if dark { Icon::Sun } else { Icon::Moon },
                        ICON_SM,
                        t.text_secondary
                    ),
                    text(if dark { "Light Mode" } else { "Dark Mode" })
                        .size(FS_CAPTION)
                        .color(t.text_secondary),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(theme::btn_ghost(dark, false))
            .on_press(Message::CycleTheme),
            icon_btn(
                Icon::Refresh,
                "Refresh All (Ctrl+R)",
                dark,
                false,
                Some(Message::RefreshAll),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    };

    let mut favorites_section = column![].spacing(2);
    if !collapsed && !app.favorites.is_empty() {
        favorites_section = favorites_section
            .push(container(text("FAVORITES").size(FS_MICRO).color(t.text_muted)).padding([8, 10]));
        for fav in &app.favorites {
            let label = fav
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or("All Files")
                .to_owned();
            let active = app.active_tab == NavTab::Files && app.current_path == *fav;
            favorites_section = favorites_section.push(
                button(
                    row![
                        icons::icon(Icon::Sparkles, 13.0, t.accent),
                        text(label)
                            .size(FS_CAPTION)
                            .color(if active { t.accent } else { t.text_primary })
                            .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([5, 10])
                .style(theme::btn_nav(dark, active))
                .on_press(Message::NavigateTo(fav.clone())),
            );
        }
    }

    let inner = column![
        brand_header,
        h_divider(dark),
        components::slim_scroll(
            column![nav_col, favorites_section, h_divider(dark), storage_section]
                .spacing(SP_SM)
                .padding([10, 8]),
            dark,
        )
        .height(Length::Fill),
        h_divider(dark),
        container(bottom).padding([8, 8]).width(Length::Fill),
    ]
    .width(width)
    .height(Length::Fill);

    container(inner)
        .height(Length::Fill)
        .style(theme::flat_surface(t.sidebar_bg, Color::TRANSPARENT, 0.0))
        .into()
}

fn nav_button<'a>(
    app: &'a DriveQuiltApp,
    tab: NavTab,
    ic: Icon,
    label: &'static str,
    badge_count: Option<usize>,
    collapsed: bool,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let active = app.active_tab == tab;
    let fg = if active { t.accent } else { t.text_secondary };

    if collapsed {
        let b = button(icons::icon(ic, ICON_MD, fg))
            .width(Length::Fill)
            .padding([9, 0])
            .style(theme::btn_nav(dark, active))
            .on_press(Message::SwitchTab(tab));
        return with_tooltip(
            container(b).width(Length::Fill).align_x(Alignment::Center),
            label,
            tooltip::Position::Right,
            dark,
        );
    }

    let mut r = row![
        icons::icon(ic, 15.0, fg),
        text(label)
            .size(FS_SMALL)
            .color(if active {
                t.text_primary
            } else {
                t.text_secondary
            })
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(n) = badge_count {
        r = r.push(badge(format!("{n}"), t.accent, t.accent_soft));
    }

    button(r)
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::btn_nav(dark, active))
        .on_press(Message::SwitchTab(tab))
        .into()
}

#[allow(clippy::too_many_lines)]
fn build_topbar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    // Breadcrumb navigation (interactive in Files, clean title crumb on other screens)
    let breadcrumbs: Element<'_, Message> = if app.active_tab == NavTab::Files {
        let mut crumbs = row![
            button(
                row![
                    icons::icon(Icon::HardDrive, 13.0, t.text_secondary),
                    text("All Files").size(FS_CAPTION).color(t.text_secondary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 7])
            .style(theme::btn_ghost(dark, app.current_path == "/"))
            .on_press(Message::NavigateTo("/".to_owned())),
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let segments = path_breadcrumbs(&app.current_path);
        for (i, (label, full_path)) in segments.iter().enumerate() {
            let is_last = i + 1 == segments.len();
            crumbs = crumbs.push(icons::icon(Icon::ChevronRight, 12.0, t.text_disabled));
            crumbs = crumbs.push(
                button(text(label.clone()).size(FS_CAPTION).color(if is_last {
                    t.text_primary
                } else {
                    t.text_secondary
                }))
                .padding([4, 7])
                .style(theme::btn_ghost(dark, is_last))
                .on_press(Message::NavigateTo(full_path.clone())),
            );
        }
        crumbs.into()
    } else {
        let section_name = match app.active_tab {
            NavTab::Home if app.has_no_providers() && !app.onboarding_dismissed => "Get Started",
            NavTab::Home => "Home",
            NavTab::Files => "All Files",
            NavTab::Recent => "Recent Files",
            NavTab::Search => "Global Search",
            NavTab::Duplicates => "Verified Duplicates",
            NavTab::Transfers => "Transfers",
            NavTab::Storage => "Connected Storage",
            NavTab::Pools => "Storage Pools",
            NavTab::Sync => "Sync & Backup",
            NavTab::Vault => "Encryption Vault",
            NavTab::Analytics => "Storage Analytics",
            NavTab::Settings => "Settings",
        };
        row![
            text("DriveQuilt").size(FS_CAPTION).color(t.text_muted),
            icons::icon(Icon::ChevronRight, 12.0, t.text_disabled),
            text(section_name).size(FS_SMALL).color(t.text_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    };

    // Universal search input (single clean pill border, borderless inner input)
    let search_box = container(
        row![
            icons::icon(Icon::Search, 14.0, t.text_muted),
            text_input("Search files… (Ctrl+K)", &app.quick_search)
                .id(UNIVERSAL_SEARCH_ID)
                .size(FS_CAPTION)
                .padding([5, 2])
                .style(theme::borderless_input(dark))
                .on_input(Message::QuickSearchInput)
                .on_submit(Message::QuickSearchSubmit),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(268)
    .padding([2, 10])
    .style(theme::flat_surface(t.input_bg, t.border_default, R_MD));

    // Contextual view control shortcut when in Files
    let view_ctrl: Element<'_, Message> = if app.active_tab == NavTab::Files {
        icon_btn(
            if app.explorer_view_mode == ExplorerViewMode::List {
                Icon::GridView
            } else {
                Icon::ListView
            },
            "Switch List / Grid",
            dark,
            false,
            Some(Message::SetExplorerViewMode(
                if app.explorer_view_mode == ExplorerViewMode::List {
                    ExplorerViewMode::Grid
                } else {
                    ExplorerViewMode::List
                },
            )),
        )
    } else {
        space().width(0).into()
    };

    // Notifications bell with unread badge
    let unread = app.unread_notifications();
    let bell_btn: Element<'_, Message> = if unread > 0 {
        row![
            icon_btn(
                Icon::Bell,
                "Notifications",
                dark,
                app.notifications_open,
                Some(Message::ToggleNotifications),
            ),
            badge(format!("{unread}"), t.accent_text, t.accent),
        ]
        .spacing(2)
        .align_y(Alignment::Center)
        .into()
    } else {
        icon_btn(
            Icon::Bell,
            "Notifications",
            dark,
            app.notifications_open,
            Some(Message::ToggleNotifications),
        )
    };

    let connect_btn = components::primary_btn(
        Icon::Plus,
        "Connect",
        dark,
        Some(Message::SwitchTab(NavTab::Storage)),
    );

    container(
        row![
            breadcrumbs,
            space().width(Length::Fill),
            search_box,
            view_ctrl,
            bell_btn,
            connect_btn,
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
    )
    .height(TOPBAR_HEIGHT)
    .width(Length::Fill)
    .padding(Padding::from([0, 18]))
    .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0))
    .into()
}

fn build_statusbar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let (dot_color, label) = if app.status_is_error {
        (t.danger, "Attention")
    } else if app.busy || app.transfers_running {
        (t.warning, "Working")
    } else {
        (t.success, "Ready")
    };

    let provider_count = app.dashboard.as_ref().map_or(0, |d| d.providers.len());

    let stream_pill: Element<'_, Message> = if let Some(ref s) = app.active_stream {
        button(
            row![
                icons::icon(Icon::Play, 11.0, t.accent),
                text(format!("Streaming · Stop ({})", s.bind_addr))
                    .size(FS_MICRO)
                    .color(t.accent),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([2, 8])
        .style(theme::btn_ghost(dark, true))
        .on_press(Message::StopMediaStream)
        .into()
    } else {
        space().width(0).into()
    };

    container(
        row![
            status_dot(dot_color, 7.0),
            text(label).size(FS_MICRO).color(t.text_secondary),
            text("·").size(FS_MICRO).color(t.text_disabled),
            text(&app.status_message)
                .size(FS_MICRO)
                .color(if app.status_is_error {
                    t.danger
                } else {
                    t.text_muted
                })
                .width(Length::Fill),
            stream_pill,
            {
                let ws = crate::watcher::snapshot();
                if ws.active && ws.watched_path.is_some() {
                    text(format!("Watcher: live ({} ev)", ws.events_total))
                        .size(FS_MICRO)
                        .color(t.accent)
                } else {
                    text("Watcher: idle").size(FS_MICRO).color(t.text_disabled)
                }
            },
            text("·").size(FS_MICRO).color(t.text_disabled),
            text(format!(
                "{provider_count} provider(s) · v{}",
                env!("CARGO_PKG_VERSION")
            ))
            .size(FS_MICRO)
            .color(t.text_disabled),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .height(STATUSBAR_HEIGHT)
    .width(Length::Fill)
    .padding(Padding::from([0, 16]))
    .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0))
    .into()
}

fn build_notifications_popover(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let mut list = column![
        row![
            text("Notifications")
                .size(FS_SMALL)
                .color(t.text_primary)
                .width(Length::Fill),
            button(text("Clear").size(FS_MICRO).color(t.accent))
                .padding([2, 6])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::ClearNotifications),
        ]
        .align_y(Alignment::Center),
        h_divider(dark),
    ]
    .spacing(6);

    if app.notifications.is_empty() {
        list = list.push(
            container(
                text("No notifications yet.")
                    .size(FS_CAPTION)
                    .color(t.text_muted),
            )
            .padding([16, 8])
            .align_x(Alignment::Center)
            .width(Length::Fill),
        );
    } else {
        for n in app.notifications.iter().take(10) {
            let (ic, fg) = severity_style(n.severity, dark);
            list = list.push(
                row![
                    icons::icon(ic, 14.0, fg),
                    column![
                        text(&n.message).size(FS_CAPTION).color(t.text_primary),
                        text(format_relative_ms(Some(n.timestamp_ms), now_ms))
                            .size(FS_MICRO)
                            .color(t.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Start),
            );
        }
    }

    let panel = container(components::slim_scroll(list, dark))
        .width(340)
        .max_height(340)
        .padding(12)
        .style(theme::elevated_style(dark, R_LG));

    stack![
        mouse_area(
            container(space().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::ToggleNotifications),
        container(panel)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::new(0.0).top(TOPBAR_HEIGHT + 4.0).right(18.0))
            .align_x(Alignment::End)
            .align_y(iced::alignment::Vertical::Top),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn build_toast_stack(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut stack_col = column![].spacing(SP_SM).align_x(Alignment::End);
    for toast in &app.toasts {
        let (ic, fg) = severity_style(toast.severity, dark);
        let id = toast.id;
        let card = container(
            row![
                icons::icon(ic, 15.0, fg),
                text(&toast.message)
                    .size(FS_CAPTION)
                    .color(t.text_primary)
                    .width(Length::Fill),
                button(icons::icon(Icon::Close, 12.0, t.text_muted))
                    .padding(3)
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::DismissToast(id)),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .width(360)
        .padding([10, 12])
        .style(theme::elevated_style(dark, R_LG));
        stack_col = stack_col.push(card);
    }

    container(stack_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(
            Padding::new(0.0)
                .bottom(STATUSBAR_HEIGHT + 12.0)
                .right(18.0),
        )
        .align_x(Alignment::End)
        .align_y(iced::alignment::Vertical::Bottom)
        .into()
}

fn build_confirm_modal(dialog: &ConfirmDialog, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    if let ConfirmDialog::DeleteEntries(entries) = dialog {
        let body = if entries.len() == 1 {
            format!(
                "Delete '{}'? Choose Move to Recycle Bin (recoverable on Windows local drives) or Delete Permanently.",
                entries[0].virtual_path
            )
        } else {
            format!(
                "Delete {} selected items? Choose Move to Recycle Bin (recoverable on Windows local drives) or Delete Permanently.",
                entries.len()
            )
        };
        let content = column![
            components::modal_header(
                Icon::AlertTriangle,
                "Confirm Deletion",
                "Recoverable Recycle Bin or parallel permanent delete",
                Message::CancelConfirm,
                dark,
            ),
            h_divider(dark),
            text(body).size(FS_BODY).color(t.text_secondary),
            row![
                space().width(Length::Fill),
                components::secondary_btn(
                    Icon::Close,
                    "Cancel",
                    dark,
                    Some(Message::CancelConfirm)
                ),
                components::secondary_btn(
                    Icon::Trash,
                    "Move to Recycle Bin",
                    dark,
                    Some(Message::ExecuteDeleteRecycle),
                ),
                components::danger_btn(
                    Icon::Trash,
                    "Delete Permanently",
                    dark,
                    true,
                    Some(Message::ExecuteConfirm),
                ),
            ]
            .spacing(SP_SM),
        ]
        .spacing(SP_MD);
        return components::modal_overlay(content.into(), 560.0, Message::CancelConfirm, dark);
    }

    let (title, subtitle, body, confirm_label) = match dialog {
        ConfirmDialog::DeleteEntries(_) => unreachable!(),
        ConfirmDialog::RemoveProvider { id, name } => (
            "Disconnect Storage Account",
            "Non-destructive account removal",
            format!(
                "Disconnect '{name}' ({id}) from DriveQuilt and remove any stored local credentials from your OS keyring? Your actual files on disk or in the cloud will remain untouched."
            ),
            "Disconnect Account",
        ),
        ConfirmDialog::RemoveRedundantCopy {
            path, size_bytes, ..
        } => (
            "Remove Redundant Copy",
            "Live verification runs before deletion",
            format!(
                "Remove '{path}' ({})? DriveQuilt will re-verify both this file's BLAKE3 hash and at least one online retained copy before deleting anything. Protected backups and the final verified copy are never removed.",
                crate::format::format_bytes(*size_bytes)
            ),
            "Verify & Remove",
        ),
    };

    let content = column![
        components::modal_header(
            Icon::AlertTriangle,
            title,
            subtitle,
            Message::CancelConfirm,
            dark,
        ),
        h_divider(dark),
        text(body).size(FS_BODY).color(t.text_secondary),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CancelConfirm)),
            components::danger_btn(
                Icon::Trash,
                confirm_label,
                dark,
                true,
                Some(Message::ExecuteConfirm),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(content.into(), 460.0, Message::CancelConfirm, dark)
}

fn build_upload_duplicate_modal(
    warning: &crate::state::PendingUploadWarning,
    dark: bool,
) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut locations = column![].spacing(4);
    for copy in warning
        .check
        .at_destination
        .iter()
        .chain(warning.check.elsewhere.iter())
        .take(6)
    {
        let scope = if warning
            .check
            .at_destination
            .iter()
            .any(|d| d.entry_id == copy.entry_id)
        {
            "Same storage"
        } else {
            "Other storage"
        };
        locations = locations.push(
            row![
                text(format!("/{}{}", copy.account_label, copy.logical_path))
                    .size(FS_SMALL)
                    .color(t.text_primary)
                    .width(Length::Fill),
                badge(
                    scope,
                    if scope == "Same storage" {
                        t.warning
                    } else {
                        t.info
                    },
                    if scope == "Same storage" {
                        t.warning_soft
                    } else {
                        t.info_soft
                    },
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        );
    }
    let content = column![
        components::modal_header(
            Icon::Copy,
            "Verified Duplicate Found",
            "An identical file already exists in your index",
            Message::CancelPendingUpload,
            dark,
        ),
        h_divider(dark),
        text(format!(
            "'{}' ({}) matches verified BLAKE3 content already stored at:",
            warning.dst_virtual_path,
            crate::format::format_bytes(warning.check.size_bytes),
        ))
        .size(FS_BODY)
        .color(t.text_secondary),
        locations,
        row![
            space().width(Length::Fill),
            components::secondary_btn(
                Icon::Close,
                "Skip Upload",
                dark,
                Some(Message::CancelPendingUpload),
            ),
            components::primary_btn(
                Icon::Upload,
                "Upload Anyway",
                dark,
                Some(Message::ConfirmUploadAnyway),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(content.into(), 520.0, Message::CancelPendingUpload, dark)
}

fn severity_style(severity: NoticeSeverity, dark: bool) -> (Icon, Color) {
    let t = theme::tokens(dark);
    match severity {
        NoticeSeverity::Info => (Icon::Info, t.info),
        NoticeSeverity::Success => (Icon::CheckCircle, t.success),
        NoticeSeverity::Warning => (Icon::AlertTriangle, t.warning),
        NoticeSeverity::Error => (Icon::AlertCircle, t.danger),
    }
}
mod copies;
