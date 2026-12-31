//! Archive Browser & Editor modal powered directly by vendored MIT-licensed `RustyFiles` `rf-archive`.
//!
//! Lists entries inside `.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.zst`, `.tar.xz`, `.tar.bz2`,
//! and `.iso` images without extracting anything to disk. For editable formats (`.zip`, `.7z`,
//! `.tar*`), also supports adding files, creating folders, and removing entries via `rf-archive::edit`.

use iced::widget::{column, container, mouse_area, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length};

use drivequilt_archive::ArchiveEntry;

use crate::components::{self, badge, h_divider};
use crate::format::format_bytes;
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{self, FS_CAPTION, FS_MICRO, FS_SMALL, R_LG, R_MD, SP_MD, SP_SM};

/// State for the Archive Browser & Editor modal.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default)]
pub(crate) struct ArchiveBrowserState {
    pub(crate) open: bool,
    pub(crate) virtual_path: String,
    pub(crate) loading: bool,
    pub(crate) editable: bool,
    pub(crate) busy: bool,
    pub(crate) new_folder_name: String,
    pub(crate) entries: Vec<ArchiveEntry>,
    pub(crate) error: Option<String>,
}

/// Renders the floating Archive Browser modal overlay.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn modal_overlay(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let st = &app.archive_browser;
    let file_name = st
        .virtual_path
        .rsplit('/')
        .next()
        .unwrap_or(&st.virtual_path);

    let header = components::modal_header(
        Icon::FolderOpen,
        if st.editable {
            "Archive Browser & Editor"
        } else {
            "Archive Contents"
        },
        format!("{file_name} — vendored RustyFiles rf-archive"),
        Message::CloseArchiveBrowser,
        dark,
    );

    let edit_bar: Element<'_, Message> = if st.editable && !st.loading && st.error.is_none() {
        row![
            components::secondary_btn(
                Icon::Plus,
                "Add File…",
                dark,
                (!st.busy).then_some(Message::ArchiveAddFile),
            ),
            text_input("New folder in archive…", &st.new_folder_name)
                .size(FS_CAPTION)
                .padding([5, 8])
                .width(Length::Fill)
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::ArchiveNewFolderInput)
                .on_submit(Message::ArchiveCreateDir),
            components::secondary_btn(
                Icon::FolderPlus,
                "Create",
                dark,
                (!st.busy && !st.new_folder_name.trim().is_empty())
                    .then_some(Message::ArchiveCreateDir),
            ),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center)
        .into()
    } else {
        space().height(0).into()
    };

    let body: Element<'_, Message> = if st.loading {
        components::skeleton_rows(6, dark)
    } else if let Some(ref err) = st.error {
        components::callout_banner(Icon::AlertTriangle, err, t.danger, t.danger_soft)
    } else if st.entries.is_empty() {
        text("Archive is empty.")
            .size(FS_SMALL)
            .color(t.text_muted)
            .into()
    } else {
        let mut list = column![].spacing(4).width(Length::Fill);
        for entry in st.entries.iter().take(250) {
            let ic = if entry.is_dir {
                Icon::Folder
            } else {
                Icon::File
            };
            let mut r = row![
                crate::icons::icon(ic, 14.0, if entry.is_dir { t.accent } else { t.text_muted }),
                text(&entry.name)
                    .size(FS_CAPTION)
                    .color(t.text_primary)
                    .width(Length::Fill),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center);
            if entry.encrypted {
                r = r.push(badge("Encrypted", t.warning, t.warning_soft));
            }
            if !entry.is_dir {
                r = r.push(
                    text(format_bytes(entry.uncompressed_bytes))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                );
            }
            if st.editable && !st.busy {
                r = r.push(components::icon_btn(
                    Icon::Trash,
                    "Remove entry from archive",
                    dark,
                    false,
                    Some(Message::ArchiveDeleteEntry(entry.name.clone())),
                ));
            }
            list = list.push(container(r).padding([4, 6]));
        }
        if st.entries.len() > 250 {
            list = list.push(
                text(format!(
                    "Showing first 250 of {} entries.",
                    st.entries.len()
                ))
                .size(FS_MICRO)
                .color(t.text_muted),
            );
        }
        container(components::slim_scroll(list, dark))
            .max_height(340)
            .into()
    };

    let footer = row![
        text(format!(
            "{} entry(s){}",
            st.entries.len(),
            if st.busy { " · working…" } else { "" }
        ))
        .size(FS_MICRO)
        .color(t.text_muted),
        space().width(Length::Fill),
        components::secondary_btn(
            Icon::Close,
            "Close",
            dark,
            Some(Message::CloseArchiveBrowser)
        ),
        components::primary_btn(
            Icon::FolderOpen,
            "Extract Here",
            dark,
            (!st.loading && st.error.is_none() && !st.busy)
                .then(|| Message::ExtractArchive(st.virtual_path.clone())),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let card = container(
        column![
            header,
            h_divider(dark),
            edit_bar,
            body,
            h_divider(dark),
            footer
        ]
        .spacing(SP_MD),
    )
    .width(700)
    .padding(20)
    .style(theme::elevated_style(dark, R_LG));

    stack![
        mouse_area(
            container(space().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseArchiveBrowser),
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
