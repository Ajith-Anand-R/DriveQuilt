//! Native Recycle Bin viewer & restore modal powered by vendored MIT-licensed
//! `RustyFiles` (`rf_win_ops::recycle::parse_info_record`).

use iced::widget::{column, container, mouse_area, row, space, stack, text};
use iced::{Alignment, Element, Length};

use drivequilt_native_ops::RecycleItem;

use crate::components::{self, h_divider};
use crate::format::{format_bytes, format_relative_ms, now_epoch_ms};
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{self, FS_CAPTION, FS_MICRO, FS_SMALL, R_LG, SP_MD, SP_SM};

/// State for the Recycle Bin modal.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecycleBinState {
    pub(crate) open: bool,
    pub(crate) drive_label: String,
    pub(crate) loading: bool,
    pub(crate) items: Vec<RecycleItem>,
    pub(crate) error: Option<String>,
}

/// Renders the floating Recycle Bin modal overlay.
#[must_use]
pub(crate) fn modal_overlay(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let st = &app.recycle_bin;
    let now_ms = now_epoch_ms();

    let header = components::modal_header(
        Icon::Trash,
        "Recycle Bin",
        format!(
            "Recoverable items on {} (no silent overwrites on restore)",
            if st.drive_label.is_empty() {
                "local drive"
            } else {
                &st.drive_label
            }
        ),
        Message::CloseRecycleBin,
        dark,
    );

    let body: Element<'_, Message> = if st.loading {
        components::skeleton_rows(6, dark)
    } else if let Some(ref err) = st.error {
        components::callout_banner(Icon::AlertTriangle, err, t.danger, t.danger_soft)
    } else if st.items.is_empty() {
        text("Recycle Bin is empty for this drive.")
            .size(FS_SMALL)
            .color(t.text_muted)
            .into()
    } else {
        let mut list = column![].spacing(6).width(Length::Fill);
        for item in st.items.iter().take(100) {
            let name = item.original_path.file_name().map_or_else(
                || item.original_path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let parent = item
                .original_path
                .parent()
                .map_or_else(String::new, |p| p.display().to_string());
            let row_el = row![
                column![
                    text(name).size(FS_CAPTION).color(t.text_primary),
                    text(format!(
                        "{parent} · {} · {}",
                        format_bytes(item.size_bytes),
                        format_relative_ms(item.deleted_at_ms, now_ms),
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                components::secondary_btn(
                    Icon::Retry,
                    "Restore",
                    dark,
                    Some(Message::RestoreRecycleItem(item.clone())),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center);
            list = list.push(container(row_el).padding([6, 8]).style(theme::flat_surface(
                t.surface_elevated,
                t.border_subtle,
                6.0,
            )));
        }
        if st.items.len() > 100 {
            list = list.push(
                text(format!(
                    "Showing latest 100 of {} recycled items.",
                    st.items.len()
                ))
                .size(FS_MICRO)
                .color(t.text_muted),
            );
        }
        container(components::slim_scroll(list, dark))
            .max_height(360)
            .into()
    };

    let footer = row![
        text(format!("{} item(s)", st.items.len()))
            .size(FS_MICRO)
            .color(t.text_muted),
        space().width(Length::Fill),
        components::secondary_btn(Icon::Close, "Close", dark, Some(Message::CloseRecycleBin)),
    ]
    .align_y(Alignment::Center);

    let card =
        container(column![header, h_divider(dark), body, h_divider(dark), footer].spacing(SP_MD))
            .width(700)
            .padding(20)
            .style(theme::elevated_style(dark, R_LG));

    stack![
        mouse_area(
            container(space().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseRecycleBin),
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
