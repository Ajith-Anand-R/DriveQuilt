//! Recent Files view grouped chronologically from real `SQLite` metadata.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::backend::RecentFileEntry;
use crate::components::{self, badge, card, file_icon_tile, h_divider, provider_pill};
use crate::format::{format_opt_bytes, format_relative_ms, now_epoch_ms};
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{self, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_SM, SP_LG, SP_MD, SP_SM};

/// Renders the Recent Files timeline screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let header = row![
        column![
            text("Recent Files").size(FS_TITLE).color(t.text_primary),
            text("Most recently modified files indexed across all connected storage providers.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(Icon::Refresh, "Index All", dark, Some(Message::IndexAll)),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let body: Element<'_, Message> = if app.recent_loading {
        card(components::skeleton_rows(8, dark), dark)
            .width(Length::Fill)
            .into()
    } else if app.recent_files.is_empty() {
        card(
            components::empty_state(
                Icon::Clock,
                "No recent files indexed yet",
                "Connect a storage provider and click Index All to build your cross-provider activity timeline.",
                Some(components::primary_btn(
                    Icon::Refresh,
                    "Index All Providers",
                    dark,
                    Some(Message::IndexAll),
                )),
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut today = Vec::new();
        let mut week = Vec::new();
        let mut earlier = Vec::new();
        for item in &app.recent_files {
            let ts = item.modified_at.unwrap_or(item.indexed_at);
            let age_s = (now_ms - ts) / 1000;
            if age_s < 86_400 {
                today.push(item);
            } else if age_s < 604_800 {
                week.push(item);
            } else {
                earlier.push(item);
            }
        }

        let mut sections = column![].spacing(SP_LG).width(Length::Fill);
        if !today.is_empty() {
            sections = sections.push(group_card(
                "Today & Last 24 Hours",
                &today,
                app,
                now_ms,
                dark,
            ));
        }
        if !week.is_empty() {
            sections = sections.push(group_card("Past 7 Days", &week, app, now_ms, dark));
        }
        if !earlier.is_empty() {
            sections = sections.push(group_card("Earlier", &earlier, app, now_ms, dark));
        }
        sections.into()
    };

    let recent_folders: Element<'_, Message> = {
        let history = app.folder_history.recent(8);
        if history.is_empty() {
            iced::widget::space().height(0).into()
        } else {
            let mut chips = row![].spacing(6);
            for item in history {
                let label = item
                    .path
                    .rsplit('/')
                    .find(|s| !s.is_empty())
                    .unwrap_or("All Files")
                    .to_owned();
                let target = item.path.clone();
                chips = chips.push(
                    button(
                        row![
                            crate::icons::icon(Icon::Folder, 12.0, t.accent),
                            text(format!("{label} ({})", item.visits))
                                .size(FS_MICRO)
                                .color(t.text_primary),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 9])
                    .style(theme::btn_ghost(dark, false))
                    .on_press(Message::NavigateTo(target)),
                );
            }
            card(
                column![
                    text("Recently Visited Folders (Glint FolderHistory)")
                        .size(FS_CAPTION)
                        .color(t.text_secondary),
                    chips.wrap(),
                ]
                .spacing(6),
                dark,
            )
            .width(Length::Fill)
            .into()
        }
    };

    components::slim_scroll(
        container(
            column![header, recent_folders, body]
                .spacing(SP_LG)
                .width(Length::Fill),
        )
        .padding([20, 24])
        .width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}

fn group_card<'a>(
    title: &'static str,
    items: &[&'a RecentFileEntry],
    app: &'a DriveQuiltApp,
    now_ms: i64,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut rows = column![
        row![
            text(title)
                .size(FS_CAPTION)
                .color(t.text_secondary)
                .width(Length::Fill),
            badge(
                format!("{} files", items.len()),
                t.text_muted,
                t.surface_subtle
            ),
        ]
        .align_y(Alignment::Center),
        h_divider(dark),
    ]
    .spacing(4);

    for f in items {
        let prov_kind = app
            .find_provider(&f.account_label)
            .map_or("local_fs", |p| p.kind.as_str());
        let vp = f.virtual_path.clone();
        rows = rows.push(
            button(
                row![
                    file_icon_tile(&f.name, false, "file", 30.0, dark),
                    column![
                        text(&f.name).size(FS_SMALL).color(t.text_primary),
                        text(&f.virtual_path).size(FS_MICRO).color(t.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                    if f.is_offline {
                        badge("Offline", t.warning, t.warning_soft)
                    } else {
                        provider_pill(&f.provider_name, prov_kind, dark)
                    },
                    text(format_opt_bytes(f.size_bytes))
                        .size(FS_CAPTION)
                        .color(t.text_secondary)
                        .width(86),
                    text(format_relative_ms(
                        f.modified_at.or(Some(f.indexed_at)),
                        now_ms
                    ))
                    .size(FS_CAPTION)
                    .color(t.text_muted)
                    .width(108),
                ]
                .spacing(SP_MD)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 8])
            .style(theme::btn_row(dark, false, R_SM))
            .on_press(Message::OpenSearchHit(vp)),
        );
    }

    card(rows, dark).width(Length::Fill).into()
}
