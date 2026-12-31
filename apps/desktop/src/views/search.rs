//! Global Search screen powered directly by `drivequilt_search` (`SQLite` FTS5).

use drivequilt_search::DEFAULT_PAGE_SIZE;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, file_icon_tile, h_divider, provider_pill};
use crate::format::format_opt_bytes;
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, ICON_SM, R_LG, R_SM, SP_MD, SP_SM,
};

const QUICK_FILTERS: [(&str, &str); 6] = [
    ("PDF Docs", "ext:pdf"),
    ("Images", "ext:png"),
    ("Large (>10 MB)", "size:>10MB"),
    ("Folders", "kind:dir"),
    ("Offline Cached", "offline:true"),
    ("Code (.rs)", "ext:rs"),
];

/// Renders the Global Search view.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = column![
        text("Global Search").size(FS_TITLE).color(t.text_primary),
        text("Instant cross-provider full-text search powered by your local SQLite FTS5 index.")
            .size(FS_SMALL)
            .color(t.text_muted),
    ]
    .spacing(2);

    let search_bar = container(
        row![
            icons::icon(Icon::Search, 16.0, t.text_muted),
            text_input(
                "Search filenames, paths, or combine filters (ext:pdf size:>10MB offline:true)…",
                &app.search_query,
            )
            .size(FS_SMALL)
            .padding([6, 4])
            .width(Length::Fill)
            .style(theme::borderless_input(dark))
            .on_input(Message::SearchQueryChanged)
            .on_submit(Message::RunSearch),
            components::primary_btn(Icon::Search, "Search", dark, Some(Message::RunSearch)),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .style(theme::card_style(dark));

    let mut chips = row![
        text("Filters:").size(FS_CAPTION).color(t.text_muted),
        button(text("Typo-Tolerant").size(FS_MICRO))
            .padding([5, 10])
            .style(theme::btn_chip(dark, app.search_typo_tolerant))
            .on_press(Message::ToggleSearchTypoTolerant),
        button(text("Content Search").size(FS_MICRO))
            .padding([5, 10])
            .style(theme::btn_chip(dark, app.search_content_mode))
            .on_press(Message::ToggleSearchContentMode),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    for (label, token) in QUICK_FILTERS {
        let active = app.search_query.contains(token);
        chips = chips.push(
            button(text(label).size(FS_MICRO))
                .padding([5, 10])
                .style(theme::btn_chip(dark, active))
                .on_press(Message::ApplySearchChip(token.to_owned())),
        );
    }

    let results: Element<'_, Message> = if app.search_loading {
        card(components::skeleton_rows(6, dark), dark)
            .width(Length::Fill)
            .into()
    } else if app.search_content_mode && !app.content_search_hits.is_empty() {
        let mut list = column![
            row![
                text(format!(
                    "{} content match(es)",
                    app.content_search_hits.len()
                ))
                .size(FS_CAPTION)
                .color(t.text_primary)
                .width(Length::Fill),
                badge("Pure-Rust memchr", t.accent, t.accent_soft),
            ]
            .align_y(Alignment::Center),
            h_divider(dark),
        ]
        .spacing(4);
        for hit in &app.content_search_hits {
            let name = hit
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            list = list.push(
                container(
                    column![
                        row![
                            text(name).size(FS_SMALL).color(t.text_primary),
                            badge(format!("Line {}", hit.line_number), t.info, t.info_soft),
                            space().width(Length::Fill),
                        ]
                        .spacing(SP_SM)
                        .align_y(Alignment::Center),
                        text(&hit.line_preview)
                            .size(FS_MICRO)
                            .font(iced::Font::MONOSPACE)
                            .color(t.text_secondary),
                    ]
                    .spacing(2),
                )
                .width(Length::Fill)
                .padding([6, 8])
                .style(theme::flat_surface(
                    t.surface_subtle,
                    t.border_subtle,
                    R_SM,
                )),
            );
        }
        card(list, dark).width(Length::Fill).into()
    } else if let Some(out) = &app.search_outcome {
        #[allow(clippy::cast_precision_loss)]
        let ms = out.elapsed_us as f64 / 1000.0;
        if out.hits.is_empty() {
            card(
                components::empty_state(
                    Icon::Search,
                    "No matching items found",
                    "Try fewer keywords, another extension filter, or run Index All Providers first.",
                    Some(components::secondary_btn(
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
            let mut list = column![
                row![
                    text(format!("{} result(s)", out.hits.len()))
                        .size(FS_CAPTION)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    badge(format!("{ms:.1} ms · FTS5"), t.accent, t.accent_soft),
                ]
                .align_y(Alignment::Center),
                h_divider(dark),
            ]
            .spacing(4);

            for hit in &out.hits {
                let is_dir = hit.entry_kind == "dir";
                let prov_kind = app
                    .find_provider(&hit.account_label)
                    .map_or("local_fs", |p| p.kind.as_str());
                let name = crate::format::basename(&hit.virtual_path).to_owned();
                let vp = hit.virtual_path.clone();
                list = list.push(
                    button(
                        row![
                            file_icon_tile(&name, is_dir, &hit.entry_kind, 28.0, dark),
                            column![
                                text(name).size(FS_SMALL).color(t.text_primary),
                                text(&hit.virtual_path).size(FS_MICRO).color(t.text_muted),
                            ]
                            .spacing(1)
                            .width(Length::Fill),
                            if hit.is_offline {
                                badge("Offline", t.warning, t.warning_soft)
                            } else {
                                provider_pill(&hit.account_label, prov_kind, dark)
                            },
                            text(format_opt_bytes(hit.size_bytes))
                                .size(FS_CAPTION)
                                .color(t.text_secondary)
                                .width(88),
                            icons::icon(Icon::ChevronRight, ICON_SM, t.text_muted),
                        ]
                        .spacing(SP_MD)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([6, 8])
                    .style(theme::btn_row(dark, false, R_SM))
                    .on_press(Message::OpenSearchHit(vp)),
                );
                if hit.entry_kind == "file" {
                    list = list.push(components::secondary_btn(
                        Icon::Search,
                        "Find duplicates",
                        dark,
                        Some(Message::FindIndexedFileCopies(hit.entry_id)),
                    ));
                    list = list.push(components::secondary_btn(
                        Icon::Copy,
                        "Manage copies",
                        dark,
                        Some(Message::ManageIndexedFileCopies(hit.entry_id)),
                    ));
                }
            }

            let mut pager = row![].spacing(SP_SM).align_y(Alignment::Center);
            if app.search_offset >= DEFAULT_PAGE_SIZE {
                pager = pager.push(components::secondary_btn(
                    Icon::ChevronLeft,
                    "Previous",
                    dark,
                    Some(Message::SearchPageOffset(
                        app.search_offset - DEFAULT_PAGE_SIZE,
                    )),
                ));
            }
            pager = pager.push(space().width(Length::Fill));
            if out.has_more {
                pager = pager.push(components::secondary_btn(
                    Icon::ChevronRight,
                    "Next Page",
                    dark,
                    Some(Message::SearchPageOffset(
                        app.search_offset + DEFAULT_PAGE_SIZE,
                    )),
                ));
            }

            column![card(list, dark).width(Length::Fill), pager,]
                .spacing(SP_MD)
                .into()
        }
    } else {
        container(components::empty_state(
            Icon::Search,
            "Search across all connected storage",
            "Find files instantaneously even when cloud drives or external disks are offline. Click a filter chip above or press Enter to search.",
            None,
            dark,
        ))
        .width(Length::Fill)
        .style(theme::flat_surface(t.surface, t.border_subtle, R_LG))
        .into()
    };

    components::slim_scroll(
        container(
            column![header, search_bar, chips, results]
                .spacing(SP_MD)
                .width(Length::Fill),
        )
        .padding([20, 24])
        .width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}
