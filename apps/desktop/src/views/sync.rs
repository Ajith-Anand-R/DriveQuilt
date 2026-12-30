//! Synchronization and Backup screen integrated directly with `drivequilt_sync`.

use iced::widget::{checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider};
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message};
use crate::sync_backend::SyncPairView;
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, SP_LG, SP_MD, SP_SM,
};

/// Renders the Sync & Backup screen.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = row![
        column![
            text("Sync & Backup").size(FS_TITLE).color(t.text_primary),
            text("Safe one-way backups and conflict-aware bidirectional sync. Deletions never propagate by default.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(Icon::Refresh, "Refresh", dark, Some(Message::RefreshSync)),
        components::primary_btn(Icon::Plus, "New Sync Job", dark, Some(Message::OpenCreateSyncModal)),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let list: Element<'_, Message> = if app.sync_pairs.is_empty() {
        card(
            components::empty_state(
                Icon::Refresh,
                "No sync jobs configured",
                "Create a backup or bidirectional sync job with preview, pause/resume, history, and safe conflict handling.",
                Some(components::primary_btn(
                    Icon::Plus,
                    "Create Sync Job",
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
        let mut col = column![].spacing(SP_MD).width(Length::Fill);
        for p in &app.sync_pairs {
            let preview_lines = app.sync_previews.get(&p.id).map_or(&[][..], Vec::as_slice);
            col = col.push(pair_card(p, preview_lines, app.sync_cancel.is_some(), dark));
        }
        col.into()
    };

    let cancel_row: Element<'_, Message> = if app.sync_cancel.is_some() {
        components::danger_btn(
            Icon::Close,
            "Cancel Active Sync",
            dark,
            false,
            Some(Message::CancelActiveSync),
        )
    } else {
        space().height(0).into()
    };

    let content = column![header, cancel_row, list]
        .spacing(SP_LG)
        .width(Length::Fill);
    components::slim_scroll(
        container(content).padding([20, 24]).width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}

#[allow(clippy::too_many_lines)]
fn pair_card<'a>(
    p: &'a SyncPairView,
    preview_lines: &'a [String],
    any_running: bool,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let preview_id = p.id.clone();
    let run_id = p.id.clone();
    let toggle_id = p.id.clone();
    let del_id = p.id.clone();

    let mut details = column![].spacing(4);
    if !preview_lines.is_empty() {
        details = details.push(
            text("Proposed preview changes (no files modified):")
                .size(FS_MICRO)
                .color(t.accent),
        );
        for line in preview_lines.iter().take(12) {
            details = details.push(
                text(format!("  • {line}"))
                    .size(FS_MICRO)
                    .color(t.text_secondary),
            );
        }
    }
    for r in p.runs.iter().take(3) {
        details = details.push(
            text(format!(
                "Run {:?}: pushed {} · pulled {} · conflicts {}{}",
                r.state,
                r.pushed_count,
                r.pulled_count,
                r.conflict_count,
                if r.guard_triggered {
                    " (deletion guard paused)"
                } else {
                    ""
                }
            ))
            .size(FS_MICRO)
            .color(t.text_muted),
        );
    }
    for c in &p.conflicts {
        let pid_l = p.id.clone();
        let cid_l = c.id.clone();
        let pid_r = p.id.clone();
        let cid_r = c.id.clone();
        details = details.push(
            row![
                icons::icon(Icon::AlertTriangle, 13.0, t.warning),
                text(format!("Conflict: {}", c.rel_path))
                    .size(FS_MICRO)
                    .color(t.warning)
                    .width(Length::Fill),
                components::secondary_btn(
                    Icon::Check,
                    "Keep Local",
                    dark,
                    Some(Message::ResolveSyncConflict(
                        pid_l,
                        cid_l,
                        "keep_local".to_owned(),
                    )),
                ),
                components::secondary_btn(
                    Icon::Cloud,
                    "Keep Remote",
                    dark,
                    Some(Message::ResolveSyncConflict(
                        pid_r,
                        cid_r,
                        "keep_remote".to_owned(),
                    )),
                ),
                components::secondary_btn(
                    Icon::Copy,
                    "Keep Both",
                    dark,
                    Some(Message::ResolveSyncConflict(
                        p.id.clone(),
                        c.id.clone(),
                        "keep_both".to_owned(),
                    )),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }

    card(
        column![
            row![
                column![
                    row![
                        text(&p.name).size(FS_BODY).color(t.text_primary),
                        badge(p.mode.replace('_', " "), t.info, t.info_soft),
                        badge(
                            format!("delete: {}", p.delete_policy),
                            t.accent,
                            t.accent_soft
                        ),
                        badge(
                            if p.enabled { "Active" } else { "Paused" },
                            if p.enabled { t.success } else { t.warning },
                            if p.enabled {
                                t.success_soft
                            } else {
                                t.warning_soft
                            },
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(format!(
                        "{}  ↔  {}:/{}",
                        p.local_root, p.remote_account, p.remote_root
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ]
                .spacing(3)
                .width(Length::Fill),
                components::secondary_btn(
                    Icon::Eye,
                    "Preview",
                    dark,
                    (!any_running).then_some(Message::PreviewSyncPair(preview_id)),
                ),
                components::primary_btn(
                    Icon::Play,
                    "Run",
                    dark,
                    (p.enabled && !any_running).then_some(Message::RunSyncPair(run_id)),
                ),
                components::secondary_btn(
                    if p.enabled { Icon::Pause } else { Icon::Play },
                    if p.enabled { "Pause" } else { "Resume" },
                    dark,
                    Some(Message::ToggleSyncPairEnabled(toggle_id, !p.enabled)),
                ),
                components::danger_btn(
                    Icon::Trash,
                    "Delete",
                    dark,
                    false,
                    Some(Message::DeleteSyncPair(del_id)),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            h_divider(dark),
            details,
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

/// Modal dialog for creating a new synchronization/backup job.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn create_sync_modal_overlay(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let content = column![
        components::modal_header(
            Icon::Refresh,
            "Create Sync / Backup Job",
            "Defaults to preserving existing files — deletions never propagate automatically.",
            Message::CloseCreateSyncModal,
            dark,
        ),
        h_divider(dark),
        row![
            column![
                text("Job ID").size(FS_CAPTION).color(t.text_secondary),
                text_input("e.g. docs-backup", &app.new_sync_id)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::SyncIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("Display Name")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("e.g. Documents Backup", &app.new_sync_name)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::SyncNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        text("Local Source Folder")
            .size(FS_CAPTION)
            .color(t.text_secondary),
        row![
            text_input("C:\\Users\\You\\Documents", &app.new_sync_local_root)
                .size(FS_SMALL)
                .padding([8, 10])
                .width(Length::Fill)
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::SyncLocalRootInput),
            components::secondary_btn(
                Icon::FolderOpen,
                "Browse…",
                dark,
                Some(Message::BrowseSyncLocalRoot),
            ),
        ]
        .spacing(SP_SM),
        row![
            column![
                text("Destination Provider ID")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("e.g. personal", &app.new_sync_remote_account)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::SyncRemoteAccountInput),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("Remote Subfolder")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("backups/docs", &app.new_sync_remote_root)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::SyncRemoteRootInput),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(SP_MD),
        text("Ignore Patterns (comma-separated globs)")
            .size(FS_CAPTION)
            .color(t.text_secondary),
        text_input("*.tmp, node_modules/, .git/", &app.new_sync_ignore)
            .size(FS_SMALL)
            .padding([8, 10])
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::SyncIgnoreInput),
        checkbox(app.new_sync_bidirectional)
            .label("Bidirectional sync (off = safe one-way backup)")
            .size(15)
            .text_size(FS_CAPTION)
            .style(theme::styled_checkbox(dark))
            .on_toggle(Message::SyncBidirectionalToggled),
        row![
            column![
                text("Deletion Policy")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input(
                    "preserve | trash_or_archive | mirror",
                    &app.new_sync_delete_policy,
                )
                .size(FS_SMALL)
                .padding([8, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::SyncDeletePolicyInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("Guard %").size(FS_CAPTION).color(t.text_secondary),
                text_input("20", &app.new_sync_guard_pct)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::SyncGuardPctInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(1)),
        ]
        .spacing(SP_MD),
        row![
            space().width(Length::Fill),
            components::secondary_btn(
                Icon::Close,
                "Cancel",
                dark,
                Some(Message::CloseCreateSyncModal)
            ),
            components::primary_btn(
                Icon::Check,
                "Create Job",
                dark,
                Some(Message::CreateSyncSubmit)
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(content.into(), 560.0, Message::CloseCreateSyncModal, dark)
}
