//! Full-page native Recycle Bin view powered by vendored MIT-licensed `RustyFiles`
//! (`rf_win_ops::recycle` + `rf_win_ops::fastdelete`).
//!
//! Matches reference #7 layout: top command toolbar (`Restore`, `Delete permanently`,
//! `Empty Recycle Bin`, item count + total size, `Group by`, `Search the bin`, `Refresh`),
//! full-width selectable table with `Name`, `Original location`, `Date deleted`, and `Size`.

use std::collections::BTreeMap;

use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length};

use drivequilt_native_ops::RecycleItem;

use crate::components::{self, h_divider, icon_btn};
use crate::format::{format_bytes, format_epoch_ms};
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, R_PILL, R_SM, SP_MD, SP_SM,
    TOOLBAR_HEIGHT,
};

/// Grouping mode for the full-page Recycle Bin view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RecycleGroupBy {
    #[default]
    None,
    OriginalFolder,
    DateDeleted,
}

impl RecycleGroupBy {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::None => "Group: None",
            Self::OriginalFolder => "Group: Folder",
            Self::DateDeleted => "Group: Date",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::None => Self::OriginalFolder,
            Self::OriginalFolder => Self::DateDeleted,
            Self::DateDeleted => Self::None,
        }
    }
}

/// State for the full-page Recycle Bin screen.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecycleBinState {
    pub(crate) open: bool,
    pub(crate) drive_label: String,
    pub(crate) loading: bool,
    pub(crate) items: Vec<RecycleItem>,
    pub(crate) selected_info_path: Option<std::path::PathBuf>,
    pub(crate) search: String,
    pub(crate) group_by: RecycleGroupBy,
    pub(crate) error: Option<String>,
}

/// Renders the full-page native Recycle Bin screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let st = &app.recycle_bin;

    let query = st.search.trim().to_ascii_lowercase();
    let filtered: Vec<&RecycleItem> = st
        .items
        .iter()
        .filter(|it| {
            if query.is_empty() {
                return true;
            }
            let p = it.original_path.to_string_lossy().to_ascii_lowercase();
            p.contains(&query)
        })
        .collect();

    let total_bytes: u64 = filtered.iter().map(|i| i.size_bytes).sum();
    let selected_item = st
        .selected_info_path
        .as_ref()
        .and_then(|sel| st.items.iter().find(|i| &i.info_path == sel).cloned());

    // Top Recycle Bin command bar (matching reference #7)
    let toolbar = container(
        row![
            components::secondary_btn(
                Icon::Retry,
                "Restore",
                dark,
                selected_item.clone().map(Message::RestoreRecycleItem),
            ),
            components::danger_btn(
                Icon::Trash,
                "Delete permanently",
                dark,
                false,
                selected_item.map(Message::RequestDeleteRecycleItem),
            ),
            components::secondary_btn(
                Icon::Trash,
                "Empty Recycle Bin",
                dark,
                (!st.items.is_empty()).then_some(Message::RequestEmptyRecycleBin),
            ),
            text(format!(
                "{} items · {}",
                filtered.len(),
                format_bytes(total_bytes)
            ))
            .size(FS_CAPTION)
            .color(t.text_muted),
            space().width(Length::Fill),
            button(
                row![
                    icons::icon(Icon::Layers, 14.0, t.text_secondary),
                    text(st.group_by.label())
                        .size(FS_CAPTION)
                        .color(t.text_secondary),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([6, 12])
            .style(theme::btn_ghost(dark, st.group_by != RecycleGroupBy::None))
            .on_press(Message::CycleRecycleGroupBy),
            container(
                row![
                    icons::icon(Icon::Search, 14.0, t.text_muted),
                    text_input("Search the bin", &st.search)
                        .size(FS_CAPTION)
                        .padding([4, 2])
                        .style(theme::borderless_input(dark))
                        .on_input(Message::RecycleSearchInput),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(220)
            .padding([2, 12])
            .style(theme::flat_surface(t.input_bg, t.border_default, R_PILL)),
            icon_btn(
                Icon::Refresh,
                "Refresh Recycle Bin",
                dark,
                false,
                Some(Message::OpenRecycleBin),
            ),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
    )
    .height(TOOLBAR_HEIGHT + 4.0)
    .width(Length::Fill)
    .padding([0, 14])
    .style(theme::flat_surface(t.topbar_bg, Color::TRANSPARENT, 0.0));

    // Table header row
    let col_header = container(
        row![
            text("Name")
                .size(FS_CAPTION)
                .color(t.text_muted)
                .width(Length::FillPortion(5)),
            text("Original location")
                .size(FS_CAPTION)
                .color(t.text_muted)
                .width(Length::FillPortion(5)),
            text("Date deleted")
                .size(FS_CAPTION)
                .color(t.text_muted)
                .width(Length::Fixed(156.0)),
            text("Size")
                .size(FS_CAPTION)
                .color(t.text_muted)
                .width(Length::Fixed(104.0)),
            space().width(Length::Fixed(92.0)),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .width(Length::Fill)
    .style(theme::flat_surface(
        t.surface_subtle,
        Color::TRANSPARENT,
        0.0,
    ));

    // Body content
    let body: Element<'_, Message> = if st.loading {
        container(components::skeleton_rows(10, dark))
            .padding([12, 16])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else if let Some(ref err) = st.error {
        container(components::callout_banner(
            Icon::AlertTriangle,
            err,
            t.danger,
            t.danger_soft,
        ))
        .padding([16, 20])
        .into()
    } else if filtered.is_empty() {
        components::empty_state(
            Icon::Trash,
            if st.items.is_empty() {
                "Recycle Bin is empty"
            } else {
                "No matching recycled items"
            },
            if st.items.is_empty() {
                "Deleted local files appear here so you can restore them safely without overwriting existing files."
            } else {
                "Try clearing your search filter."
            },
            None,
            dark,
        )
    } else {
        let mut list = column![].spacing(1).width(Length::Fill);

        match st.group_by {
            RecycleGroupBy::None => {
                for item in filtered.iter().take(400) {
                    list = list.push(recycle_row(
                        item,
                        st.selected_info_path.as_ref() == Some(&item.info_path),
                        dark,
                    ));
                }
            }
            RecycleGroupBy::OriginalFolder => {
                let mut groups: BTreeMap<String, Vec<&RecycleItem>> = BTreeMap::new();
                for item in &filtered {
                    let parent = item
                        .original_path
                        .parent()
                        .map_or_else(|| "Other".to_owned(), |p| p.display().to_string());
                    groups.entry(parent).or_default().push(item);
                }
                for (folder, items) in groups {
                    list = list.push(group_header(folder, items.len(), dark));
                    for item in items.into_iter().take(120) {
                        list = list.push(recycle_row(
                            item,
                            st.selected_info_path.as_ref() == Some(&item.info_path),
                            dark,
                        ));
                    }
                }
            }
            RecycleGroupBy::DateDeleted => {
                let mut groups: BTreeMap<String, Vec<&RecycleItem>> = BTreeMap::new();
                for item in &filtered {
                    let day = format_epoch_ms(item.deleted_at_ms)
                        .split(' ')
                        .next()
                        .unwrap_or("Unknown")
                        .to_owned();
                    groups.entry(day).or_default().push(item);
                }
                for (day, items) in groups.into_iter().rev() {
                    list = list.push(group_header(day, items.len(), dark));
                    for item in items.into_iter().take(120) {
                        list = list.push(recycle_row(
                            item,
                            st.selected_info_path.as_ref() == Some(&item.info_path),
                            dark,
                        ));
                    }
                }
            }
        }

        if filtered.len() > 400 {
            list = list.push(
                container(
                    text(format!(
                        "Showing first 400 of {} items. Use search to narrow results.",
                        filtered.len()
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                )
                .padding([10, 16]),
            );
        }

        components::slim_scroll(list, dark)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    let heading_strip = container(
        row![
            icons::icon(Icon::Trash, 18.0, t.accent),
            text("Recycle Bin").size(FS_TITLE).color(t.text_primary),
            text(if st.drive_label.is_empty() {
                "Local drive".to_owned()
            } else {
                format!("on {}", st.drive_label)
            })
            .size(FS_SMALL)
            .color(t.text_muted),
            space().width(Length::Fill),
            text("No silent overwrites on restore")
                .size(FS_MICRO)
                .color(t.text_muted),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([10, 16]);

    column![
        heading_strip,
        h_divider(dark),
        toolbar,
        h_divider(dark),
        col_header,
        h_divider(dark),
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::flat_surface(t.window_bg, Color::TRANSPARENT, 0.0)),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn group_header<'a>(label: String, count: usize, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    container(
        row![
            text(label).size(FS_CAPTION).color(t.accent),
            text(format!("{count}")).size(FS_MICRO).color(t.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .width(Length::Fill)
    .style(theme::flat_surface(t.surface, Color::TRANSPARENT, 0.0))
    .into()
}

fn recycle_row(item: &RecycleItem, selected: bool, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let name = item.original_path.file_name().map_or_else(
        || item.original_path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let parent = item
        .original_path
        .parent()
        .map_or_else(String::new, |p| p.display().to_string());
    let ic = components::file_icon_plain(&name, false, "file", 17.0, dark);

    let r = row![
        row![
            ic,
            text(name)
                .size(FS_BODY)
                .color(t.text_primary)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(5)),
        text(parent)
            .size(FS_SMALL)
            .color(t.text_secondary)
            .wrapping(text::Wrapping::None)
            .width(Length::FillPortion(5)),
        text(format_epoch_ms(item.deleted_at_ms))
            .size(FS_CAPTION)
            .color(t.text_muted)
            .width(Length::Fixed(156.0)),
        text(format_bytes(item.size_bytes))
            .size(FS_CAPTION)
            .color(t.text_secondary)
            .width(Length::Fixed(104.0)),
        row![
            button(text("Restore").size(FS_CAPTION))
                .padding([4, 10])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::RestoreRecycleItem(item.clone())),
        ]
        .width(Length::Fixed(92.0))
        .align_y(Alignment::Center),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    button(container(r).padding([6, 12]).width(Length::Fill))
        .width(Length::Fill)
        .padding([0, 4])
        .style(theme::btn_nav(dark, selected))
        .on_press(Message::SelectRecycleItem(item.info_path.clone()))
        .into()
}

/// Kept as a clean non-blocking stub only if referenced elsewhere; Recycle Bin is now full-page.
#[allow(dead_code)]
pub(crate) fn _unused_modal_style() -> (f32, f32, f32) {
    (R_MD, R_SM, SP_MD)
}
