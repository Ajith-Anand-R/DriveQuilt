//! Professional Unified File Explorer with List/Grid views, virtualized scrolling,
//! multi-selection, sortable columns, details & preview panel, context menus,
//! upload/download actions, and drag-and-drop support.

use drivequilt_metadata::TransferOpKind;
use iced::widget::{
    Column, button, checkbox, column, container, mouse_area, row, scrollable, space, text,
    text_input,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::backend::ExplorerEntry;
use crate::components::{
    self, badge, card_compact, file_icon_plain, file_icon_tile, gap_v, h_divider, icon_btn, kv_row,
    provider_pill, v_divider,
};
use crate::format::{
    basename, format_epoch_ms, format_opt_bytes, is_previewable_text, provider_kind_label,
};
use crate::icons::{self, Icon};
use crate::local_devices::explorer_tab_label;
use crate::state::{DriveQuiltApp, ExplorerViewMode, Message, SortColumn, SortDir};
use crate::theme::{
    self, DETAILS_WIDTH, EXPLORER_COMPACT_ROW_HEIGHT, EXPLORER_GRID_ROW_HEIGHT,
    EXPLORER_ROW_HEIGHT, FS_BODY, FS_CAPTION, FS_HEADING, FS_MICRO, FS_SMALL, ICON_SM, R_LG, R_MD,
    R_SM, SP_MD, SP_SM, TOOLBAR_HEIGHT,
};

/// Overscan rows rendered above and below the visible scroll viewport.
const OVERSCAN_ROWS: usize = 6;

/// Renders the Unified File Explorer screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let toolbar = build_action_toolbar(app, dark);

    let new_folder_bar: Element<'_, Message> = if app.new_folder_open {
        card_compact(
            row![
                icons::icon(Icon::FolderPlus, ICON_SM, t.accent),
                text_input("New folder name…", &app.new_dir_name)
                    .width(260)
                    .padding([7, 10])
                    .size(FS_SMALL)
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::NewDirInput)
                    .on_submit(Message::CreateDir),
                components::primary_btn(Icon::Check, "Create", dark, Some(Message::CreateDir)),
                components::secondary_btn(
                    Icon::Close,
                    "Cancel",
                    dark,
                    Some(Message::ToggleNewFolderBar),
                ),
                space().width(Length::Fill),
                text(format!("In {}", app.current_path))
                    .size(FS_MICRO)
                    .color(t.text_muted),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        space().height(0).into()
    };

    let offline_banner: Element<'_, Message> = if app.explorer_offline {
        components::callout_banner(
            Icon::WifiOff,
            "Viewing cached offline metadata from SQLite. Live writes and downloads resume when provider reconnects.",
            t.warning,
            t.warning_soft,
        )
    } else {
        space().height(0).into()
    };

    let main_listing: Element<'_, Message> = if app.explorer_loading {
        container(components::skeleton_rows(9, dark))
            .padding([8, 12])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else if app.explorer_entries.is_empty() {
        let cta = if app.current_path == "/" {
            Some(components::primary_btn(
                Icon::Plus,
                "Connect Storage",
                dark,
                Some(Message::SwitchTab(crate::state::NavTab::Storage)),
            ))
        } else {
            Some(components::secondary_btn(
                Icon::Upload,
                "Upload a File",
                dark,
                Some(Message::QueueUploadDialog),
            ))
        };
        components::empty_state(
            Icon::FolderOpen,
            if app.current_path == "/" {
                "No connected storage roots"
            } else {
                "This folder is empty"
            },
            if app.current_path == "/" {
                "Connect a local folder, Google Drive, Alpha Cloud, or WebDAV server to browse your files here."
            } else {
                "Drop files from your desktop onto this window, click Upload, or create a new folder."
            },
            cta,
            dark,
        )
    } else {
        match app.explorer_view_mode {
            ExplorerViewMode::Compact => build_virtual_list(app, true, dark),
            ExplorerViewMode::List => build_virtual_list(app, false, dark),
            ExplorerViewMode::Grid => build_virtual_grid(app, dark),
        }
    };

    let pane_view: Element<'_, Message> = if app.dual_pane_enabled {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let left_portion = (app.dual_pane_split * 100.0).round() as u16;
        let right_portion = 100u16.saturating_sub(left_portion).max(1);
        let left_pane = mouse_area(
            container(main_listing)
                .width(Length::FillPortion(left_portion.max(1)))
                .height(Length::Fill)
                .style(theme::pane_style(dark, app.active_pane == 0)),
        )
        .on_press(Message::FocusPane(0));
        let transfer_strip = column![
            space().height(Length::Fill),
            icon_btn(
                Icon::ArrowRight,
                "Copy selected → Right Pane",
                dark,
                false,
                (!app.selected_paths.is_empty()).then_some(Message::CrossPaneTransfer {
                    from_secondary: false,
                    move_op: false,
                }),
            ),
            icon_btn(
                Icon::MoveFile,
                "Move selected → Right Pane",
                dark,
                false,
                (!app.selected_paths.is_empty()).then_some(Message::CrossPaneTransfer {
                    from_secondary: false,
                    move_op: true,
                }),
            ),
            h_divider(dark),
            icon_btn(
                Icon::ArrowLeft,
                "Copy selected ← Left Pane",
                dark,
                false,
                (!app.secondary_pane.selected_paths.is_empty()).then_some(
                    Message::CrossPaneTransfer {
                        from_secondary: true,
                        move_op: false,
                    },
                ),
            ),
            icon_btn(
                Icon::MoveFile,
                "Move selected ← Left Pane",
                dark,
                false,
                (!app.secondary_pane.selected_paths.is_empty()).then_some(
                    Message::CrossPaneTransfer {
                        from_secondary: true,
                        move_op: true,
                    },
                ),
            ),
            h_divider(dark),
            icon_btn(
                Icon::ChevronLeft,
                "Widen right pane",
                dark,
                false,
                Some(Message::AdjustDualPaneSplit(-0.06)),
            ),
            icon_btn(
                Icon::ChevronRight,
                "Widen left pane",
                dark,
                false,
                Some(Message::AdjustDualPaneSplit(0.06)),
            ),
            space().height(Length::Fill),
        ]
        .width(34)
        .spacing(2)
        .align_x(Alignment::Center);
        let right_pane = container(build_secondary_pane(app, dark))
            .width(Length::FillPortion(right_portion))
            .height(Length::Fill);
        row![left_pane, transfer_strip, right_pane]
            .spacing(6)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        container(main_listing)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::pane_style(dark, false))
            .into()
    };

    let content_area: Element<'_, Message> = column![
        container(toolbar)
            .height(TOOLBAR_HEIGHT)
            .width(Length::Fill)
            .padding([0, 10])
            .align_y(Alignment::Center)
            .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0)),
        h_divider(dark),
        container(
            column![new_folder_bar, offline_banner, pane_view]
                .spacing(6)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    if app.details_panel_open {
        row![
            content_area,
            v_divider(dark),
            build_details_panel(app, dark),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        content_area
    }
}

#[allow(clippy::too_many_lines)]
fn build_action_toolbar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let can_modify = app.current_path != "/" && !app.explorer_offline;
    let sel_count = app.selected_paths.len();

    let left_actions: Element<'_, Message> = if sel_count > 0 {
        let selected_entries: Vec<ExplorerEntry> = app
            .explorer_entries
            .iter()
            .filter(|e| app.selected_paths.contains(&e.virtual_path))
            .cloned()
            .collect();
        let selected_paths: Vec<String> = app.selected_paths.iter().cloned().collect();
        let mut r = row![
            badge(format!("{sel_count} selected"), t.accent, t.accent_soft),
            icon_btn(
                Icon::Copy,
                "Copy (Ctrl+C)",
                dark,
                false,
                Some(Message::ClipboardCopy(selected_paths.clone())),
            ),
        ]
        .spacing(3)
        .align_y(Alignment::Center);

        if can_modify {
            r = r
                .push(icon_btn(
                    Icon::Scissors,
                    "Cut (Ctrl+X)",
                    dark,
                    false,
                    Some(Message::ClipboardCut(selected_paths)),
                ))
                .push(
                    button(
                        row![
                            icons::icon(Icon::Edit, 12.0, t.text_secondary),
                            text("Rename").size(FS_MICRO).color(t.text_primary),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 8])
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::OpenBulkRename(selected_entries.clone())),
                )
                .push(
                    button(
                        row![
                            icons::icon(Icon::FileArchive, 12.0, t.text_secondary),
                            text("Zip").size(FS_MICRO).color(t.text_primary),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 8])
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::CompressSelectedZip(selected_entries.clone())),
                )
                .push(
                    button(
                        row![
                            icons::icon(Icon::Trash, 12.0, t.danger),
                            text("Delete").size(FS_MICRO).color(t.danger),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 8])
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::RequestDelete(selected_entries.clone())),
                );
        }
        if let Some(first) = selected_entries.first()
            && selected_entries.len() == 1
        {
            r = r.push(icon_btn(
                Icon::Info,
                "Properties",
                dark,
                false,
                Some(Message::OpenProperties(first.clone())),
            ));
        }
        r = r.push(icon_btn(
            Icon::Close,
            "Clear selection",
            dark,
            false,
            Some(Message::ClearSelection),
        ));
        r.into()
    } else if can_modify {
        let mut r = row![
            button(
                row![
                    icons::icon(Icon::FolderPlus, 14.0, t.accent),
                    text("New folder").size(FS_CAPTION).color(t.text_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 9])
            .style(theme::btn_ghost(dark, false))
            .on_press(Message::ToggleNewFolderBar),
            button(
                row![
                    icons::icon(Icon::Upload, 13.0, t.text_secondary),
                    text("Upload").size(FS_CAPTION).color(t.text_secondary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 9])
            .style(theme::btn_ghost(dark, false))
            .on_press(Message::QueueUploadDialog),
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        if let Some((ref items, is_cut)) = app.clipboard {
            r = r.push(
                button(
                    row![
                        icons::icon(Icon::Copy, 13.0, t.accent),
                        text(if is_cut {
                            format!("Paste move ({})", items.len())
                        } else {
                            format!("Paste ({})", items.len())
                        })
                        .size(FS_CAPTION)
                        .color(t.accent),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([4, 9])
                .style(theme::btn_ghost(dark, true))
                .on_press(Message::ClipboardPaste),
            );
        }
        if app.last_rename_undo.is_some() {
            r = r.push(icon_btn(
                Icon::Retry,
                "Undo Rename (Ctrl+Z)",
                dark,
                false,
                Some(Message::UndoBulkRename),
            ));
        }
        let pinned = app.favorites.contains(&app.current_path);
        r = r.push(icon_btn(
            Icon::Pin,
            if pinned {
                "Unpin from Favorites"
            } else {
                "Pin to Favorites"
            },
            dark,
            pinned,
            Some(Message::ToggleFavorite(app.current_path.clone())),
        ));
        r.into()
    } else {
        row![
            text("Connected storage roots")
                .size(FS_CAPTION)
                .color(t.text_muted),
        ]
        .align_y(Alignment::Center)
        .into()
    };

    let view_toggle = container(
        row![
            icon_btn(
                Icon::CompactList,
                "Compact list",
                dark,
                app.explorer_view_mode == ExplorerViewMode::Compact,
                Some(Message::SetExplorerViewMode(ExplorerViewMode::Compact)),
            ),
            icon_btn(
                Icon::ListView,
                "Comfortable list",
                dark,
                app.explorer_view_mode == ExplorerViewMode::List,
                Some(Message::SetExplorerViewMode(ExplorerViewMode::List)),
            ),
            icon_btn(
                Icon::GridView,
                "Grid view",
                dark,
                app.explorer_view_mode == ExplorerViewMode::Grid,
                Some(Message::SetExplorerViewMode(ExplorerViewMode::Grid)),
            ),
        ]
        .spacing(1),
    )
    .padding(1)
    .style(theme::flat_surface(t.surface_subtle, t.border_subtle, R_SM));

    row![
        left_actions,
        space().width(Length::Fill),
        view_toggle,
        icon_btn(
            Icon::DualPane,
            "Dual-Pane Explorer (Ctrl+Shift+D)",
            dark,
            app.dual_pane_enabled,
            Some(Message::ToggleDualPane),
        ),
        icon_btn(
            Icon::InspectorPanel,
            "Details & Preview Panel",
            dark,
            app.details_panel_open,
            Some(Message::ToggleDetailsPanel),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

#[allow(clippy::too_many_lines)]
fn build_virtual_list(app: &DriveQuiltApp, compact_rows: bool, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let q = app.quick_search.trim().to_ascii_lowercase();
    let visible_entries: Vec<&ExplorerEntry> = if q.is_empty() {
        app.explorer_entries.iter().collect()
    } else {
        app.explorer_entries
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().contains(&q))
            .collect()
    };
    let total = visible_entries.len();
    let all_selected = total > 0 && app.selected_paths.len() == total;
    let row_h = if compact_rows {
        EXPLORER_COMPACT_ROW_HEIGHT
    } else {
        EXPLORER_ROW_HEIGHT
    };

    // Guaranteed Name column width: collapse secondary columns cleanly in narrow / dual-pane layouts.
    let at_virtual_root = app.current_path == "/";
    let show_provider = at_virtual_root && !app.dual_pane_enabled;
    let show_modified = !app.dual_pane_enabled && app.window_width >= 960.0;
    let show_type = !app.dual_pane_enabled && !app.details_panel_open && app.window_width >= 1060.0;
    let size_w = if app.dual_pane_enabled { 72.0 } else { 84.0 };
    let mod_w = if app.details_panel_open { 118.0 } else { 132.0 };
    let type_w = 72.0;
    let prov_w = 100.0;

    let mut hdr_row = row![
        checkbox(all_selected)
            .size(14)
            .style(theme::styled_checkbox(dark))
            .on_toggle(|_| Message::SelectAllEntries),
        space().width(if compact_rows { 20 } else { 24 }),
        sort_header(
            "Name",
            SortColumn::Name,
            app.sort_col,
            app.sort_dir,
            Length::Fill,
            dark
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);
    if show_provider {
        hdr_row = hdr_row
            .push(container(text("Provider").size(FS_MICRO).color(t.text_muted)).width(prov_w));
    }
    if show_modified {
        hdr_row = hdr_row.push(sort_header(
            "Date modified",
            SortColumn::Modified,
            app.sort_col,
            app.sort_dir,
            Length::Fixed(mod_w),
            dark,
        ));
    }
    if show_type {
        hdr_row = hdr_row.push(sort_header(
            "Type",
            SortColumn::Type,
            app.sort_col,
            app.sort_dir,
            Length::Fixed(type_w),
            dark,
        ));
    }
    hdr_row = hdr_row
        .push(sort_header(
            "Size",
            SortColumn::Size,
            app.sort_col,
            app.sort_dir,
            Length::Fixed(size_w),
            dark,
        ))
        .push(space().width(28));

    let header_bar = container(hdr_row)
        .padding([8, 12])
        .style(theme::flat_surface(
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            0.0,
        ));

    // Windowed virtualization slice based on real scroll offset & window height
    let viewport_h = (app.window_height - 170.0).max(320.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let first_idx = ((app.explorer_scroll_y / row_h).floor().max(0.0) as usize)
        .saturating_sub(OVERSCAN_ROWS)
        .min(total);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let visible_count = ((viewport_h / row_h).ceil() as usize) + OVERSCAN_ROWS * 2;
    let end_idx = (first_idx + visible_count).min(total);

    #[allow(clippy::cast_precision_loss)]
    let top_spacer_h = (first_idx as f32) * row_h;
    #[allow(clippy::cast_precision_loss)]
    let bot_spacer_h = ((total.saturating_sub(end_idx)) as f32) * row_h;

    let mut rows = Column::new().width(Length::Fill);
    if top_spacer_h > 0.0 {
        rows = rows.push(space().height(top_spacer_h));
    }

    let cols = ListColumns {
        compact_rows,
        show_provider,
        show_modified,
        show_type,
        prov_w,
        mod_w,
        type_w,
        size_w,
    };
    for entry in &visible_entries[first_idx..end_idx] {
        rows = rows.push(list_row(entry, app, cols, dark));
    }

    if bot_spacer_h > 0.0 {
        rows = rows.push(space().height(bot_spacer_h));
    }

    let scroll_view = scrollable(rows)
        .height(Length::Fill)
        .width(Length::Fill)
        .style(theme::styled_scrollable(dark))
        .on_scroll(Message::ExplorerScrolled);

    column![header_bar, h_divider(dark), scroll_view]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn sort_header<'a>(
    label: &'static str,
    col: SortColumn,
    active_col: SortColumn,
    dir: SortDir,
    width: Length,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let is_active = col == active_col;
    let fg = if is_active { t.accent } else { t.text_muted };
    let ic = if is_active {
        if dir == SortDir::Asc {
            Icon::ChevronUp
        } else {
            Icon::ChevronDown
        }
    } else {
        Icon::ArrowUpDown
    };
    button(
        row![
            text(label).size(FS_MICRO).color(fg),
            icons::icon(ic, 11.0, fg),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
    )
    .width(width)
    .padding([2, 4])
    .style(theme::btn_ghost(dark, false))
    .on_press(Message::ToggleSort(col))
    .into()
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)]
struct ListColumns {
    compact_rows: bool,
    show_provider: bool,
    show_modified: bool,
    show_type: bool,
    prov_w: f32,
    mod_w: f32,
    type_w: f32,
    size_w: f32,
}

fn list_row<'a>(
    entry: &'a ExplorerEntry,
    app: &'a DriveQuiltApp,
    cols: ListColumns,
    dark: bool,
) -> Element<'a, Message> {
    let ListColumns {
        compact_rows,
        show_provider,
        show_modified,
        show_type,
        prov_w,
        mod_w,
        type_w,
        size_w,
    } = cols;
    let t = theme::tokens(dark);
    let selected = app.selected_paths.contains(&entry.virtual_path);
    let row_h = if compact_rows {
        EXPLORER_COMPACT_ROW_HEIGHT
    } else {
        EXPLORER_ROW_HEIGHT
    };
    let prov_kind = app
        .find_provider(&entry.provider_id)
        .map_or(entry.kind_label.as_str(), |p| p.kind.as_str());
    let type_text = if app.current_path == "/" {
        provider_kind_label(&entry.kind_label).to_owned()
    } else if entry.is_dir {
        "Folder".to_owned()
    } else {
        crate::format::file_extension(&entry.name)
            .map_or_else(|| "File".to_owned(), |e| e.to_ascii_uppercase())
    };

    let mut inner_row = row![
        file_icon_plain(
            &entry.name,
            entry.is_dir,
            &entry.kind_label,
            if compact_rows { 16.0 } else { 18.0 },
            dark
        ),
        text(&entry.name)
            .size(if compact_rows { FS_CAPTION } else { FS_SMALL })
            .wrapping(text::Wrapping::None)
            .color(if selected { t.accent } else { t.text_primary })
            .width(Length::Fill),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);
    if show_provider {
        inner_row = inner_row
            .push(container(provider_pill(&entry.provider_id, prov_kind, dark)).width(prov_w));
    }
    if show_modified {
        inner_row = inner_row.push(
            text(format_epoch_ms(entry.modified_at))
                .size(FS_MICRO)
                .color(t.text_muted)
                .width(mod_w),
        );
    }
    if show_type {
        inner_row = inner_row.push(
            text(type_text)
                .size(FS_MICRO)
                .color(t.text_muted)
                .width(type_w),
        );
    }
    inner_row = inner_row.push(
        text(if entry.is_dir {
            "—".to_owned()
        } else {
            format_opt_bytes(entry.size_bytes)
        })
        .size(FS_MICRO)
        .color(t.text_secondary)
        .width(size_w),
    );

    let row_content = row![
        checkbox(selected)
            .size(14)
            .style(theme::styled_checkbox(dark))
            .on_toggle({
                let e = entry.clone();
                move |_| Message::ToggleSelectEntry(e.clone())
            }),
        button(inner_row)
            .width(Length::Fill)
            .padding([if compact_rows { 2 } else { 4 }, 4])
            .style(theme::btn_row(dark, false, R_SM))
            .on_press(Message::ClickEntry(entry.clone())),
        icon_btn(
            Icon::MoreVertical,
            "Actions",
            dark,
            false,
            Some(Message::OpenContextMenu(entry.clone())),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let wrapped = mouse_area(
        container(row_content)
            .height(row_h)
            .padding([0, 12])
            .align_y(Alignment::Center)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(if selected {
                    t.surface_active
                } else {
                    Color::TRANSPARENT
                })),
                ..container::Style::default()
            }),
    )
    .on_right_press(Message::OpenContextMenu(entry.clone()));

    if compact_rows {
        wrapped.into()
    } else {
        column![wrapped, h_divider(dark)].width(Length::Fill).into()
    }
}

fn build_virtual_grid(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let avail_w = (app.window_width
        - if app.sidebar_collapsed { 62.0 } else { 244.0 }
        - if app.details_panel_open {
            DETAILS_WIDTH
        } else {
            0.0
        }
        - 72.0)
        .max(360.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cols = ((avail_w / 168.0).floor() as usize).clamp(2, 8);
    let total_rows = app.explorer_entries.len().div_ceil(cols);

    let viewport_h = (app.window_height - 200.0).max(320.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let first_row = ((app.explorer_scroll_y / EXPLORER_GRID_ROW_HEIGHT)
        .floor()
        .max(0.0) as usize)
        .saturating_sub(2)
        .min(total_rows);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let vis_rows = ((viewport_h / EXPLORER_GRID_ROW_HEIGHT).ceil() as usize) + 4;
    let end_row = (first_row + vis_rows).min(total_rows);

    let mut grid = Column::new()
        .spacing(SP_SM)
        .padding(SP_MD)
        .width(Length::Fill);
    #[allow(clippy::cast_precision_loss)]
    if first_row > 0 {
        grid = grid.push(space().height((first_row as f32) * EXPLORER_GRID_ROW_HEIGHT));
    }

    for r_idx in first_row..end_row {
        let start = r_idx * cols;
        let end = (start + cols).min(app.explorer_entries.len());
        let mut line = row![].spacing(SP_SM);
        for entry in &app.explorer_entries[start..end] {
            line = line.push(grid_tile(entry, app, dark));
        }
        for _ in 0..(cols - (end - start)) {
            line = line.push(space().width(Length::Fill));
        }
        grid = grid.push(line);
    }

    #[allow(clippy::cast_precision_loss)]
    if end_row < total_rows {
        grid =
            grid.push(space().height(((total_rows - end_row) as f32) * EXPLORER_GRID_ROW_HEIGHT));
    }

    scrollable(grid)
        .height(Length::Fill)
        .width(Length::Fill)
        .style(theme::styled_scrollable(dark))
        .on_scroll(Message::ExplorerScrolled)
        .into()
}

fn grid_tile<'a>(
    entry: &'a ExplorerEntry,
    app: &'a DriveQuiltApp,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let selected = app.selected_paths.contains(&entry.virtual_path);
    let sub = if entry.is_dir {
        if app.current_path == "/" {
            provider_kind_label(&entry.kind_label).to_owned()
        } else {
            "Folder".to_owned()
        }
    } else {
        format_opt_bytes(entry.size_bytes)
    };

    let tile_body = column![
        file_icon_tile(&entry.name, entry.is_dir, &entry.kind_label, 42.0, dark),
        text(&entry.name)
            .size(FS_SMALL)
            .color(if selected { t.accent } else { t.text_primary })
            .align_x(Alignment::Center),
        text(sub).size(FS_MICRO).color(t.text_muted),
    ]
    .spacing(6)
    .align_x(Alignment::Center);

    let btn = button(
        container(tile_body)
            .width(Length::Fill)
            .height(108)
            .padding([12, 10])
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(0)
    .style(theme::btn_card(dark, selected))
    .on_press(Message::ClickEntry(entry.clone()));

    mouse_area(btn)
        .on_right_press(Message::OpenContextMenu(entry.clone()))
        .into()
}

#[allow(clippy::too_many_lines)]
fn build_details_panel(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = row![
        text("Details")
            .size(FS_HEADING)
            .color(t.text_primary)
            .width(Length::Fill),
        icon_btn(
            Icon::Close,
            "Close Panel",
            dark,
            false,
            Some(Message::ToggleDetailsPanel),
        ),
    ]
    .align_y(Alignment::Center);

    let body: Element<'_, Message> = if let Some(entry) = &app.active_entry {
        let prov_kind = app
            .find_provider(&entry.provider_id)
            .map_or(entry.kind_label.as_str(), |p| p.kind.as_str());
        let mut col = column![
            container(file_icon_tile(
                &entry.name,
                entry.is_dir,
                &entry.kind_label,
                52.0,
                dark
            ))
            .width(Length::Fill)
            .padding([12, 0])
            .align_x(Alignment::Center),
            text(&entry.name)
                .size(FS_BODY)
                .color(t.text_primary)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            container(provider_pill(&entry.provider_id, prov_kind, dark))
                .width(Length::Fill)
                .align_x(Alignment::Center),
            h_divider(dark),
            kv_row("Location", &entry.virtual_path, dark),
            kv_row(
                "Type",
                if entry.is_dir {
                    "Directory".to_owned()
                } else {
                    entry.kind_label.clone()
                },
                dark,
            ),
            kv_row("Size", format_opt_bytes(entry.size_bytes), dark),
            kv_row("Modified", format_epoch_ms(entry.modified_at), dark),
        ]
        .spacing(SP_SM);

        if let Some((ref owner, ref acl)) = app.active_entry_security {
            col = col.push(kv_row("Owner", owner, dark));
            col = col.push(kv_row("Access (ACL)", acl, dark));
        }

        if entry.is_dir && !app.explorer_offline {
            col = col.push(components::secondary_btn(
                Icon::BarChart,
                "Analyze Folder Size",
                dark,
                Some(Message::AnalyzeFolderVirtual(entry.virtual_path.clone())),
            ));
        }

        if entry.kind_label == "file" {
            col = col.push(h_divider(dark));
            if let Some((ref hp, len, ref hex)) = app.active_entry_hash
                && hp == &entry.virtual_path
            {
                col = col.push(kv_row("BLAKE3", hex.clone(), dark));
                col = col.push(kv_row("Hashed Bytes", format!("{len}"), dark));
            } else {
                col = col.push(components::secondary_btn(
                    Icon::Shield,
                    if app.active_entry_hash_loading {
                        "Hashing…"
                    } else {
                        "Compute BLAKE3"
                    },
                    dark,
                    (!app.active_entry_hash_loading)
                        .then(|| Message::ComputeEntryHash(entry.virtual_path.clone())),
                ));
            }
            col = col.push(components::secondary_btn(
                Icon::Search,
                "Find duplicates",
                dark,
                (!app.copies_loading).then(|| Message::FindFileCopies(entry.virtual_path.clone())),
            ));
            col = col.push(components::secondary_btn(
                Icon::Copy,
                "Manage copies",
                dark,
                Some(Message::ManageFileCopies(entry.virtual_path.clone())),
            ));
            if app.copy_manager.open {
                col = col.push(super::copies::view(app, dark));
            }
            col = col.push(file_copies_panel(app, dark));
        }

        if !entry.is_dir {
            col = col.push(h_divider(dark));
            col = col.push(
                text("Transfer / File Actions")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
            );
            col = col.push(
                text_input("Destination virtual path", &app.transfer_dst_input)
                    .size(FS_CAPTION)
                    .padding([6, 9])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::TransferDstInput),
            );
            col = col.push(
                row![
                    components::primary_btn(
                        Icon::Copy,
                        "Copy",
                        dark,
                        Some(Message::QueueSelected(TransferOpKind::Copy)),
                    ),
                    components::secondary_btn(
                        Icon::MoveFile,
                        "Move",
                        dark,
                        Some(Message::QueueSelected(TransferOpKind::Move)),
                    ),
                ]
                .spacing(6),
            );
            col = col.push(
                row![
                    components::secondary_btn(
                        Icon::Download,
                        "Download…",
                        dark,
                        Some(Message::QueueDownloadEntry(entry.clone())),
                    ),
                    components::danger_btn(
                        Icon::Trash,
                        "Delete",
                        dark,
                        false,
                        Some(Message::RequestDelete(vec![entry.clone()])),
                    ),
                ]
                .spacing(6),
            );

            if !app.explorer_offline
                && drivequilt_archive::is_supported_archive(std::path::Path::new(&entry.name))
            {
                col = col.push(
                    row![
                        components::secondary_btn(
                            Icon::Eye,
                            "Browse Archive",
                            dark,
                            Some(Message::OpenArchiveBrowser(entry.virtual_path.clone())),
                        ),
                        components::secondary_btn(
                            Icon::FolderOpen,
                            "Extract Here",
                            dark,
                            Some(Message::ExtractArchive(entry.virtual_path.clone())),
                        ),
                    ]
                    .spacing(6),
                );
            }

            if crate::backend::is_streamable_media(&entry.name) {
                let is_this_streaming = app
                    .active_stream
                    .as_ref()
                    .is_some_and(|s| s.virtual_path == entry.virtual_path);
                let stream_btn = if is_this_streaming {
                    components::danger_btn(
                        Icon::Close,
                        "Stop Stream",
                        dark,
                        false,
                        Some(Message::StopMediaStream),
                    )
                } else {
                    components::primary_btn(
                        Icon::Play,
                        "Stream / Play",
                        dark,
                        Some(Message::StartMediaStream(entry.virtual_path.clone())),
                    )
                };
                col = col.push(stream_btn);
            }

            if !app.explorer_offline {
                col = col.push(
                    row![
                        text_input("New filename…", &app.rename_input)
                            .size(FS_CAPTION)
                            .padding([6, 8])
                            .width(Length::Fill)
                            .style(theme::styled_input(dark, R_MD))
                            .on_input(Message::RenameInput),
                        components::secondary_btn(
                            Icon::Check,
                            "Rename",
                            dark,
                            Some(Message::RenameEntrySubmit(entry.virtual_path.clone())),
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                );
            }

            // Preview section
            if is_previewable_text(&entry.name) {
                col = col.push(h_divider(dark));
                col = col.push(
                    row![
                        icons::icon(Icon::Eye, 13.0, t.accent),
                        text("Text Preview")
                            .size(FS_CAPTION)
                            .color(t.text_secondary),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                );
                if app.preview_loading {
                    col = col.push(components::skeleton_rows(3, dark));
                } else if let Some(prev) = &app.file_preview
                    && prev.virtual_path == entry.virtual_path
                {
                    let mut pbox = column![
                        text(&prev.text)
                            .size(FS_MICRO)
                            .font(iced::Font::MONOSPACE)
                            .color(t.text_secondary),
                    ]
                    .spacing(4);
                    if prev.truncated {
                        pbox = pbox.push(
                            text("…truncated at 16 KiB")
                                .size(FS_MICRO)
                                .color(t.text_muted),
                        );
                    }
                    col = col.push(
                        container(pbox)
                            .padding(8)
                            .width(Length::Fill)
                            .style(theme::flat_surface(t.input_bg, t.border_subtle, R_SM)),
                    );
                } else {
                    col = col.push(
                        text("Preview is available for local storage text files.")
                            .size(FS_MICRO)
                            .color(t.text_muted),
                    );
                }
            }
        } else if app.current_path != "/" {
            col = col.push(h_divider(dark));
            col = col.push(components::danger_btn(
                Icon::Trash,
                "Delete Empty Folder",
                dark,
                false,
                Some(Message::RequestDelete(vec![entry.clone()])),
            ));
        }

        let _ = basename(&entry.virtual_path);
        components::slim_scroll(col.width(Length::Fill), dark)
            .height(Length::Fill)
            .into()
    } else {
        components::empty_state(
            Icon::Info,
            "No item selected",
            "Select any file or folder to inspect metadata, preview text, or queue verified transfers.",
            None,
            dark,
        )
    };

    container(
        column![header, h_divider(dark), gap_v(4.0), body]
            .spacing(SP_SM)
            .padding(Padding::from([14, 16]))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(DETAILS_WIDTH)
    .height(Length::Fill)
    .style(theme::flat_surface(t.sidebar_bg, Color::TRANSPARENT, 0.0))
    .into()
}

/// Cached physical locations and separately requested streaming verification.
fn file_copies_panel(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut content = column![
        text("Duplicate information")
            .size(FS_SMALL)
            .color(t.text_primary)
    ]
    .spacing(SP_SM)
    .width(Length::Fill);
    if app.copies_loading {
        content = content.push(
            text(if app.verification_cancel.is_some() {
                "Reading file content for verification…"
            } else {
                "Looking up cached copies…"
            })
            .size(FS_MICRO)
            .color(t.text_secondary),
        );
        if app.verification_cancel.is_some() {
            content = content.push(components::secondary_btn(
                Icon::Close,
                "Cancel verification",
                dark,
                Some(Message::CancelFileVerification),
            ));
        }
    }
    if let Some(report) = &app.file_copies {
        content = content.push(text("Previously verified content matches. Health and paths are cached. Locations may share one underlying file; reverify before changes.")
            .size(FS_MICRO).color(t.text_muted));
        if let Some(verified_at) = report.selected.verified_at {
            content = content.push(kv_row(
                "Last verified",
                format_epoch_ms(Some(verified_at)),
                dark,
            ));
        } else {
            content = content.push(
                text("Selected file has no full verification yet.")
                    .size(FS_MICRO)
                    .color(t.warning),
            );
        }
        content = content.push(components::secondary_btn(
            Icon::Check,
            "Verify selected file",
            dark,
            (!app.copies_loading).then_some(Message::VerifyIndexedFile(report.selected.entry.id)),
        ));
        content = content.push(
            text("Verification reads the whole file and may download cloud content.")
                .width(Length::Fill)
                .size(FS_MICRO)
                .color(t.text_muted),
        );
        content = content.push(
            text(format!(
                "Previously verified other locations: {}{}",
                report.known_copies.len(),
                if report.has_more_known { "+" } else { "" }
            ))
            .size(FS_CAPTION)
            .color(t.text_secondary),
        );
        for copy in &report.known_copies {
            content = content.push(known_copy_row(copy, dark));
        }
        content = content.push(
            text(format!(
                "Same-size candidates (unverified): {}{}",
                report.candidates.len(),
                if report.has_more_candidates { "+" } else { "" }
            ))
            .size(FS_CAPTION)
            .color(t.text_secondary),
        );
        for copy in &report.candidates {
            content = content.push(
                column![
                    text(format!("/{}{}", copy.account_label, copy.logical_path))
                        .size(FS_MICRO)
                        .color(t.text_primary),
                    text(format!("Cached health: {}", copy.health_state))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                    components::secondary_btn(
                        Icon::Check,
                        "Verify candidate",
                        dark,
                        (!app.copies_loading).then_some(Message::VerifyIndexedFile(copy.entry_id))
                    ),
                ]
                .spacing(4)
                .width(Length::Fill),
            );
        }
        if report.has_more_known || report.has_more_candidates {
            content = content.push(
                text("Showing the first 50 locations in each list.")
                    .size(FS_MICRO)
                    .color(t.text_muted),
            );
        }
    } else if !app.copies_loading {
        content = content.push(text("Find known copies instantly from the local index, including offline storage. This lookup does not scan or download files.")
            .size(FS_MICRO).color(t.text_muted));
    }
    content.into()
}

fn known_copy_row(copy: &drivequilt_metadata::ContentCopy, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let path = format!("/{}{}", copy.account_label, copy.logical_path);
    column![
        text(path.clone())
            .width(Length::Fill)
            .size(FS_MICRO)
            .color(t.text_primary),
        text(format!("Cached health: {}", copy.health_state))
            .size(FS_MICRO)
            .color(t.text_muted),
        text(format!("Verified {}", format_epoch_ms(copy.verified_at)))
            .size(FS_MICRO)
            .color(t.text_muted),
        components::secondary_btn(
            Icon::FolderOpen,
            "Open indexed location",
            dark,
            Some(Message::NavigateTo(crate::format::parent_virtual_path(
                &path
            )))
        ),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

/// Floating context menu overlay shown when right-clicking or clicking `⋮` on an entry.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn context_menu_overlay<'a>(
    entry: &'a ExplorerEntry,
    archive_targets: &[ExplorerEntry],
    can_modify: bool,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut items = column![
        container(
            row![
                file_icon_tile(&entry.name, entry.is_dir, &entry.kind_label, 22.0, dark),
                text(&entry.name).size(FS_SMALL).color(t.text_primary),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10]),
        h_divider(dark),
    ]
    .spacing(2);

    let menu_btn = |ic: Icon, label: &'static str, msg: Message, danger: bool| {
        let fg = if danger { t.danger } else { t.text_primary };
        button(
            row![
                icons::icon(
                    ic,
                    ICON_SM,
                    if danger { t.danger } else { t.text_secondary }
                ),
                text(label).size(FS_SMALL).color(fg),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([7, 10])
        .style(theme::btn_row(dark, false, R_SM))
        .on_press(msg)
    };

    if entry.is_dir {
        items = items.push(menu_btn(
            Icon::FolderOpen,
            "Open Folder",
            Message::NavigateTo(entry.virtual_path.clone()),
            false,
        ));
        items = items.push(menu_btn(
            Icon::Plus,
            "Open in New Tab",
            Message::OpenEntryInNewTab(entry.virtual_path.clone()),
            false,
        ));
        items = items.push(menu_btn(
            Icon::Pin,
            "Pin / Unpin Favorite",
            Message::ToggleFavorite(entry.virtual_path.clone()),
            false,
        ));
    } else {
        items = items.push(menu_btn(
            Icon::ExternalLink,
            "Open with Default App",
            Message::OpenInSystem(entry.virtual_path.clone()),
            false,
        ));
        items = items.push(menu_btn(
            Icon::Eye,
            "Inspect / Preview",
            Message::RequestPreview(entry.clone()),
            false,
        ));
        if entry.kind_label == "file" {
            items = items.push(menu_btn(
                Icon::Search,
                "Find duplicates",
                Message::FindFileCopies(entry.virtual_path.clone()),
                false,
            ));
            items = items.push(menu_btn(
                Icon::Copy,
                "Manage copies",
                Message::ManageFileCopies(entry.virtual_path.clone()),
                false,
            ));
        }
        if drivequilt_archive::is_supported_archive(std::path::Path::new(&entry.name)) {
            items = items.push(menu_btn(
                Icon::Eye,
                "Browse Archive Contents",
                Message::OpenArchiveBrowser(entry.virtual_path.clone()),
                false,
            ));
            items = items.push(menu_btn(
                Icon::FolderOpen,
                "Extract Archive Here",
                Message::ExtractArchive(entry.virtual_path.clone()),
                false,
            ));
        }
        if crate::backend::is_streamable_media(&entry.name) {
            items = items.push(menu_btn(
                Icon::Play,
                "Stream / Play",
                Message::StartMediaStream(entry.virtual_path.clone()),
                false,
            ));
        }
        items = items.push(menu_btn(
            Icon::Download,
            "Download to Computer…",
            Message::QueueDownloadEntry(entry.clone()),
            false,
        ));
        items = items.push(menu_btn(
            Icon::Copy,
            "Queue Copy (in Details)",
            Message::ClickEntry(entry.clone()),
            false,
        ));
    }

    if entry.is_dir && can_modify {
        items = items.push(menu_btn(
            Icon::BarChart,
            "Calculate Folder Size",
            Message::AnalyzeFolderVirtual(entry.virtual_path.clone()),
            false,
        ));
    } else if !entry.is_dir {
        items = items.push(menu_btn(
            Icon::Shield,
            "Verify Checksum (BLAKE3)",
            Message::ComputeEntryHash(entry.virtual_path.clone()),
            false,
        ));
    }

    items = items.push(menu_btn(
        Icon::Copy,
        "Copy (Ctrl+C)",
        Message::ClipboardCopy(vec![entry.virtual_path.clone()]),
        false,
    ));
    if can_modify {
        items = items.push(menu_btn(
            Icon::MoveFile,
            "Cut (Ctrl+X)",
            Message::ClipboardCut(vec![entry.virtual_path.clone()]),
            false,
        ));
        items = items.push(menu_btn(
            Icon::FileArchive,
            "Compress to 7z",
            Message::CompressSelectedFormat(
                archive_targets.to_vec(),
                drivequilt_archive::ArchiveFormat::SevenZ,
            ),
            false,
        ));
        items = items.push(menu_btn(
            Icon::FileArchive,
            "Compress to tar.zst",
            Message::CompressSelectedFormat(
                archive_targets.to_vec(),
                drivequilt_archive::ArchiveFormat::TarZst,
            ),
            false,
        ));
    }

    items = items.push(menu_btn(
        Icon::Info,
        "Properties",
        Message::OpenProperties(entry.clone()),
        false,
    ));

    if can_modify {
        items = items.push(h_divider(dark));
        items = items.push(menu_btn(
            Icon::Trash,
            if entry.is_dir {
                "Delete Folder"
            } else {
                "Delete File"
            },
            Message::RequestDelete(vec![entry.clone()]),
            true,
        ));
    }

    let menu_card = container(items)
        .width(236)
        .padding(6)
        .style(theme::elevated_style(dark, R_LG));

    iced::widget::stack![
        mouse_area(
            container(space().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu),
        container(menu_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([120, 40])
            .align_x(Alignment::End)
            .align_y(iced::alignment::Vertical::Top),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Renders the independent right-hand pane for Dual-Pane Explorer mode.
#[allow(clippy::too_many_lines)]
fn build_secondary_pane(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let sp = &app.secondary_pane;
    let is_focused = app.active_pane == 1;

    let mut tab_row = row![].spacing(4).align_y(Alignment::Center);
    for (i, tab) in sp.tabs.iter().enumerate() {
        let active = i == sp.active_tab;
        let label = explorer_tab_label(&tab.path);
        tab_row = tab_row.push(
            container(
                row![
                    button(text(label).size(FS_MICRO).color(if active {
                        t.accent
                    } else {
                        t.text_secondary
                    }))
                    .padding([2, 6])
                    .style(theme::btn_ghost(dark, active))
                    .on_press(Message::SecondarySwitchTab(i)),
                    button(icons::icon(Icon::Close, 10.0, t.text_muted))
                        .padding([2, 3])
                        .style(theme::btn_ghost(dark, false))
                        .on_press(Message::SecondaryCloseTab(i)),
                ]
                .align_y(Alignment::Center),
            )
            .style(theme::flat_surface(
                if active {
                    t.accent_soft
                } else {
                    t.surface_elevated
                },
                t.border_subtle,
                R_SM,
            )),
        );
    }
    tab_row = tab_row.push(icon_btn(
        Icon::Plus,
        "New tab in right pane",
        dark,
        false,
        Some(Message::SecondaryNewTab),
    ));

    let nav_bar = row![
        icon_btn(
            Icon::ArrowLeft,
            "Back",
            dark,
            false,
            (!sp.nav_back.is_empty()).then_some(Message::SecondaryNavigateBack),
        ),
        icon_btn(
            Icon::ArrowRight,
            "Forward",
            dark,
            false,
            (!sp.nav_forward.is_empty()).then_some(Message::SecondaryNavigateForward),
        ),
        icon_btn(
            Icon::ArrowUp,
            "Parent",
            dark,
            false,
            (sp.current_path != "/").then_some(Message::SecondaryNavigateUp),
        ),
        icon_btn(
            Icon::Refresh,
            "Refresh right pane",
            dark,
            false,
            Some(Message::SecondaryRefresh),
        ),
        text(&sp.current_path)
            .size(FS_MICRO)
            .color(if is_focused {
                t.accent
            } else {
                t.text_secondary
            })
            .wrapping(text::Wrapping::None)
            .width(Length::Fill),
        text(format!("{} sel", sp.selected_paths.len()))
            .size(FS_MICRO)
            .color(t.text_muted),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let all_sel = !sp.entries.is_empty() && sp.selected_paths.len() == sp.entries.len();
    let header = container(
        row![
            checkbox(all_sel)
                .size(14)
                .style(theme::styled_checkbox(dark))
                .on_toggle(|_| Message::SecondarySelectAll),
            button(text("Name").size(FS_MICRO).color(t.text_muted))
                .width(Length::Fill)
                .padding([2, 4])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::SecondaryToggleSort(SortColumn::Name)),
            button(text("Size").size(FS_MICRO).color(t.text_muted))
                .width(72)
                .padding([2, 4])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::SecondaryToggleSort(SortColumn::Size)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::flat_surface(
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        0.0,
    ));

    let listing: Element<'_, Message> = if sp.loading {
        container(components::skeleton_rows(6, dark))
            .padding(8)
            .into()
    } else if sp.entries.is_empty() {
        container(text("Empty folder").size(FS_CAPTION).color(t.text_muted))
            .padding(16)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .into()
    } else {
        const SEC_ROW_H: f32 = 30.0;
        let total = sp.entries.len();
        let viewport_h = (app.window_height - 230.0).max(260.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let first_idx = ((sp.scroll_y / SEC_ROW_H).floor().max(0.0) as usize)
            .saturating_sub(OVERSCAN_ROWS)
            .min(total);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let visible_count = ((viewport_h / SEC_ROW_H).ceil() as usize) + OVERSCAN_ROWS * 2;
        let end_idx = (first_idx + visible_count).min(total);
        #[allow(clippy::cast_precision_loss)]
        let top_spacer_h = (first_idx as f32) * SEC_ROW_H;
        #[allow(clippy::cast_precision_loss)]
        let bot_spacer_h = ((total.saturating_sub(end_idx)) as f32) * SEC_ROW_H;

        let mut rows = Column::new().width(Length::Fill);
        if top_spacer_h > 0.0 {
            rows = rows.push(space().height(top_spacer_h));
        }
        for entry in &sp.entries[first_idx..end_idx] {
            let selected = sp.selected_paths.contains(&entry.virtual_path);
            let e_toggle = entry.clone();
            let e_click = entry.clone();
            rows = rows.push(
                container(
                    row![
                        checkbox(selected)
                            .size(14)
                            .style(theme::styled_checkbox(dark))
                            .on_toggle(move |_| Message::SecondaryToggleSelect(e_toggle.clone())),
                        button(
                            row![
                                file_icon_plain(
                                    &entry.name,
                                    entry.is_dir,
                                    &entry.kind_label,
                                    16.0,
                                    dark,
                                ),
                                text(&entry.name)
                                    .size(FS_CAPTION)
                                    .wrapping(text::Wrapping::None)
                                    .color(if selected { t.accent } else { t.text_primary })
                                    .width(Length::Fill),
                                text(if entry.is_dir {
                                    "—".to_owned()
                                } else {
                                    format_opt_bytes(entry.size_bytes)
                                })
                                .size(FS_MICRO)
                                .color(t.text_muted)
                                .width(68),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding([4, 4])
                        .style(theme::btn_ghost(dark, selected))
                        .on_press(Message::SecondaryClickEntry(e_click)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .height(SEC_ROW_H)
                .padding([1, 8]),
            );
        }
        if bot_spacer_h > 0.0 {
            rows = rows.push(space().height(bot_spacer_h));
        }
        scrollable(rows)
            .height(Length::Fill)
            .width(Length::Fill)
            .style(theme::styled_scrollable(dark))
            .on_scroll(Message::SecondaryScrolled)
            .into()
    };

    mouse_area(
        container(
            column![
                container(tab_row).padding([5, 8]),
                container(nav_bar).padding([0, 8]),
                h_divider(dark),
                header,
                h_divider(dark),
                listing,
            ]
            .spacing(2)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::pane_style(dark, is_focused)),
    )
    .on_press(Message::FocusPane(1))
    .into()
}
