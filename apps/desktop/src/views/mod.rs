//! Root native desktop application shell for `DriveQuilt`.
//!
//! Assembles the unified top tab strip, navigation/address bar with interactive
//! breadcrumbs, collapsible logical sidebar (Home, Favorites, Local drives,
//! Removable drives, Cloud accounts, Storage pools, Network, Recycle Bin,
//! Advanced tools, Settings), active content view, compact status bar, and
//! clean flat-bordered overlays.

mod analytics;
pub(crate) mod archive_browser;
pub(crate) mod bulk_rename;
mod copies;
#[allow(dead_code)]
mod dashboard;
pub(crate) mod downloads;
mod duplicates;
mod explorer;
mod home;
#[allow(dead_code)]
mod onboarding;
mod pools;
mod protection;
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
use crate::components::{
    self, badge, h_divider, icon_btn, kv_row, status_dot, v_divider, with_tooltip,
};
use crate::format::{
    format_bytes, format_epoch_ms, format_opt_bytes, format_relative_ms, now_epoch_ms,
    usage_percent,
};
use crate::icons::{self, Icon};
use crate::local_devices::{explorer_breadcrumbs, explorer_tab_label, is_os_path};
use crate::state::{
    ConfirmDialog, DriveQuiltApp, Message, NavTab, NoticeSeverity, SidebarGroup,
    UNIVERSAL_SEARCH_ID,
};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, ICON_MD, R_LG, R_PILL, SIDEBAR_COLLAPSED_WIDTH,
    SIDEBAR_WIDTH, SP_MD, SP_SM, STATUSBAR_HEIGHT, TABBAR_HEIGHT, TOPBAR_HEIGHT,
};

/// Renders the entire `DriveQuilt` native desktop window.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp) -> Element<'_, Message> {
    theme::set_active_mode(app.theme_mode);
    let dark = app.is_dark();
    let t = theme::tokens(dark);

    let tabbar = build_tabbar(app, dark);
    let navbar = build_navbar(app, dark);
    let sidebar = build_sidebar(app, dark);

    let content: Element<'_, Message> = match app.active_tab {
        NavTab::Home => home::view(app, dark),
        NavTab::Files => explorer::view(app, dark),
        NavTab::Recent => recent::view(app, dark),
        NavTab::Search => search::view(app, dark),
        NavTab::Duplicates => duplicates::view(app, dark),
        NavTab::Transfers => transfers::view(app, dark),
        NavTab::Storage => storage::view(app, dark),
        NavTab::Pools => pools::view(app, dark),
        NavTab::Sync => sync::view(app, dark),
        NavTab::Protection => protection::view(app, dark),
        NavTab::Vault => vault::view(app, dark),
        NavTab::Analytics => analytics::view(app, dark),
        NavTab::Downloads => downloads::view(app, dark),
        NavTab::RecycleBin => recycle_bin::view(app, dark),
        NavTab::Settings => settings::view(app, dark),
    };

    let statusbar = build_statusbar(app, dark);

    let body_row = row![
        sidebar,
        v_divider(dark),
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::flat_surface(t.window_bg, Color::TRANSPARENT, 0.0)),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let base: Element<'_, Message> = column![
        tabbar,
        h_divider(dark),
        navbar,
        h_divider(dark),
        body_row,
        h_divider(dark),
        statusbar,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    // Compose floating overlays in clean z-order (zero blur shadows).
    let mut layers = vec![base];

    if let Some(entry) = &app.context_menu_entry {
        let can_modify = app.current_path != "/" && !app.explorer_offline;
        let selected_entries: Vec<crate::backend::ExplorerEntry> = app
            .explorer_entries
            .iter()
            .filter(|e| app.selected_paths.contains(&e.virtual_path))
            .cloned()
            .collect();
        let archive_targets = if selected_entries.is_empty() {
            vec![entry.clone()]
        } else {
            selected_entries
        };
        layers.push(explorer::context_menu_overlay(
            entry,
            &archive_targets,
            can_modify,
            dark,
        ));
    }

    if app.notifications_open {
        layers.push(build_notifications_popover(app, dark));
    }

    if !app.toasts.is_empty() {
        layers.push(build_toast_stack(app, dark));
    }

    if let Some(entry) = &app.properties_entry {
        layers.push(build_properties_modal(
            entry,
            app.properties_security.as_ref(),
            dark,
        ));
    }

    if let Some(kind) = app.connect_modal {
        layers.push(storage::connect_modal_overlay(app, kind, dark));
    }

    if let Some(ref pid) = app.rclone_reconnect_target {
        layers.push(storage::rclone_reconnect_overlay(app, pid, dark));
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

    if app.schedule_modal_pair.is_some() {
        layers.push(sync::schedule_modal_overlay(app, dark));
    }

    if app.restore_modal_snapshot.is_some() {
        layers.push(sync::restore_modal_overlay(app, dark));
    }

    if app.bulk_rename.open {
        layers.push(bulk_rename::modal_overlay(app, dark));
    }

    if app.archive_browser.open {
        layers.push(archive_browser::modal_overlay(app, dark));
    }

    if let Some(warning) = &app.duplicates.pending_upload_warning {
        layers.push(build_upload_duplicate_modal(warning, dark));
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Integrated top tab strip uniting `DriveQuilt` brand, active explorer tabs, and `+` new tab.
#[allow(clippy::too_many_lines)]
fn build_tabbar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let brand = container(
        row![
            icons::brand_logo(20.0, dark),
            text("DriveQuilt").size(FS_CAPTION).color(t.text_primary),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([0, 10]);

    let mut tabs_row = row![
        icon_btn(
            Icon::SidebarToggle,
            "Toggle Sidebar (Ctrl+B)",
            dark,
            false,
            Some(Message::ToggleSidebar),
        ),
        brand,
        v_divider(dark),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    // Always-available compact Home tab pill
    let home_active = app.active_tab == NavTab::Home;
    tabs_row = tabs_row.push(
        button(
            row![
                icons::icon(
                    Icon::Home,
                    13.0,
                    if home_active { t.accent } else { t.text_muted }
                ),
                text("Home").size(FS_CAPTION),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([5, 10])
        .style(theme::btn_tab(dark, home_active))
        .on_press(Message::SwitchTab(NavTab::Home)),
    );

    // Open Explorer tabs
    let multi = app.explorer_tabs.len() > 1;
    for (i, tab) in app.explorer_tabs.iter().enumerate() {
        let is_active = app.active_tab == NavTab::Files && i == app.active_explorer_tab;
        let label = explorer_tab_label(&tab.path);
        let tab_ic = if is_os_path(&tab.path) {
            Icon::FolderFilled
        } else if tab.path == "/" {
            Icon::HardDrive
        } else {
            Icon::Folder
        };
        let ic_color = if is_os_path(&tab.path) {
            components::file_icon_color(&label, true, "dir", dark)
        } else if is_active {
            t.accent
        } else {
            t.text_muted
        };

        let mut inner = row![
            icons::icon(tab_ic, 13.0, ic_color),
            text(label)
                .size(FS_CAPTION)
                .wrapping(text::Wrapping::None)
                .color(if is_active {
                    t.text_primary
                } else {
                    t.text_secondary
                }),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if multi {
            inner = inner.push(
                button(icons::icon(Icon::Close, 10.0, t.text_muted))
                    .padding([1, 2])
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::CloseExplorerTab(i)),
            );
        }

        let tab_btn = button(inner)
            .padding([4, 9])
            .style(theme::btn_tab(dark, is_active))
            .on_press(if app.active_tab == NavTab::Files {
                Message::SwitchExplorerTab(i)
            } else {
                Message::SwitchTab(NavTab::Files)
            });

        tabs_row = tabs_row.push(tab_btn);
    }

    tabs_row = tabs_row.push(icon_btn(
        Icon::Plus,
        "New Tab (Ctrl+T)",
        dark,
        false,
        Some(Message::NewExplorerTab),
    ));

    // When user is inside a tool screen (Analytics, Settings, Transfers, etc.), show a subtle tab badge
    if !matches!(app.active_tab, NavTab::Home | NavTab::Files) {
        tabs_row = tabs_row.push(space().width(6));
        tabs_row = tabs_row.push(badge(
            nav_tab_title(app.active_tab),
            t.accent,
            t.accent_soft,
        ));
    }

    tabs_row = tabs_row.push(space().width(Length::Fill));

    // Quick active-transfer indicator pill right inside tab strip
    let active_xfer = app.active_transfer_count();
    if active_xfer > 0 {
        tabs_row = tabs_row.push(
            button(
                row![
                    icons::icon(Icon::Transfer, 12.0, t.accent),
                    text(format!("{active_xfer} active"))
                        .size(FS_MICRO)
                        .color(t.accent),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 8])
            .style(theme::btn_ghost(dark, true))
            .on_press(Message::SwitchTab(NavTab::Transfers)),
        );
    }

    container(tabs_row)
        .height(TABBAR_HEIGHT)
        .width(Length::Fill)
        .padding(Padding::from([0, 8]))
        .style(theme::flat_surface(t.sidebar_bg, Color::TRANSPARENT, 0.0))
        .into()
}

/// Unified Navigation & Address Bar (`← → ↑ ↻`, interactive breadcrumb / editable path, search).
#[allow(clippy::too_many_lines)]
fn build_navbar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let in_files = app.active_tab == NavTab::Files;

    let nav_arrows = row![
        icon_btn(
            Icon::ArrowLeft,
            "Back (Alt+Left)",
            dark,
            false,
            (in_files && !app.nav_back.is_empty()).then_some(Message::NavigateBack),
        ),
        icon_btn(
            Icon::ArrowRight,
            "Forward (Alt+Right)",
            dark,
            false,
            (in_files && !app.nav_forward.is_empty()).then_some(Message::NavigateForward),
        ),
        icon_btn(
            Icon::ArrowUp,
            "Up (Alt+Up)",
            dark,
            false,
            (in_files && app.current_path != "/").then_some(Message::NavigateUp),
        ),
        icon_btn(
            Icon::Refresh,
            "Refresh (F5 / Ctrl+R)",
            dark,
            false,
            Some(Message::RefreshAll),
        ),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    // Interactive Breadcrumb Address Bar OR raw editable path input
    let address_bar: Element<'_, Message> = if app.address_edit_open && in_files {
        container(
            row![
                icons::icon(Icon::FolderOpen, 13.0, t.accent),
                text_input(
                    "Type a path (e.g. C:\\Users or /gdrive) and press Enter…",
                    &app.address_input
                )
                .size(FS_CAPTION)
                .padding([4, 4])
                .style(theme::borderless_input(dark))
                .on_input(Message::AddressInput)
                .on_submit(Message::AddressSubmit),
                icon_btn(Icon::Check, "Go", dark, false, Some(Message::AddressSubmit),),
                icon_btn(
                    Icon::Close,
                    "Cancel",
                    dark,
                    false,
                    Some(Message::ToggleAddressEdit),
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([1, 12])
        .style(theme::flat_surface(t.input_bg, t.focus_ring, R_PILL))
        .into()
    } else if in_files {
        let mut crumbs = row![
            button(icons::icon(
                Icon::HardDrive,
                13.0,
                if app.current_path == "/" {
                    t.accent
                } else {
                    t.text_muted
                }
            ))
            .padding([3, 5])
            .style(theme::btn_ghost(dark, app.current_path == "/"))
            .on_press(Message::NavigateTo("/".to_owned())),
        ]
        .spacing(1)
        .align_y(Alignment::Center);

        let segments = explorer_breadcrumbs(&app.current_path);
        if segments.is_empty() {
            crumbs = crumbs.push(icons::icon(Icon::ChevronRight, 11.0, t.text_disabled));
            crumbs = crumbs.push(text("All Storage").size(FS_CAPTION).color(t.text_primary));
        } else {
            for (i, (label, full_path)) in segments.iter().enumerate() {
                let is_last = i + 1 == segments.len();
                crumbs = crumbs.push(icons::icon(Icon::ChevronRight, 11.0, t.text_disabled));
                crumbs = crumbs.push(
                    button(
                        text(label.clone())
                            .size(FS_CAPTION)
                            .wrapping(text::Wrapping::None)
                            .color(if is_last {
                                t.text_primary
                            } else {
                                t.text_secondary
                            }),
                    )
                    .padding([3, 6])
                    .style(theme::btn_ghost(dark, is_last))
                    .on_press(Message::NavigateTo(full_path.clone())),
                );
            }
        }

        crumbs = crumbs.push(space().width(Length::Fill));
        crumbs = crumbs.push(icon_btn(
            Icon::Edit,
            "Edit path (Ctrl+L)",
            dark,
            false,
            Some(Message::ToggleAddressEdit),
        ));

        container(crumbs)
            .width(Length::Fill)
            .padding([1, 12])
            .style(theme::flat_surface(t.input_bg, t.border_default, R_PILL))
            .into()
    } else {
        let title = nav_tab_title(app.active_tab);
        container(
            row![
                icons::icon(Icon::Home, 13.0, t.text_muted),
                icons::icon(Icon::ChevronRight, 11.0, t.text_disabled),
                text(title).size(FS_CAPTION).color(t.text_primary),
                space().width(Length::Fill),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 12])
        .style(theme::flat_surface(t.input_bg, t.border_default, R_PILL))
        .into()
    };

    // Contextual Search Box (filters current folder live inside Explorer; global search on Enter / button)
    let search_placeholder = if in_files && app.current_path != "/" {
        format!("Filter {}… (Ctrl+F)", explorer_tab_label(&app.current_path))
    } else {
        "Search everywhere… (Ctrl+K)".to_owned()
    };
    let search_box = container(
        row![
            icons::icon(Icon::Search, 13.0, t.text_muted),
            text_input(&search_placeholder, &app.quick_search)
                .id(UNIVERSAL_SEARCH_ID)
                .size(FS_CAPTION)
                .padding([4, 2])
                .style(theme::borderless_input(dark))
                .on_input(Message::QuickSearchInput)
                .on_submit(Message::QuickSearchSubmit),
            if in_files && !app.quick_search.is_empty() {
                icon_btn(
                    Icon::Close,
                    "Clear filter",
                    dark,
                    false,
                    Some(Message::QuickSearchInput(String::new())),
                )
            } else {
                space().width(0).into()
            },
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(248)
    .padding([1, 12])
    .style(theme::flat_surface(t.input_bg, t.border_default, R_PILL));

    let unread = app.unread_notifications();
    let bell: Element<'_, Message> = if unread > 0 {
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

    let theme_btn = icon_btn(
        if dark { Icon::Sun } else { Icon::Moon },
        match app.theme_mode {
            theme::ThemeMode::AmoledBlack => "Theme: AMOLED Black (click for Liquid Glass)",
            theme::ThemeMode::LiquidGlass => "Theme: Liquid Glass (click for Frozen Glass)",
            theme::ThemeMode::FrozenGlass => "Theme: Frozen Glass (click for White)",
            theme::ThemeMode::White => "Theme: White (click for AMOLED Black)",
        },
        dark,
        false,
        Some(Message::CycleTheme),
    );

    container(
        row![nav_arrows, address_bar, search_box, bell, theme_btn]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
    )
    .height(TOPBAR_HEIGHT)
    .width(Length::Fill)
    .padding(Padding::from([0, 10]))
    .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0))
    .into()
}

/// Compact Explorer-first sidebar: Home, Favorites 3×2 grid, This PC / Local & Removable drives,
/// optional Cloud storage & Pools, Network (when present), Recycle Bin, and Settings.
/// Advanced storage tools live in Settings → Storage Tools to keep ordinary browsing uncluttered.
#[allow(clippy::too_many_lines)]
fn build_sidebar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let collapsed = app.sidebar_collapsed;
    let width =
        SIDEBAR_COLLAPSED_WIDTH + (SIDEBAR_WIDTH - SIDEBAR_COLLAPSED_WIDTH) * app.sidebar_anim;

    if collapsed {
        let icons_col = column![
            collapsed_nav_btn(app, NavTab::Home, Icon::Home, "Home", dark),
            collapsed_nav_btn(app, NavTab::Files, Icon::FolderFilled, "Files", dark),
            collapsed_nav_btn(app, NavTab::Search, Icon::Search, "Global Search", dark),
            collapsed_nav_btn(app, NavTab::Storage, Icon::Cloud, "Cloud Storage", dark),
            collapsed_nav_btn(app, NavTab::Transfers, Icon::Transfer, "Transfers", dark),
        ]
        .spacing(4)
        .align_x(Alignment::Center);

        let bottom = collapsed_nav_btn(app, NavTab::Settings, Icon::Settings, "Settings", dark);

        return container(
            column![
                components::slim_scroll(icons_col.padding([8, 4]), dark).height(Length::Fill),
                h_divider(dark),
                container(bottom).padding([6, 4]).width(Length::Fill),
            ]
            .width(width)
            .height(Length::Fill),
        )
        .height(Length::Fill)
        .style(theme::flat_surface(t.sidebar_bg, Color::TRANSPARENT, 0.0))
        .into();
    }

    let mut sections = column![].spacing(4);

    // Home
    sections = sections.push(sidebar_nav_item(
        "Home",
        Icon::Home,
        app.active_tab == NavTab::Home,
        None,
        t.accent,
        dark,
        Message::SwitchTab(NavTab::Home),
    ));

    // Favorites: sleek 3×2 Quick Access icon tile grid + pinned folders underneath
    sections = sections.push(sidebar_group_header(
        "Favorites",
        app.sb_favorites_open,
        SidebarGroup::Favorites,
        None,
        dark,
    ));
    if app.sb_favorites_open {
        let qf_list = &app.local_devices.quick_access;
        if !qf_list.is_empty() {
            let mut tile_grid = column![].spacing(4);
            for chunk in qf_list.chunks(3) {
                let mut r = row![].spacing(4);
                for qf in chunk {
                    let active = app.active_tab == NavTab::Files && app.current_path == qf.path;
                    let (ic, ic_color) = match qf.kind {
                        crate::local_devices::QuickFolderKind::Desktop => {
                            (Icon::Desktop, Color::from_rgb(0.376, 0.647, 0.980))
                        }
                        crate::local_devices::QuickFolderKind::Downloads => {
                            (Icon::Downloads, Color::from_rgb(0.165, 0.788, 0.569))
                        }
                        crate::local_devices::QuickFolderKind::Documents => {
                            (Icon::FileText, Color::from_rgb(0.898, 0.706, 0.302))
                        }
                        crate::local_devices::QuickFolderKind::Pictures => {
                            (Icon::FileImage, Color::from_rgb(0.753, 0.518, 0.988))
                        }
                        crate::local_devices::QuickFolderKind::Music => {
                            (Icon::Music, Color::from_rgb(0.949, 0.663, 0.212))
                        }
                        crate::local_devices::QuickFolderKind::Videos => {
                            (Icon::Videos, Color::from_rgb(0.957, 0.427, 0.427))
                        }
                    };
                    let tile = button(
                        column![
                            icons::icon(ic, 16.0, if active { t.accent } else { ic_color }),
                            text(qf.label)
                                .size(FS_MICRO)
                                .color(if active {
                                    t.text_primary
                                } else {
                                    t.text_secondary
                                })
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(3)
                        .align_x(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([6, 2])
                    .style(theme::btn_nav(dark, active))
                    .on_press(Message::NavigateTo(qf.path.clone()));
                    r = r.push(tile);
                }
                for _ in 0..(3 - chunk.len()) {
                    r = r.push(space().width(Length::Fill));
                }
                tile_grid = tile_grid.push(r);
            }
            sections = sections.push(container(tile_grid).padding([2, 2]));
        }
        for fav in &app.favorites {
            let label = explorer_tab_label(fav);
            let active = app.active_tab == NavTab::Files && app.current_path == *fav;
            sections = sections.push(sidebar_nav_item(
                label,
                Icon::Pin,
                active,
                None,
                t.accent,
                dark,
                Message::NavigateTo(fav.clone()),
            ));
        }
    }

    // This PC (user home folder + auto-discovered Local drives + Removable drives)
    sections = sections.push(sidebar_group_header(
        "This PC",
        app.sb_local_open,
        SidebarGroup::LocalDrives,
        None,
        dark,
    ));
    if app.sb_local_open {
        if let Some(home_dir) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        {
            let home_str = std::path::PathBuf::from(home_dir)
                .to_string_lossy()
                .into_owned();
            let home_label = home_str
                .trim_end_matches(['\\', '/'])
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("Home folder")
                .to_owned();
            let active = app.active_tab == NavTab::Files && app.current_path == home_str;
            sections = sections.push(sidebar_nav_item(
                home_label,
                Icon::FolderFilled,
                active,
                None,
                components::file_icon_color("folder", true, "dir", dark),
                dark,
                Message::NavigateTo(home_str),
            ));
        }
        for vol in &app.local_devices.local_drives {
            sections = sections.push(sidebar_volume_item(app, vol, Icon::HardDrive, dark));
        }
        for vol in &app.local_devices.removable_drives {
            sections = sections.push(sidebar_volume_item(app, vol, Icon::Usb, dark));
        }
    }

    // Cloud storage & pools (optional unified hub; compact + Add storage action)
    let add_cloud = button(icons::icon(Icon::Plus, 12.0, t.text_muted))
        .padding(2)
        .style(theme::btn_ghost(dark, false))
        .on_press(Message::SwitchTab(NavTab::Storage));
    sections = sections.push(sidebar_group_header(
        "Cloud storage",
        app.sb_cloud_open,
        SidebarGroup::CloudAccounts,
        Some(add_cloud.into()),
        dark,
    ));
    if app.sb_cloud_open {
        let mut any_cloud = false;
        if let Some(snap) = &app.dashboard {
            for p in &snap.providers {
                any_cloud = true;
                let dot_c = if p.is_online { t.success } else { t.warning };
                let prov_c = theme::provider_color(&p.kind, dark);
                let pct = usage_percent(p.used_bytes, p.total_bytes);
                let active = app.active_tab == NavTab::Files
                    && app.current_path.starts_with(&format!("/{}", p.id));

                let mut info = column![
                    row![
                        text(&p.name)
                            .size(FS_CAPTION)
                            .wrapping(text::Wrapping::None)
                            .color(if active { t.accent } else { t.text_primary })
                            .width(Length::Fill),
                        status_dot(dot_c, 5.0),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                ]
                .spacing(2)
                .width(Length::Fill);

                if let Some(percent) = pct {
                    info = info.push(charts::mini_capacity_bar(percent / 100.0, prov_c, dark));
                }

                sections = sections.push(
                    button(
                        row![
                            icons::icon(icons::icon_for_provider(&p.kind), 14.0, prov_c),
                            info,
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([4, 10])
                    .style(theme::btn_nav(dark, active))
                    .on_press(Message::NavigateTo(format!("/{}", p.id))),
                );
            }
        }
        if !app.pools.is_empty() {
            any_cloud = true;
            sections = sections.push(sidebar_nav_item(
                "Storage pools",
                Icon::Layers,
                app.active_tab == NavTab::Pools,
                Some(app.pools.len()),
                t.accent,
                dark,
                Message::SwitchTab(NavTab::Pools),
            ));
        }
        if any_cloud {
            sections = sections.push(
                button(
                    row![
                        icons::icon(Icon::Plus, 12.0, t.text_muted),
                        text("Add a cloud drive").size(FS_MICRO).color(t.text_muted),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([4, 10])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::SwitchTab(NavTab::Storage)),
            );
        } else {
            sections = sections.push(
                button(
                    row![
                        icons::icon(Icon::Plus, 13.0, t.accent),
                        text("Add a cloud drive")
                            .size(FS_CAPTION)
                            .color(t.text_secondary),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([5, 10])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::SwitchTab(NavTab::Storage)),
            );
        }
        // Discovered WSL distros (\\wsl.localhost\<distro>) — zero-setup native browsing
        for distro in &app.local_devices.wsl_distros {
            let wsl_path = format!(r"\\wsl.localhost\{distro}");
            let active =
                app.active_tab == NavTab::Files && app.current_path.eq_ignore_ascii_case(&wsl_path);
            sections = sections.push(sidebar_nav_item(
                format!("WSL: {distro}"),
                Icon::HardDrive,
                active,
                None,
                t.warning,
                dark,
                Message::NavigateTo(wsl_path),
            ));
        }
        // Optional user-configured rclone remotes (HyperDrive-compatible discovery)
        for remote in &app.local_devices.rclone_remotes {
            sections = sections.push(sidebar_nav_item(
                format!("Remote: {remote}"),
                Icon::Cloud,
                false,
                None,
                t.info,
                dark,
                Message::SwitchTab(NavTab::Storage),
            ));
        }
    }

    // Network (automatically hidden when no network drives are attached)
    if !app.local_devices.network_drives.is_empty() {
        sections = sections.push(sidebar_group_header(
            "Network",
            app.sb_network_open,
            SidebarGroup::Network,
            None,
            dark,
        ));
        if app.sb_network_open {
            for vol in &app.local_devices.network_drives {
                sections = sections.push(sidebar_volume_item(app, vol, Icon::Network, dark));
            }
        }
    }

    // Dedicated DriveQuilt Protection dashboard (immutable versioned backups & recovery)
    sections = sections.push(sidebar_nav_item(
        "Protection",
        Icon::Shield,
        app.active_tab == NavTab::Protection,
        None,
        t.success,
        dark,
        Message::SwitchTab(NavTab::Protection),
    ));

    // QuiltFetch (built-in multi-connection download manager, DriveQuilt's hyperdownload)
    sections = sections.push(sidebar_nav_item(
        "QuiltFetch",
        Icon::Download,
        app.active_tab == NavTab::Downloads,
        None,
        t.accent,
        dark,
        Message::SwitchTab(NavTab::Downloads),
    ));

    // Full-page Recycle Bin
    sections = sections.push(sidebar_nav_item(
        "Recycle Bin",
        Icon::Trash,
        app.active_tab == NavTab::RecycleBin,
        None,
        t.text_secondary,
        dark,
        Message::OpenRecycleBin,
    ));

    // Bottom pinned bar: Settings + subtle quick add & theme icon
    let bottom_row = row![
        button(
            row![
                icons::icon(
                    Icon::Settings,
                    14.0,
                    if app.active_tab == NavTab::Settings {
                        t.accent
                    } else {
                        t.text_secondary
                    }
                ),
                text("Settings")
                    .size(FS_CAPTION)
                    .color(if app.active_tab == NavTab::Settings {
                        t.text_primary
                    } else {
                        t.text_secondary
                    })
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([5, 10])
        .style(theme::btn_nav(dark, app.active_tab == NavTab::Settings))
        .on_press(Message::SwitchTab(NavTab::Settings)),
        icon_btn(
            Icon::Plus,
            "Add Storage",
            dark,
            false,
            Some(Message::SwitchTab(NavTab::Storage)),
        ),
        icon_btn(
            Icon::Transfer,
            "Transfers",
            dark,
            app.active_tab == NavTab::Transfers,
            Some(Message::SwitchTab(NavTab::Transfers)),
        ),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let inner = column![
        components::slim_scroll(sections.padding([8, 6]), dark).height(Length::Fill),
        h_divider(dark),
        container(bottom_row).padding([5, 6]).width(Length::Fill),
    ]
    .width(width)
    .height(Length::Fill);

    container(inner)
        .height(Length::Fill)
        .style(theme::flat_surface(t.sidebar_bg, Color::TRANSPARENT, 0.0))
        .into()
}

fn sidebar_group_header<'a>(
    label: &'static str,
    expanded: bool,
    group: SidebarGroup,
    trailing: Option<Element<'a, Message>>,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let chevron = if expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let header_btn = button(
        row![
            text(label)
                .size(FS_MICRO)
                .color(t.text_muted)
                .width(Length::Fill),
            icons::icon(chevron, 11.0, t.text_disabled),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([4, 8])
    .style(theme::btn_ghost(dark, false))
    .on_press(Message::ToggleSidebarGroup(group));

    if let Some(tr) = trailing {
        row![header_btn, tr]
            .spacing(2)
            .align_y(Alignment::Center)
            .into()
    } else {
        header_btn.into()
    }
}

fn sidebar_nav_item<'a>(
    label: impl Into<String>,
    ic: Icon,
    active: bool,
    badge_count: Option<usize>,
    idle_icon_color: Color,
    dark: bool,
    msg: Message,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut r = row![
        icons::icon(ic, 14.0, if active { t.accent } else { idle_icon_color }),
        text(label.into())
            .size(FS_CAPTION)
            .wrapping(text::Wrapping::None)
            .color(if active {
                t.text_primary
            } else {
                t.text_secondary
            })
            .width(Length::Fill),
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    if let Some(n) = badge_count {
        r = r.push(badge(format!("{n}"), t.accent, t.accent_soft));
    }

    button(r)
        .width(Length::Fill)
        .padding([4, 10])
        .style(theme::btn_nav(dark, active))
        .on_press(msg)
        .into()
}

fn sidebar_volume_item<'a>(
    app: &'a DriveQuiltApp,
    vol: &'a drivequilt_native_ops::VolumeInfo,
    ic: Icon,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let root_str = vol.root.to_string_lossy().into_owned();
    let active = app.active_tab == NavTab::Files
        && app
            .current_path
            .eq_ignore_ascii_case(root_str.trim_end_matches('\\'));
    let pct = usage_percent(vol.used_bytes(), vol.total_bytes);
    let bar_c = if pct.is_some_and(|p| p >= 90.0) {
        t.danger
    } else if pct.is_some_and(|p| p >= 78.0) {
        t.warning
    } else {
        t.accent
    };

    let mut info = column![
        row![
            text(&vol.label)
                .size(FS_CAPTION)
                .wrapping(text::Wrapping::None)
                .color(if active { t.accent } else { t.text_primary })
                .width(Length::Fill),
            if let Some(free) = vol.free_bytes {
                text(format_bytes(free)).size(FS_MICRO).color(t.text_muted)
            } else {
                text("").size(FS_MICRO)
            },
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    ]
    .spacing(3)
    .width(Length::Fill);

    if let Some(p) = pct {
        info = info.push(charts::mini_capacity_bar(p / 100.0, bar_c, dark));
    }

    button(
        row![
            icons::icon(ic, 14.0, if active { t.accent } else { t.text_secondary }),
            info,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 10])
    .style(theme::btn_nav(dark, active))
    .on_press(Message::NavigateTo(root_str))
    .into()
}

fn collapsed_nav_btn<'a>(
    app: &'a DriveQuiltApp,
    tab: NavTab,
    ic: Icon,
    tip: &'static str,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let active = app.active_tab == tab;
    let b = button(icons::icon(
        ic,
        ICON_MD,
        if active { t.accent } else { t.text_secondary },
    ))
    .width(Length::Fill)
    .padding([8, 0])
    .style(theme::btn_nav(dark, active))
    .on_press(Message::SwitchTab(tab));
    with_tooltip(
        container(b).width(Length::Fill).align_x(Alignment::Center),
        tip,
        tooltip::Position::Right,
        dark,
    )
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

    let files_summary = if app.active_tab == NavTab::Files {
        let count = app.explorer_entries.len();
        let sel = app.selected_paths.len();
        if sel > 0 {
            let sel_bytes: u64 = app
                .explorer_entries
                .iter()
                .filter(|e| app.selected_paths.contains(&e.virtual_path))
                .filter_map(|e| e.size_bytes)
                .sum();
            format!(
                "{count} items · {sel} selected ({})",
                format_bytes(sel_bytes)
            )
        } else {
            format!("{count} items")
        }
    } else {
        app.status_message.clone()
    };

    let hidden_toggle: Element<'_, Message> =
        if app.active_tab == NavTab::Files && is_os_path(&app.current_path) {
            button(
                text(if app.show_hidden_files {
                    "Hidden: shown"
                } else {
                    "Hidden: off (Ctrl+H)"
                })
                .size(FS_MICRO)
                .color(if app.show_hidden_files {
                    t.accent
                } else {
                    t.text_muted
                }),
            )
            .padding([1, 6])
            .style(theme::btn_ghost(dark, app.show_hidden_files))
            .on_press(Message::ToggleHiddenFiles)
            .into()
        } else {
            space().width(0).into()
        };

    let ws = crate::watcher::snapshot();
    let watcher_label = if ws.active && ws.watched_path.is_some() {
        text(format!("Live ({} ev)", ws.events_total))
            .size(FS_MICRO)
            .color(t.accent)
    } else {
        text("Idle").size(FS_MICRO).color(t.text_disabled)
    };

    let gpu_badge = text("GPU · wgpu").size(FS_MICRO).color(t.text_muted);

    let stream_pill: Element<'_, Message> = if let Some(ref s) = app.active_stream {
        button(
            row![
                icons::icon(Icon::Play, 10.0, t.accent),
                text(format!("Streaming · Stop ({})", s.bind_addr))
                    .size(FS_MICRO)
                    .color(t.accent),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([1, 6])
        .style(theme::btn_ghost(dark, true))
        .on_press(Message::StopMediaStream)
        .into()
    } else {
        space().width(0).into()
    };

    container(
        row![
            status_dot(dot_color, 6.0),
            text(if app.status_is_error {
                app.status_message.clone()
            } else if app.active_tab == NavTab::Files {
                files_summary
            } else {
                label.to_owned()
            })
            .size(FS_MICRO)
            .color(if app.status_is_error {
                t.danger
            } else {
                t.text_secondary
            }),
            if app.active_tab != NavTab::Files && !app.status_is_error {
                text(format!("·  {}", app.status_message))
                    .size(FS_MICRO)
                    .color(t.text_muted)
            } else {
                text("").size(FS_MICRO)
            },
            space().width(Length::Fill),
            stream_pill,
            hidden_toggle,
            watcher_label,
            gpu_badge,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(STATUSBAR_HEIGHT)
    .width(Length::Fill)
    .padding(Padding::from([0, 12]))
    .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0))
    .into()
}

fn build_properties_modal<'a>(
    entry: &'a crate::backend::ExplorerEntry,
    security: Option<&'a (String, String)>,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let kind_text = if entry.is_dir {
        "Folder".to_owned()
    } else {
        crate::format::file_extension(&entry.name).map_or_else(
            || "File".to_owned(),
            |e| format!("{} file", e.to_ascii_uppercase()),
        )
    };
    let mut rows = column![
        row![
            components::file_icon_tile(&entry.name, entry.is_dir, &entry.kind_label, 48.0, dark),
            column![
                text(&entry.name).size(FS_BODY).color(t.text_primary),
                text(kind_text.clone()).size(FS_CAPTION).color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
        h_divider(dark),
        kv_row("Location", entry.virtual_path.clone(), dark),
        kv_row("Type", kind_text, dark),
        kv_row(
            "Size",
            if entry.is_dir {
                "Folder".to_owned()
            } else {
                format_opt_bytes(entry.size_bytes)
            },
            dark,
        ),
        kv_row("Modified", format_epoch_ms(entry.modified_at), dark),
        kv_row("Source", entry.provider_id.clone(), dark),
    ]
    .spacing(SP_SM);

    if let Some((owner, acl)) = security {
        rows = rows.push(h_divider(dark));
        rows = rows.push(kv_row("Owner", owner.clone(), dark));
        rows = rows.push(kv_row("Permissions", acl.clone(), dark));
    }

    let content = column![
        components::modal_header(
            Icon::Info,
            "Properties",
            entry.name.clone(),
            Message::CloseProperties,
            dark,
        ),
        h_divider(dark),
        rows,
        h_divider(dark),
        row![
            if entry.is_dir {
                components::secondary_btn(
                    Icon::BarChart,
                    "Analyze Size",
                    dark,
                    Some(Message::AnalyzeFolderVirtual(entry.virtual_path.clone())),
                )
            } else {
                components::secondary_btn(
                    Icon::Shield,
                    "Compute BLAKE3",
                    dark,
                    Some(Message::ComputeEntryHash(entry.virtual_path.clone())),
                )
            },
            space().width(Length::Fill),
            components::primary_btn(Icon::Check, "Close", dark, Some(Message::CloseProperties)),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(content.into(), 500.0, Message::CloseProperties, dark)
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
            .padding(
                Padding::new(0.0)
                    .top(TABBAR_HEIGHT + TOPBAR_HEIGHT + 6.0)
                    .right(14.0),
            )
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
                icons::icon(ic, 14.0, fg),
                text(&toast.message)
                    .size(FS_CAPTION)
                    .color(t.text_primary)
                    .width(Length::Fill),
                button(icons::icon(Icon::Close, 11.0, t.text_muted))
                    .padding(2)
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::DismissToast(id)),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .width(340)
        .padding([9, 14])
        .style(theme::elevated_style(dark, R_PILL));
        stack_col = stack_col.push(card);
    }

    container(stack_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::new(0.0).bottom(STATUSBAR_HEIGHT + 12.0))
        .align_x(Alignment::Center)
        .align_y(iced::alignment::Vertical::Bottom)
        .into()
}

#[allow(clippy::too_many_lines)]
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
                format_bytes(*size_bytes)
            ),
            "Verify & Remove",
        ),
        ConfirmDialog::DeleteRecycleItem(item) => {
            let name = item.original_path.file_name().map_or_else(
                || item.original_path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            (
                "Delete Permanently",
                "This item cannot be recovered after deletion",
                format!(
                    "Permanently delete '{name}' ({}) from the Recycle Bin?",
                    format_bytes(item.size_bytes)
                ),
                "Delete Permanently",
            )
        }
        ConfirmDialog::EmptyRecycleBin {
            drive_label,
            item_count,
        } => (
            "Empty Recycle Bin",
            "Permanent parallel cleanup",
            format!(
                "Permanently delete all {item_count} item(s) in the Recycle Bin on '{drive_label}'? This action cannot be undone."
            ),
            "Empty Recycle Bin",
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
            format_bytes(warning.check.size_bytes),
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

fn nav_tab_title(tab: NavTab) -> &'static str {
    match tab {
        NavTab::Home => "Home",
        NavTab::Files => "All Files",
        NavTab::Recent => "Recent Files",
        NavTab::Search => "Global Search",
        NavTab::Duplicates => "Duplicates",
        NavTab::Transfers => "Transfers",
        NavTab::Storage => "Connected Storage",
        NavTab::Pools => "Storage Pools",
        NavTab::Sync => "Sync & Backup",
        NavTab::Protection => "Protection",
        NavTab::Vault => "Encryption Vault",
        NavTab::Analytics => "Storage Analytics",
        NavTab::Downloads => "QuiltFetch",
        NavTab::RecycleBin => "Recycle Bin",
        NavTab::Settings => "Settings",
    }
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
