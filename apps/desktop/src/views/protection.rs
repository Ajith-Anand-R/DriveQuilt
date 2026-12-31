//! Dedicated `DriveQuilt Protection` launch-mode dashboard reusing the existing
//! Iced application, design tokens, icons, and shared Rust backend.
//!
//! Surfaces:
//! - Protection health overview KPIs (jobs, snapshots, verified status, overdue, watcher, rclone)
//! - Active backup jobs with one-click Run, Snapshot, Schedule, Verify, and Prune actions
//! - Recovery snapshot history & immutable version-backed Restore controls
//! - Destination health & external-drive reconnection status
//! - Seamless switch to the full standalone Explorer view or back to Protection Mode

use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider};
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message, NavTab};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, SP_LG, SP_MD, SP_SM,
};

/// Renders the dedicated `DriveQuilt Protection` dashboard screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let svc = crate::backup_service::status_snapshot();

    let total_jobs = app.sync_pairs.len();
    let active_jobs = app.sync_pairs.iter().filter(|p| p.enabled).count();
    let total_snaps: usize = app.sync_pairs.iter().map(|p| p.snapshots.len()).sum();
    let verified_snaps: usize = app
        .sync_pairs
        .iter()
        .flat_map(|p| p.snapshots.iter())
        .filter(|s| s.verified_at.is_some())
        .count();
    let open_conflicts: usize = app.sync_pairs.iter().map(|p| p.conflicts.len()).sum();

    let header = row![
        column![
            row![
                icons::icon(Icon::Shield, 20.0, t.accent),
                text("DriveQuilt Protection")
                    .size(FS_TITLE)
                    .color(t.text_primary),
                badge("Immutable Versions", t.success, t.success_soft),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            text("Automated versioned backups, BLAKE3 integrity verification, destination health, and point-in-time recovery.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        badge(&app.rclone_status_label, t.info, t.info_soft),
        components::secondary_btn(
            if crate::backup_service::is_paused() {
                Icon::Play
            } else {
                Icon::Pause
            },
            if crate::backup_service::is_paused() {
                "Resume Protection"
            } else {
                "Pause Protection"
            },
            dark,
            Some(Message::ToggleProtectionPause),
        ),
        components::secondary_btn(
            Icon::FolderOpen,
            "Open Explorer",
            dark,
            Some(Message::SwitchTab(NavTab::Files)),
        ),
        components::secondary_btn(Icon::Refresh, "Refresh", dark, Some(Message::RefreshSync)),
        components::primary_btn(
            Icon::Plus,
            "New Backup Job",
            dark,
            Some(Message::OpenCreateSyncModal),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let kpis = row![
        kpi_card(
            "Backup Jobs",
            &format!("{active_jobs}/{total_jobs}"),
            "active / total",
            t.accent,
            dark
        ),
        kpi_card(
            "Recovery Snapshots",
            &total_snaps.to_string(),
            &format!("{verified_snaps} verified"),
            t.success,
            dark
        ),
        kpi_card(
            "Watcher Events",
            &svc.forwarded_events.to_string(),
            &format!("{} root(s) live", svc.watched_roots),
            t.info,
            dark
        ),
        kpi_card(
            "Overdue / Conflicts",
            &format!("{} / {open_conflicts}", svc.overdue_count),
            "missed / open",
            if svc.overdue_count + open_conflicts > 0 {
                t.warning
            } else {
                t.success
            },
            dark
        ),
    ]
    .spacing(SP_MD)
    .width(Length::Fill);

    let status_banner: Element<'_, Message> = if let Some(ref last) = svc.last_event {
        container(
            row![
                icons::icon(Icon::Info, 14.0, t.info),
                text(last.clone()).size(FS_CAPTION).color(t.text_secondary),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::elevated_style(dark, R_MD))
        .into()
    } else {
        space().height(0).into()
    };

    // Destination health & external-drive reconnection panel
    let dest_section: Element<'_, Message> = if svc.destinations.is_empty() {
        card(
            column![
                text("Destination Health").size(FS_BODY).color(t.text_primary),
                text("Add a backup job to monitor local, external drive, cloud, or rclone destination reachability.")
                    .size(FS_CAPTION)
                    .color(t.text_muted),
            ]
            .spacing(4),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut dcol = column![
            text("Destination Health & Reconnection")
                .size(FS_BODY)
                .color(t.text_primary),
            h_divider(dark),
        ]
        .spacing(6);
        for d in &svc.destinations {
            dcol = dcol.push(
                row![
                    icons::icon(
                        if d.online {
                            Icon::CheckCircle
                        } else {
                            Icon::WifiOff
                        },
                        14.0,
                        if d.online { t.success } else { t.warning },
                    ),
                    text(format!("{} → {}", d.pair_id, d.remote_account))
                        .size(FS_CAPTION)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    badge(
                        if d.online {
                            "Online"
                        } else {
                            "Offline / Waiting"
                        },
                        if d.online { t.success } else { t.warning },
                        if d.online {
                            t.success_soft
                        } else {
                            t.warning_soft
                        },
                    ),
                    text(d.detail.clone()).size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            );
        }
        card(dcol, dark).width(Length::Fill).into()
    };

    // Backup jobs & recovery snapshot controls
    let jobs_section: Element<'_, Message> = if app.sync_pairs.is_empty() {
        card(
            components::empty_state(
                Icon::Shield,
                "No folders protected yet",
                "Create your first automated backup job with immutable version history, BLAKE3 verification, and safe restore.",
                Some(components::primary_btn(
                    Icon::Plus,
                    "Protect a Folder",
                    dark,
                    Some(Message::OpenCreateSyncModal),
                )),
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut jcol = column![].spacing(SP_MD).width(Length::Fill);
        for pair in &app.sync_pairs {
            let mut snap_col = column![].spacing(4);
            if pair.snapshots.is_empty() {
                snap_col = snap_col.push(
                    text("No snapshots yet — click Backup Now or Snapshot.")
                        .size(FS_MICRO)
                        .color(t.text_muted),
                );
            } else {
                for s in pair.snapshots.iter().take(5) {
                    let short_id = &s.id[..s.id.len().min(8)];
                    snap_col = snap_col.push(
                        row![
                            icons::icon(
                                if s.verified_at.is_some() {
                                    Icon::CheckCircle
                                } else {
                                    Icon::Clock
                                },
                                12.0,
                                if s.verified_at.is_some() {
                                    t.success
                                } else {
                                    t.text_muted
                                },
                            ),
                            text(format!(
                                "{short_id} · {} file(s) · {} B · {}",
                                s.file_count,
                                s.total_bytes,
                                s.label.as_deref().unwrap_or("snapshot")
                            ))
                            .size(FS_MICRO)
                            .color(t.text_secondary)
                            .width(Length::Fill),
                            components::secondary_btn(
                                Icon::Check,
                                "Verify",
                                dark,
                                Some(Message::VerifySnapshot(s.id.clone())),
                            ),
                            components::secondary_btn(
                                Icon::Retry,
                                "Restore…",
                                dark,
                                Some(Message::OpenRestoreModal(s.id.clone())),
                            ),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    );
                }
            }

            let sched_note = pair.schedule.as_ref().map_or_else(
                || "Manual only — configure Schedule for automatic backups".to_owned(),
                |s| {
                    format!(
                        "Every {}s · watch={} · engine={} · keep={} · verify={}",
                        s.interval_secs,
                        s.watch_enabled,
                        s.engine_backend,
                        s.retention_keep_versions,
                        s.verify_after_backup
                    )
                },
            );

            jcol = jcol.push(
                card(
                    column![
                        row![
                            column![
                                row![
                                    text(&pair.name).size(FS_BODY).color(t.text_primary),
                                    badge(pair.mode.replace('_', " "), t.info, t.info_soft),
                                    badge(
                                        if pair.enabled { "Protected" } else { "Paused" },
                                        if pair.enabled { t.success } else { t.warning },
                                        if pair.enabled {
                                            t.success_soft
                                        } else {
                                            t.warning_soft
                                        },
                                    ),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                                text(format!(
                                    "{}  →  {}:/{}",
                                    pair.local_root, pair.remote_account, pair.remote_root
                                ))
                                .size(FS_MICRO)
                                .color(t.text_muted),
                                text(sched_note).size(FS_MICRO).color(t.info),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            components::secondary_btn(
                                Icon::Clock,
                                "Schedule",
                                dark,
                                Some(Message::OpenScheduleModal(pair.id.clone())),
                            ),
                            components::secondary_btn(
                                Icon::Layers,
                                "Snapshot",
                                dark,
                                Some(Message::CreateSnapshot(pair.id.clone())),
                            ),
                            components::primary_btn(
                                Icon::Play,
                                "Backup Now",
                                dark,
                                (pair.enabled && app.sync_cancel.is_none())
                                    .then_some(Message::RunSyncPair(pair.id.clone())),
                            ),
                        ]
                        .spacing(SP_SM)
                        .align_y(Alignment::Center),
                        h_divider(dark),
                        text("Recovery History (Immutable Versioned Snapshots)")
                            .size(FS_MICRO)
                            .color(t.text_secondary),
                        snap_col,
                    ]
                    .spacing(SP_SM),
                    dark,
                )
                .width(Length::Fill),
            );
        }
        jcol.into()
    };

    // 60-Second Quick Protect Wizard — configure an automatic versioned backup in 3 steps!
    let quick_wizard = card(
        column![
            row![
                icons::icon(Icon::Sparkles, 16.0, t.accent),
                text("Quick Protect — Set up an automatic backup in under 60 seconds")
                    .size(FS_BODY)
                    .color(t.text_primary),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            row![
                text_input("1. Choose local folder to protect…", &app.quick_backup_folder)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .width(Length::FillPortion(3))
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(|_| Message::QuickBackupBrowseFolder),
                components::secondary_btn(
                    Icon::FolderOpen,
                    "Browse…",
                    dark,
                    Some(Message::QuickBackupBrowseFolder),
                ),
                text_input("2. Destination provider ID (e.g. backup)", &app.quick_backup_dest)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .width(Length::FillPortion(2))
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::QuickBackupDestInput),
                button(text("15m").size(FS_MICRO))
                    .padding([6, 10])
                    .style(theme::btn_chip(dark, app.quick_backup_interval_secs == 900))
                    .on_press(Message::QuickBackupIntervalSelect(900)),
                button(text("Hourly").size(FS_MICRO))
                    .padding([6, 10])
                    .style(theme::btn_chip(dark, app.quick_backup_interval_secs == 3600))
                    .on_press(Message::QuickBackupIntervalSelect(3600)),
                button(text("Daily").size(FS_MICRO))
                    .padding([6, 10])
                    .style(theme::btn_chip(dark, app.quick_backup_interval_secs == 86400))
                    .on_press(Message::QuickBackupIntervalSelect(86400)),
                components::primary_btn(
                    Icon::Shield,
                    "Protect Now",
                    dark,
                    Some(Message::QuickBackupSubmit),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            text("Creates an immutable BLAKE3-verified backup, enables change watching, keeps 7 versions, and runs your first snapshot immediately.")
                .size(FS_MICRO)
                .color(t.text_muted),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill);

    let content = column![
        header,
        quick_wizard,
        kpis,
        status_banner,
        dest_section,
        jobs_section
    ]
    .spacing(SP_LG)
    .width(Length::Fill);
    components::slim_scroll(
        container(content).padding([20, 24]).width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}

fn kpi_card<'a>(
    label: &'a str,
    value: &str,
    sub: &str,
    accent: iced::Color,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    card(
        column![
            text(label).size(FS_MICRO).color(t.text_muted),
            text(value.to_owned()).size(FS_TITLE).color(accent),
            text(sub.to_owned()).size(FS_MICRO).color(t.text_secondary),
        ]
        .spacing(2),
        dark,
    )
    .width(Length::Fill)
    .into()
}
