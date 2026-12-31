//! `QuiltFetch` — `DriveQuilt`'s built-in multi-connection download manager view
//! (the `DriveQuilt` counterpart to `hyperdownload`).

use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length};

use crate::charts;
use crate::components::{self, badge, card, icon_btn};
use crate::downloads_backend::{DownloadItem, DownloadStatus};
use crate::format::{format_bytes, format_opt_bytes};
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, R_PILL, SP_LG,
    SP_MD, SP_SM,
};

/// State for the `QuiltFetch` download manager screen.
#[derive(Debug, Clone)]
pub(crate) struct DownloadsState {
    pub(crate) url_input: String,
    pub(crate) dest_dir: String,
    pub(crate) connections: usize,
    pub(crate) items: Vec<DownloadItem>,
    pub(crate) next_id: u64,
}

impl Default for DownloadsState {
    fn default() -> Self {
        let items = crate::downloads_backend::load_history();
        let next_id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        Self {
            url_input: String::new(),
            dest_dir: crate::downloads_backend::default_downloads_dir()
                .to_string_lossy()
                .into_owned(),
            connections: 4,
            items,
            next_id,
        }
    }
}

/// Renders the full-page `QuiltFetch` download manager.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let st = &app.downloads;

    let active_count = st
        .items
        .iter()
        .filter(|i| i.status == DownloadStatus::Downloading || i.status == DownloadStatus::Queued)
        .count();
    let completed_count = st
        .items
        .iter()
        .filter(|i| i.status == DownloadStatus::Completed)
        .count();

    let header = row![
        column![
            row![
                text("QuiltFetch").size(FS_TITLE).color(t.text_primary),
                badge("Multi-connection", t.accent, t.accent_soft),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            text("Fast resumable HTTP/HTTPS downloader with parallel byte-ranges and BLAKE3 verification.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(3)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::FolderOpen,
            "Open Downloads",
            dark,
            Some(Message::NavigateTo(st.dest_dir.clone())),
        ),
        components::secondary_btn(
            Icon::Trash,
            "Clear Finished",
            dark,
            (completed_count > 0).then_some(Message::ClearFinishedDownloads),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    // New download composer card
    let mut conn_chips = row![text("Connections:").size(FS_CAPTION).color(t.text_muted),]
        .spacing(6)
        .align_y(Alignment::Center);
    for n in [1usize, 2, 4, 8] {
        conn_chips = conn_chips.push(
            button(text(format!("{n}×")).size(FS_CAPTION))
                .padding([5, 11])
                .style(theme::btn_chip(dark, st.connections == n))
                .on_press(Message::SetDownloadConnections(n)),
        );
    }

    let composer = card(
        column![
            text("New Download").size(FS_HEADING).color(t.text_primary),
            row![
                container(
                    row![
                        icons::icon(Icon::Globe, 16.0, t.text_muted),
                        text_input("Paste direct http:// or https:// file URL…", &st.url_input)
                            .size(FS_BODY)
                            .padding([8, 4])
                            .style(theme::borderless_input(dark))
                            .on_input(Message::DownloadUrlInput)
                            .on_submit(Message::StartDownload),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([2, 12])
                .style(theme::flat_surface(t.input_bg, t.border_default, R_MD)),
                components::primary_btn(
                    Icon::Download,
                    "Download",
                    dark,
                    (!st.url_input.trim().is_empty()).then_some(Message::StartDownload),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            row![
                text("Save to:").size(FS_CAPTION).color(t.text_muted),
                text(st.dest_dir.clone())
                    .size(FS_CAPTION)
                    .color(t.text_secondary)
                    .width(Length::Fill),
                components::secondary_btn(
                    Icon::FolderOpen,
                    "Change…",
                    dark,
                    Some(Message::PickDownloadFolder),
                ),
                conn_chips,
            ]
            .spacing(SP_MD)
            .align_y(Alignment::Center),
        ]
        .spacing(SP_MD),
        dark,
    )
    .width(Length::Fill);

    // Summary stats bar
    let stats_row = row![
        stat_pill("Total", st.items.len().to_string(), t.text_primary, dark),
        stat_pill("Active", active_count.to_string(), t.accent, dark),
        stat_pill("Completed", completed_count.to_string(), t.success, dark),
    ]
    .spacing(SP_SM);

    // Download items list
    let list_section: Element<'_, Message> = if st.items.is_empty() {
        card(
            components::empty_state(
                Icon::Download,
                "No QuiltFetch downloads yet",
                "Paste any direct HTTP/HTTPS link above to download with parallel connections and automatic BLAKE3 verification.",
                None,
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut col = column![].spacing(SP_SM).width(Length::Fill);
        for item in st.items.iter().rev() {
            col = col.push(download_row(item, dark));
        }
        col.into()
    };

    let page = column![header, composer, stats_row, list_section]
        .spacing(SP_LG)
        .width(Length::Fill);

    components::slim_scroll(container(page).padding([20, 24]).width(Length::Fill), dark)
        .height(Length::Fill)
        .into()
}

fn stat_pill(
    label: &'static str,
    value: String,
    color: Color,
    dark: bool,
) -> Element<'static, Message> {
    let t = theme::tokens(dark);
    container(
        row![
            text(label).size(FS_CAPTION).color(t.text_muted),
            text(value).size(FS_BODY).color(color),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(theme::flat_surface(t.surface, t.border_subtle, R_PILL))
    .into()
}

fn download_row(item: &DownloadItem, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let (fg, bg) = match item.status {
        DownloadStatus::Completed => (t.success, t.success_soft),
        DownloadStatus::Downloading | DownloadStatus::Queued => (t.accent, t.accent_soft),
        DownloadStatus::Paused => (t.warning, t.warning_soft),
        DownloadStatus::Failed | DownloadStatus::Cancelled => (t.danger, t.danger_soft),
    };

    let size_text = format!(
        "{} / {}",
        format_bytes(item.downloaded_bytes),
        format_opt_bytes(item.total_bytes)
    );
    let speed_text = if item.status == DownloadStatus::Downloading && item.speed_bps > 1.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bps = item.speed_bps.max(0.0) as u64;
        format!(" · {}/s", format_bytes(bps))
    } else {
        String::new()
    };
    let conn_label = if item.supports_ranges {
        format!(" · {}× parallel", item.connections)
    } else {
        String::new()
    };

    let mut actions = row![].spacing(6).align_y(Alignment::Center);
    if item.status == DownloadStatus::Downloading || item.status == DownloadStatus::Queued {
        actions = actions.push(components::secondary_btn(
            Icon::Close,
            "Cancel",
            dark,
            Some(Message::CancelDownload(item.id)),
        ));
    } else if item.status == DownloadStatus::Completed {
        actions = actions.push(components::secondary_btn(
            Icon::ExternalLink,
            "Open",
            dark,
            Some(Message::OpenDownloadFile(item.id)),
        ));
        actions = actions.push(components::secondary_btn(
            Icon::FolderOpen,
            "Folder",
            dark,
            Some(Message::NavigateTo(item.dest_dir.clone())),
        ));
    }
    actions = actions.push(icon_btn(
        Icon::Trash,
        "Remove from list",
        dark,
        false,
        Some(Message::RemoveDownload(item.id)),
    ));

    let mut meta_lines = column![
        row![
            text(&item.filename)
                .size(FS_BODY)
                .color(t.text_primary)
                .width(Length::Fill),
            badge(item.status.label(), fg, bg),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(format!("{size_text}{speed_text}{conn_label}"))
            .size(FS_CAPTION)
            .color(t.text_secondary),
        charts::mini_capacity_bar(item.progress_ratio(), fg, dark),
    ]
    .spacing(5)
    .width(Length::Fill);

    if let Some(ref hash) = item.blake3_hex {
        let short = &hash[..hash.len().min(20)];
        meta_lines = meta_lines.push(
            text(format!("BLAKE3: {short}…"))
                .size(FS_MICRO)
                .font(theme::mono_font())
                .color(t.text_muted),
        );
    }
    if let Some(ref err) = item.error {
        meta_lines = meta_lines.push(text(err).size(FS_MICRO).color(t.danger));
    }

    card(
        row![
            container(icons::icon(Icon::Download, 18.0, fg))
                .width(38)
                .height(38)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::flat_surface(bg, Color::TRANSPARENT, R_MD)),
            meta_lines,
            space().width(8),
            actions,
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
        dark,
    )
    .width(Length::Fill)
    .into()
}
