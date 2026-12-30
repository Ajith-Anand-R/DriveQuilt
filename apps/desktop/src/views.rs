//! Declarative `Iced` views for `DriveQuilt` Desktop:
//! Sidebar shell + Dashboard, Unified Explorer, Global Search, Transfers, and Accounts.

use drivequilt_metadata::{TransferJobState, TransferOpKind};
use drivequilt_search::DEFAULT_PAGE_SIZE;
use iced::widget::{
    Column, Row, button, checkbox, column, container, row, rule, scrollable, text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use crate::format::{format_bytes, format_epoch_ms, format_opt_bytes, short_id};
use crate::state::{DriveQuiltApp, Message, NavTab};
use crate::theme;

/// Renders the entire `DriveQuilt` desktop window.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp) -> Element<'_, Message> {
    let dark = app.dark_mode;
    let sidebar = build_sidebar(app, dark);
    let content: Element<'_, Message> = match app.active_tab {
        NavTab::Dashboard => view_dashboard(app, dark),
        NavTab::Explorer => view_explorer(app, dark),
        NavTab::Search => view_search(app, dark),
        NavTab::Transfers => view_transfers(app, dark),
        NavTab::Accounts => view_accounts(app, dark),
    };

    let status_color = if app.status_is_error {
        Color::from_rgb8(0xEF, 0x44, 0x44)
    } else {
        theme::muted_text(dark)
    };
    let footer = container(
        row![
            text(if app.busy {
                "● Busy  "
            } else {
                "● Ready  "
            })
            .size(12)
            .color(if app.busy {
                Color::from_rgb8(0xF5, 0x9E, 0x0B)
            } else {
                Color::from_rgb8(0x22, 0xC5, 0x5E)
            }),
            text(&app.status_message).size(12).color(status_color),
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([6, 16]))
    .width(Length::Fill);

    let main_pane = column![
        container(content)
            .padding(20)
            .width(Length::Fill)
            .height(Length::Fill),
        rule::horizontal(1),
        footer,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    row![sidebar, main_pane].into()
}

fn build_sidebar(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let nav_items = [
        (NavTab::Dashboard, "Dashboard"),
        (NavTab::Explorer, "Explorer"),
        (NavTab::Search, "Global Search"),
        (NavTab::Transfers, "Transfers"),
        (NavTab::Accounts, "Accounts"),
    ];

    let mut list = column![
        text("DriveQuilt").size(22),
        text("One App. All Your Storage.")
            .size(11)
            .color(theme::muted_text(dark)),
        rule::horizontal(1),
    ]
    .spacing(8);

    for (tab, label) in nav_items {
        let is_active = app.active_tab == tab;
        let btn = button(text(label).size(14))
            .width(Length::Fill)
            .padding([9, 12])
            .style(if is_active {
                button::primary
            } else {
                button::text
            })
            .on_press(Message::SwitchTab(tab));
        list = list.push(btn);
    }

    let bottom = column![
        rule::horizontal(1),
        button(text("Refresh All").size(13))
            .width(Length::Fill)
            .on_press(Message::RefreshAll),
        button(text(if dark { "Light Theme" } else { "Dark Theme" }).size(13))
            .width(Length::Fill)
            .style(button::secondary)
            .on_press(Message::ToggleTheme),
    ]
    .spacing(8);

    let col = column![list, container(text("")).height(Length::Fill), bottom,]
        .width(210)
        .height(Length::Fill)
        .padding(16);

    container(col)
        .style(move |_| container::Style {
            background: Some(Background::Color(theme::card_bg(dark))),
            border: Border {
                color: theme::border_color(dark),
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        })
        .height(Length::Fill)
        .into()
}

fn card<'a>(
    content: impl Into<Element<'a, Message>>,
    dark: bool,
) -> container::Container<'a, Message> {
    container(content)
        .padding(16)
        .style(move |_| container::Style {
            background: Some(Background::Color(theme::card_bg(dark))),
            border: Border {
                color: theme::border_color(dark),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        })
}

fn view_dashboard(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let header = row![
        text("Storage Dashboard").size(24),
        container(text("")).width(Length::Fill),
        button("Index All Providers").on_press(Message::IndexAll),
        button("Add Account")
            .style(button::secondary)
            .on_press(Message::SwitchTab(NavTab::Accounts)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let Some(snap) = &app.dashboard else {
        return column![header, text("Loading dashboard metrics…")]
            .spacing(16)
            .into();
    };

    let kpis = build_dashboard_kpis(snap, dark);
    let list = build_provider_cards(snap, dark);

    column![
        header,
        kpis,
        text("Connected Storage").size(16),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(16)
    .into()
}

fn build_dashboard_kpis(
    snap: &crate::backend::DashboardSnapshot,
    dark: bool,
) -> Element<'_, Message> {
    let indexed_entries = snap.db_stats.as_ref().map_or(0, |s| s.total_entries);
    let dup_groups = snap
        .db_stats
        .as_ref()
        .map_or(0, |s| s.duplicate_size_groups);
    let est_note = if snap.is_incomplete_estimate {
        "Incomplete estimate"
    } else {
        "Exact reported sum"
    };

    row![
        card(
            column![
                text("Providers").size(12).color(theme::muted_text(dark)),
                text(format!("{}", snap.providers.len())).size(24),
                text(if snap.vault_available {
                    "OS keyring ready"
                } else {
                    "Keyring unavailable"
                })
                .size(11)
                .color(theme::muted_text(dark)),
            ]
            .spacing(4),
            dark,
        )
        .width(Length::Fill),
        card(
            column![
                text("Available Space")
                    .size(12)
                    .color(theme::muted_text(dark)),
                text(format_bytes(snap.estimated_available_bytes)).size(24),
                text(est_note).size(11).color(theme::muted_text(dark)),
            ]
            .spacing(4),
            dark,
        )
        .width(Length::Fill),
        card(
            column![
                text("Indexed Files")
                    .size(12)
                    .color(theme::muted_text(dark)),
                text(format!("{indexed_entries}")).size(24),
                text(format!("{dup_groups} duplicate-size groups"))
                    .size(11)
                    .color(theme::muted_text(dark)),
            ]
            .spacing(4),
            dark,
        )
        .width(Length::Fill),
    ]
    .spacing(12)
    .into()
}

fn build_provider_cards(
    snap: &crate::backend::DashboardSnapshot,
    dark: bool,
) -> Column<'_, Message> {
    let mut list = Column::new().spacing(8);
    if snap.providers.is_empty() {
        return list.push(
            card(
                column![
                    text("No storage providers configured yet.").size(16),
                    text("Add a local folder, Google Drive account, or WebDAV / Alpha Cloud server in Accounts.")
                        .size(13)
                        .color(theme::muted_text(dark)),
                ]
                .spacing(6),
                dark,
            )
            .width(Length::Fill),
        );
    }
    for p in &snap.providers {
        let badge_color = if p.is_online {
            Color::from_rgb8(0x22, 0xC5, 0x5E)
        } else {
            Color::from_rgb8(0xF5, 0x9E, 0x0B)
        };
        let suffix = if p.is_shared { " (shared)" } else { "" };
        let quota_line = format!(
            "{} used / {} total{suffix}",
            format_opt_bytes(p.used_bytes),
            format_opt_bytes(p.total_bytes)
        );
        list = list.push(
            card(
                row![
                    column![
                        row![
                            text(&p.name).size(15),
                            text(format!("({})", p.kind))
                                .size(12)
                                .color(theme::muted_text(dark)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(&p.location).size(12).color(theme::muted_text(dark)),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    column![
                        text(&p.health).size(12).color(badge_color),
                        text(quota_line).size(12).color(theme::muted_text(dark)),
                    ]
                    .align_x(Alignment::End),
                    button("Browse")
                        .style(button::secondary)
                        .on_press(Message::NavigateTo(format!("/{}", p.id))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                dark,
            )
            .width(Length::Fill),
        );
    }
    list
}

fn view_explorer(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let offline_badge: Element<'_, Message> = if app.explorer_offline {
        text("[OFFLINE CACHE]")
            .size(12)
            .color(Color::from_rgb8(0xF5, 0x9E, 0x0B))
            .into()
    } else {
        text("").into()
    };

    let toolbar = row![
        button("Up")
            .style(button::secondary)
            .on_press(Message::NavigateUp),
        text(&app.current_path).size(16).width(Length::Fill),
        offline_badge,
        text_input("New folder name", &app.new_dir_name)
            .width(180)
            .on_input(Message::NewDirInput)
            .on_submit(Message::CreateDir),
        button("Create Folder").on_press(Message::CreateDir),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let confirm_bar: Element<'_, Message> = if let Some(pending) = &app.pending_delete {
        card(
            row![
                text(format!(
                    "Confirm permanent delete of '{}'?",
                    pending.virtual_path
                ))
                .size(13)
                .width(Length::Fill),
                button("Cancel")
                    .style(button::secondary)
                    .on_press(Message::CancelDelete),
                button("Confirm Delete")
                    .style(button::danger)
                    .on_press(Message::ConfirmDelete),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            dark,
        )
        .into()
    } else {
        column![].into()
    };

    let list = build_explorer_list(app, dark);
    let inspector = build_explorer_inspector(app, dark);

    column![
        text("Unified File Explorer").size(24),
        toolbar,
        confirm_bar,
        scrollable(list).height(Length::Fill),
        inspector,
    ]
    .spacing(12)
    .into()
}

fn build_explorer_list(app: &DriveQuiltApp, dark: bool) -> Column<'_, Message> {
    let mut list = Column::new().spacing(4);
    if app.explorer_entries.is_empty() {
        return list.push(
            text("Directory is empty.")
                .size(13)
                .color(theme::muted_text(dark)),
        );
    }
    for entry in &app.explorer_entries {
        let tag = if entry.is_dir { "[DIR]" } else { "[FILE]" };
        let click_msg = if entry.is_dir {
            Message::NavigateTo(entry.virtual_path.clone())
        } else {
            Message::SelectEntry(entry.clone())
        };
        let row_btn = button(
            row![
                text(tag).size(12).width(58).color(theme::muted_text(dark)),
                text(&entry.name).size(14).width(Length::Fill),
                text(format_opt_bytes(entry.size_bytes)).size(12).width(96),
                text(format_epoch_ms(entry.modified_at))
                    .size(12)
                    .width(130)
                    .color(theme::muted_text(dark)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .style(button::text)
        .on_press(click_msg);

        let mut row_items = Row::new()
            .push(row_btn)
            .spacing(6)
            .align_y(Alignment::Center);
        if app.current_path != "/" {
            row_items = row_items.push(
                button("Delete")
                    .style(button::danger)
                    .on_press(Message::RequestDelete(entry.clone())),
            );
        }
        list = list.push(row_items);
    }
    list
}

fn build_explorer_inspector(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let Some(sel) = &app.selected_entry else {
        return column![].into();
    };
    card(
        column![
            row![
                text(&sel.name).size(15).width(Length::Fill),
                button("Close")
                    .style(button::text)
                    .on_press(Message::ClearSelection),
            ]
            .align_y(Alignment::Center),
            text(format!("Path: {}", sel.virtual_path))
                .size(12)
                .color(theme::muted_text(dark)),
            text(format!(
                "Size: {}   Kind: {}   Modified: {}",
                format_opt_bytes(sel.size_bytes),
                sel.kind_label,
                format_epoch_ms(sel.modified_at)
            ))
            .size(12),
            row![
                text_input("Destination virtual path", &app.transfer_dst_input)
                    .width(Length::Fill)
                    .on_input(Message::TransferDstInput),
                button("Queue Copy").on_press(Message::QueueSelected(TransferOpKind::Copy)),
                button("Queue Safe Move")
                    .style(button::secondary)
                    .on_press(Message::QueueSelected(TransferOpKind::Move)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8),
        dark,
    )
    .into()
}

fn view_search(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let search_bar = row![
        text_input(
            "Search files (supports ext:pdf account:personal size:>10MB offline:true)…",
            &app.search_query,
        )
        .width(Length::Fill)
        .on_input(Message::SearchQueryChanged)
        .on_submit(Message::RunSearch),
        button("Search").on_press(Message::RunSearch),
    ]
    .spacing(8);

    let mut body = Column::new().spacing(6);
    let mut pager: Element<'_, Message> = row![].into();
    if let Some(out) = &app.search_outcome {
        let ms = out.elapsed_us / 1000;
        body = body.push(
            text(format!(
                "{} hit(s) — {} ms (SQLite FTS5)",
                out.hits.len(),
                ms
            ))
            .size(12)
            .color(theme::muted_text(dark)),
        );
        for hit in &out.hits {
            let offline_txt = if hit.is_offline { " [offline]" } else { "" };
            body = body.push(
                button(
                    row![
                        text(&hit.entry_kind)
                            .size(11)
                            .width(68)
                            .color(theme::muted_text(dark)),
                        text(format!("{}{}", hit.virtual_path, offline_txt))
                            .size(13)
                            .width(Length::Fill),
                        text(format_opt_bytes(hit.size_bytes)).size(12).width(96),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .style(button::text)
                .on_press(Message::OpenSearchHit(hit.virtual_path.clone())),
            );
        }
        let mut p = Row::new().spacing(8);
        if app.search_offset >= DEFAULT_PAGE_SIZE {
            p = p.push(button("Previous").style(button::secondary).on_press(
                Message::SearchPageOffset(app.search_offset - DEFAULT_PAGE_SIZE),
            ));
        }
        if out.has_more {
            p = p.push(button("Next Page").style(button::secondary).on_press(
                Message::SearchPageOffset(app.search_offset + DEFAULT_PAGE_SIZE),
            ));
        }
        pager = p.into();
    } else {
        body = body.push(
            text("Run a query above or click 'Index All Providers' on the Dashboard first.")
                .size(13)
                .color(theme::muted_text(dark)),
        );
    }

    column![
        text("Global Search").size(24),
        search_bar,
        scrollable(body).height(Length::Fill),
        pager,
    ]
    .spacing(12)
    .into()
}

fn view_transfers(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let header = row![
        text("Transfer Manager").size(24).width(Length::Fill),
        button("Run Queue").on_press(Message::RunTransferQueue),
        button("Refresh")
            .style(button::secondary)
            .on_press(Message::RefreshTransfers),
        button("Clear Finished")
            .style(button::danger)
            .on_press(Message::ClearFinishedTransfers),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut list = Column::new().spacing(8);
    if app.transfers.is_empty() {
        list = list.push(
            card(
                text("Transfer queue is empty. Queue a copy or safe move from Explorer.")
                    .size(13)
                    .color(theme::muted_text(dark)),
                dark,
            )
            .width(Length::Fill),
        );
    } else {
        for job in &app.transfers {
            let mut controls = Row::new().spacing(6);
            match job.state {
                TransferJobState::Queued | TransferJobState::Running => {
                    controls = controls.push(button("Pause").style(button::secondary).on_press(
                        Message::ControlTransfer(job.id.clone(), TransferJobState::Paused),
                    ));
                    controls = controls.push(button("Cancel").style(button::danger).on_press(
                        Message::ControlTransfer(job.id.clone(), TransferJobState::Cancelled),
                    ));
                }
                TransferJobState::Paused => {
                    controls = controls.push(button("Resume").on_press(Message::ControlTransfer(
                        job.id.clone(),
                        TransferJobState::Queued,
                    )));
                    controls = controls.push(button("Cancel").style(button::danger).on_press(
                        Message::ControlTransfer(job.id.clone(), TransferJobState::Cancelled),
                    ));
                }
                TransferJobState::Failed | TransferJobState::Cancelled => {
                    controls = controls.push(button("Retry").on_press(Message::ControlTransfer(
                        job.id.clone(),
                        TransferJobState::Queued,
                    )));
                }
                TransferJobState::Completed | TransferJobState::Verifying => {}
            }

            let detail = format!(
                "{} -> {}  ({} / {}, retries={})",
                job.src_locator,
                job.dst_locator,
                format_bytes(job.transferred_bytes),
                format_opt_bytes(job.total_bytes),
                job.retry_count
            );
            let mut card_col = column![
                row![
                    text(format!(
                        "{}  [{} — {}]",
                        short_id(&job.id),
                        job.op_kind.as_str(),
                        job.state.as_str()
                    ))
                    .size(14)
                    .width(Length::Fill),
                    controls,
                ]
                .align_y(Alignment::Center),
                text(detail).size(12).color(theme::muted_text(dark)),
            ]
            .spacing(4);
            if let Some(err) = &job.error_message {
                card_col =
                    card_col.push(text(err).size(12).color(Color::from_rgb8(0xEF, 0x44, 0x44)));
            }
            list = list.push(card(card_col, dark).width(Length::Fill));
        }
    }

    column![header, scrollable(list).height(Length::Fill)]
        .spacing(14)
        .into()
}

fn view_accounts(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let add_local = card(
        column![
            text("Add Local Storage Folder").size(16),
            row![
                text_input("slug id (e.g. docs)", &app.add_local_id)
                    .width(180)
                    .on_input(Message::LocalIdInput),
                text_input("Display name", &app.add_local_name)
                    .width(Length::Fill)
                    .on_input(Message::LocalNameInput),
            ]
            .spacing(8),
            row![
                text_input("Folder path", &app.add_local_path)
                    .width(Length::Fill)
                    .on_input(Message::LocalPathInput),
                button("Browse…")
                    .style(button::secondary)
                    .on_press(Message::BrowseLocalFolder),
                button("Add Local").on_press(Message::AddLocalProvider),
            ]
            .spacing(8),
        ]
        .spacing(8),
        dark,
    )
    .width(Length::Fill);

    let add_gdrive = card(
        column![
            text("Add Google Drive Account (BYO Desktop OAuth)").size(16),
            row![
                text_input("slug id (e.g. personal)", &app.add_gdrive_id)
                    .width(180)
                    .on_input(Message::GdriveIdInput),
                text_input("Display name", &app.add_gdrive_name)
                    .width(Length::Fill)
                    .on_input(Message::GdriveNameInput),
                button("Add Account").on_press(Message::AddGdriveAccount),
            ]
            .spacing(8),
            checkbox(app.add_gdrive_full)
                .label("Request full Drive access (default off: restricted drive.file scope)")
                .on_toggle(Message::GdriveFullAccessToggled),
            text("After adding, run `drivequilt auth configure` once and `drivequilt provider login <id>` to authorize via your browser. Tokens are stored strictly in your OS credential vault.")
                .size(11)
                .color(theme::muted_text(dark)),
        ]
        .spacing(8),
        dark,
    )
    .width(Length::Fill);

    let mut existing = Column::new().spacing(8);
    if let Some(snap) = &app.dashboard {
        for p in &snap.providers {
            existing = existing.push(
                card(
                    row![
                        column![
                            text(format!("{} — {} ({})", p.id, p.name, p.kind)).size(14),
                            text(&p.location).size(12).color(theme::muted_text(dark)),
                        ]
                        .width(Length::Fill),
                        button("Remove")
                            .style(button::danger)
                            .on_press(Message::RemoveProvider(p.id.clone())),
                    ]
                    .align_y(Alignment::Center),
                    dark,
                )
                .width(Length::Fill),
            );
        }
    }

    column![
        text("Accounts & Settings").size(24),
        add_local,
        add_gdrive,
        text("Configured Providers (removing never deletes remote/local files)").size(15),
        scrollable(existing).height(Length::Fill),
    ]
    .spacing(12)
    .into()
}
