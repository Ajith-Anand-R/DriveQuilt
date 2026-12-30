//! Transfer Manager view backed strictly by durable `SQLite` `transfer_jobs`
//! and live streaming progress events from `TransferEngine`.

use drivequilt_metadata::{TransferJobRecord, TransferJobState};
use iced::widget::{button, column, container, progress_bar, row, space, text};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider};
use crate::format::{basename, format_bytes, format_eta, format_opt_bytes, format_speed, short_id};
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message, TransferFilter};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_KPI, FS_MICRO, FS_SMALL, FS_TITLE, ICON_SM, R_MD, SP_LG, SP_MD,
    SP_SM, SP_XS,
};

/// Renders the Transfer Manager screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let active_n = app
        .transfers
        .iter()
        .filter(|j| {
            matches!(
                j.state,
                TransferJobState::Queued
                    | TransferJobState::Running
                    | TransferJobState::Verifying
                    | TransferJobState::Paused
            )
        })
        .count();
    let completed_n = app
        .transfers
        .iter()
        .filter(|j| j.state == TransferJobState::Completed)
        .count();
    let failed_n = app
        .transfers
        .iter()
        .filter(|j| {
            matches!(
                j.state,
                TransferJobState::Failed | TransferJobState::Cancelled
            )
        })
        .count();

    let header = row![
        column![
            text("Transfer Manager")
                .size(FS_TITLE)
                .color(t.text_primary),
            text("Durable cross-provider queue with BLAKE3 verification on safe moves.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::Refresh,
            "Refresh",
            dark,
            Some(Message::RefreshTransfers)
        ),
        components::danger_btn(
            Icon::Trash,
            "Clear Finished",
            dark,
            false,
            (completed_n + failed_n > 0).then_some(Message::ClearFinishedTransfers),
        ),
        components::primary_btn(
            Icon::Play,
            if app.transfers_running {
                "Running…"
            } else {
                "Run Queue"
            },
            dark,
            (!app.transfers_running).then_some(Message::RunTransferQueue),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let stats = row![
        mini_stat("Total Jobs", app.transfers.len(), t.text_primary, dark),
        mini_stat("Active / Queued", active_n, t.accent, dark),
        mini_stat("Completed", completed_n, t.success, dark),
        mini_stat("Failed / Cancelled", failed_n, t.danger, dark),
    ]
    .spacing(SP_MD);

    let filter_bar = row![
        filter_chip(
            "All",
            TransferFilter::All,
            app.transfer_filter,
            app.transfers.len(),
            dark
        ),
        filter_chip(
            "Active",
            TransferFilter::Active,
            app.transfer_filter,
            active_n,
            dark
        ),
        filter_chip(
            "Completed",
            TransferFilter::Completed,
            app.transfer_filter,
            completed_n,
            dark,
        ),
        filter_chip(
            "Failed",
            TransferFilter::Failed,
            app.transfer_filter,
            failed_n,
            dark
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let filtered: Vec<&TransferJobRecord> = app
        .transfers
        .iter()
        .filter(|j| match app.transfer_filter {
            TransferFilter::All => true,
            TransferFilter::Active => matches!(
                j.state,
                TransferJobState::Queued
                    | TransferJobState::Running
                    | TransferJobState::Verifying
                    | TransferJobState::Paused
            ),
            TransferFilter::Completed => j.state == TransferJobState::Completed,
            TransferFilter::Failed => {
                matches!(
                    j.state,
                    TransferJobState::Failed | TransferJobState::Cancelled
                )
            }
        })
        .collect();

    let list_el: Element<'_, Message> = if filtered.is_empty() {
        card(
            components::empty_state(
                Icon::Transfer,
                if app.transfers.is_empty() {
                    "No transfers queued yet"
                } else {
                    "No transfers match this filter"
                },
                "Queue a Copy, Safe Move, Upload, or Download from All Files to monitor live progress and verification here.",
                Some(components::secondary_btn(
                    Icon::FolderOpen,
                    "Open All Files",
                    dark,
                    Some(Message::SwitchTab(crate::state::NavTab::Files)),
                )),
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut col = column![].spacing(SP_MD).width(Length::Fill);
        for job in filtered {
            col = col.push(transfer_job_card(job, app, dark));
        }
        col.into()
    };

    components::slim_scroll(
        container(
            column![header, stats, filter_bar, list_el]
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

fn mini_stat<'a>(
    label: &'static str,
    count: usize,
    value_color: iced::Color,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    card(
        column![
            text(label).size(FS_CAPTION).color(t.text_muted),
            text(format!("{count}")).size(FS_KPI).color(value_color),
        ]
        .spacing(4),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn filter_chip<'a>(
    label: &'static str,
    target: TransferFilter,
    active: TransferFilter,
    count: usize,
    dark: bool,
) -> Element<'a, Message> {
    let is_active = target == active;
    button(text(format!("{label} ({count})")).size(FS_CAPTION))
        .padding([6, 12])
        .style(theme::btn_chip(dark, is_active))
        .on_press(Message::SetTransferFilter(target))
        .into()
}

#[allow(clippy::too_many_lines)]
fn transfer_job_card<'a>(
    job: &'a TransferJobRecord,
    app: &'a DriveQuiltApp,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let (fg, bg) = match job.state {
        TransferJobState::Completed => (t.success, t.success_soft),
        TransferJobState::Running | TransferJobState::Verifying => (t.accent, t.accent_soft),
        TransferJobState::Queued => (t.info, t.info_soft),
        TransferJobState::Paused => (t.warning, t.warning_soft),
        TransferJobState::Failed | TransferJobState::Cancelled => (t.danger, t.danger_soft),
    };

    let pct = match job.total_bytes {
        Some(tot) if tot > 0 => {
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            {
                ((job.transferred_bytes as f64 / tot as f64) * 100.0).clamp(0.0, 100.0) as f32
            }
        }
        _ if job.state == TransferJobState::Completed => 100.0,
        _ => 0.0,
    };

    let live = app.transfer_live.get(&job.id);
    let speed_str = live.map_or_else(|| "—".to_owned(), |l| format_speed(l.speed_bps));
    let eta_str = live.map_or_else(|| "—".to_owned(), |l| format_eta(l.eta_secs));

    let mut controls = row![].spacing(6).align_y(Alignment::Center);
    match job.state {
        TransferJobState::Queued | TransferJobState::Running => {
            controls = controls.push(components::secondary_btn(
                Icon::Pause,
                "Pause",
                dark,
                Some(Message::ControlTransfer(
                    job.id.clone(),
                    TransferJobState::Paused,
                )),
            ));
            controls = controls.push(components::danger_btn(
                Icon::Close,
                "Cancel",
                dark,
                false,
                Some(Message::ControlTransfer(
                    job.id.clone(),
                    TransferJobState::Cancelled,
                )),
            ));
        }
        TransferJobState::Paused => {
            controls = controls.push(components::primary_btn(
                Icon::Play,
                "Resume",
                dark,
                Some(Message::ControlTransfer(
                    job.id.clone(),
                    TransferJobState::Queued,
                )),
            ));
            controls = controls.push(components::danger_btn(
                Icon::Close,
                "Cancel",
                dark,
                false,
                Some(Message::ControlTransfer(
                    job.id.clone(),
                    TransferJobState::Cancelled,
                )),
            ));
        }
        TransferJobState::Failed | TransferJobState::Cancelled => {
            controls = controls.push(components::secondary_btn(
                Icon::Retry,
                "Retry",
                dark,
                Some(Message::ControlTransfer(
                    job.id.clone(),
                    TransferJobState::Queued,
                )),
            ));
        }
        TransferJobState::Completed | TransferJobState::Verifying => {}
    }

    let op_badge = badge(
        job.op_kind.as_str().to_ascii_uppercase(),
        t.text_secondary,
        t.surface_subtle,
    );

    let mut body = column![
        row![
            container(icons::icon(Icon::Transfer, ICON_SM, fg))
                .width(30)
                .height(30)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::flat_surface(bg, iced::Color::TRANSPARENT, R_MD)),
            column![
                row![
                    text(basename(&job.src_locator))
                        .size(FS_BODY)
                        .color(t.text_primary),
                    op_badge,
                    badge(job.state.as_str(), fg, bg),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    text(&job.src_locator).size(FS_MICRO).color(t.text_muted),
                    icons::icon(Icon::ArrowRight, 11.0, t.text_muted),
                    text(&job.dst_locator).size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(SP_XS)
                .align_y(Alignment::Center),
            ]
            .spacing(2)
            .width(Length::Fill),
            controls,
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
        progress_bar(0.0..=100.0, pct)
            .girth(6)
            .style(theme::styled_progress(dark, fg)),
        row![
            text(format!(
                "{} / {}  ({pct:.0}%)",
                format_bytes(job.transferred_bytes),
                format_opt_bytes(job.total_bytes),
            ))
            .size(FS_MICRO)
            .color(t.text_secondary),
            space().width(Length::Fill),
            text(format!("Speed: {speed_str}"))
                .size(FS_MICRO)
                .color(t.text_muted),
            text(format!("ETA: {eta_str}"))
                .size(FS_MICRO)
                .color(t.text_muted),
            text(format!("Retries: {}", job.retry_count))
                .size(FS_MICRO)
                .color(t.text_muted),
            text(format!("ID {}", short_id(&job.id)))
                .size(FS_MICRO)
                .color(t.text_disabled),
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SP_SM);

    if let Some(err) = &job.error_message {
        body = body.push(h_divider(dark));
        body = body.push(components::callout_banner(
            Icon::AlertCircle,
            err,
            t.danger,
            t.danger_soft,
        ));
    }

    card(body, dark).width(Length::Fill).into()
}
