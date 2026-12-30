//! Intelligent Storage Pooling screen integrated directly with `drivequilt_pool`.

use iced::widget::{button, checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider};
use crate::format::{format_bytes, format_opt_bytes};
use crate::icons::{self, Icon};
use crate::pool_backend::{PoolView, PooledFileView};
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, SP_LG, SP_MD, SP_SM,
};

/// Renders the Storage Pools management and pooled file browser screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = row![
        column![
            text("Storage Pools").size(FS_TITLE).color(t.text_primary),
            text("Combine multiple storage accounts with automatic placement, reserve capacity, and failover recovery.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::Search,
            "Scan Duplicates",
            dark,
            Some(Message::ScanPoolDuplicates),
        ),
        components::secondary_btn(Icon::Refresh, "Refresh", dark, Some(Message::RefreshPools)),
        components::primary_btn(Icon::Plus, "Create Pool", dark, Some(Message::OpenCreatePoolModal)),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let pool_list: Element<'_, Message> = if app.pools.is_empty() {
        card(
            components::empty_state(
                Icon::Layers,
                "No storage pools yet",
                "Create a pool to group connected storage accounts with automatic placement policies like Most Free Space (mfs).",
                Some(components::primary_btn(
                    Icon::Plus,
                    "Create First Pool",
                    dark,
                    Some(Message::OpenCreatePoolModal),
                )),
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        let mut col = column![].spacing(SP_MD).width(Length::Fill);
        for p in &app.pools {
            let selected = app.selected_pool_id.as_deref() == Some(p.id.as_str());
            col = col.push(pool_card(p, selected, dark));
        }
        col.into()
    };

    let browser_section: Element<'_, Message> = if let Some(ref pool_id) = app.selected_pool_id {
        pooled_files_panel(
            app,
            pool_id,
            &app.pool_current_path,
            &app.pooled_files,
            dark,
        )
    } else {
        space().height(0).into()
    };

    let dup_section: Element<'_, Message> = if let Some(ref rep) = app.duplicate_report {
        let mut dlist = column![].spacing(4);
        if rep.confirmed_groups.is_empty() {
            dlist = dlist.push(
                text(format!(
                    "No confirmed BLAKE3 duplicates across {} size-candidate group(s) ({} skipped).",
                    rep.size_candidate_groups,
                    rep.skipped_entries.len()
                ))
                .size(FS_CAPTION)
                .color(t.text_muted),
            );
        } else {
            for g in rep.confirmed_groups.iter().take(15) {
                let paths = g
                    .entries
                    .iter()
                    .map(|e| format!("/{}{}", e.account_label, e.logical_path))
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                dlist = dlist.push(
                    text(format!(
                        "{} × {} ({} reclaimable): {paths}",
                        g.entries.len(),
                        format_bytes(g.size_bytes),
                        format_bytes(g.reclaimable_bytes)
                    ))
                    .size(FS_MICRO)
                    .color(t.text_secondary),
                );
            }
        }
        card(
            column![
                row![
                    text("Duplicate Scan Report (Read-Only)")
                        .size(FS_BODY)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    badge(
                        format!("{} group(s)", rep.confirmed_groups.len()),
                        t.info,
                        t.info_soft
                    ),
                ]
                .align_y(Alignment::Center),
                h_divider(dark),
                dlist,
            ]
            .spacing(SP_SM),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        space().height(0).into()
    };

    let content = column![header, pool_list, browser_section, dup_section]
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
fn pool_card(p: &PoolView, selected: bool, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let shared_note = if p.capacity.deduplicated_shared_groups.is_empty() {
        String::new()
    } else {
        format!(
            " · {} shared quota group(s) deduplicated",
            p.capacity.deduplicated_shared_groups.len()
        )
    };

    let mut member_rows = column![].spacing(6);
    for m in &p.members {
        let (fg, bg) = if m.is_online {
            (t.success, t.success_soft)
        } else {
            (t.warning, t.warning_soft)
        };
        let pool_id = p.id.clone();
        let acct = m.account.clone();
        member_rows = member_rows.push(
            row![
                icons::icon(Icon::HardDrive, 14.0, t.text_secondary),
                text(&m.account)
                    .size(FS_CAPTION)
                    .color(t.text_primary)
                    .width(Length::FillPortion(2)),
                badge(m.health.clone(), fg, bg),
                text(format!("prio {}", m.priority))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                text(format!("reserve {}", format_bytes(m.safety_reserve_bytes)))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                text(format!(
                    "free {} / {}",
                    format_opt_bytes(m.effective_free_bytes),
                    format_opt_bytes(m.total_bytes)
                ))
                .size(FS_MICRO)
                .color(t.text_secondary)
                .width(Length::FillPortion(1)),
                if let Some(ref grp) = m.shared_quota_group {
                    badge(format!("shared:{grp}"), t.text_muted, t.surface_subtle)
                } else {
                    space().width(0).into()
                },
                components::secondary_btn(
                    Icon::Close,
                    "Remove",
                    dark,
                    Some(Message::RemovePoolMember(pool_id, acct)),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        );
    }

    let browse_id = p.id.clone();
    let del_id = p.id.clone();
    let upload_id = p.id.clone();
    card(
        column![
            row![
                column![
                    row![
                        text(&p.name).size(FS_BODY).color(t.text_primary),
                        badge(p.mode.replace('_', " "), t.info, t.info_soft),
                        badge(p.policy.to_uppercase(), t.accent, t.accent_soft),
                        badge(
                            format!("{}/{} online", p.online_members, p.members.len()),
                            if p.online_members == p.members.len() && !p.members.is_empty() {
                                t.success
                            } else {
                                t.warning
                            },
                            if p.online_members == p.members.len() && !p.members.is_empty() {
                                t.success_soft
                            } else {
                                t.warning_soft
                            },
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(format!(
                        "ID: {} · {} free (after reserves) / {} total{shared_note}",
                        p.id,
                        format_bytes(p.capacity.total_effective_free_bytes),
                        format_bytes(p.capacity.total_bytes)
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ]
                .spacing(3)
                .width(Length::Fill),
                components::secondary_btn(
                    Icon::FolderOpen,
                    if selected { "Selected" } else { "Browse Files" },
                    dark,
                    Some(Message::SelectPool(browse_id)),
                ),
                components::primary_btn(
                    Icon::Upload,
                    "Upload to Pool",
                    dark,
                    Some(Message::UploadToPoolPick(upload_id)),
                ),
                components::danger_btn(
                    Icon::Trash,
                    "Delete",
                    dark,
                    false,
                    Some(Message::DeletePool(del_id)),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            h_divider(dark),
            member_rows,
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn pooled_files_panel<'a>(
    app: &'a DriveQuiltApp,
    pool_id: &'a str,
    current_dir: &'a str,
    files: &'a [PooledFileView],
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let mut list = column![].spacing(6);
    if files.is_empty() {
        list = list.push(
            text("No files found in this pool folder. Click 'Upload to Pool' to place a file automatically.")
                .size(FS_CAPTION)
                .color(t.text_muted),
        );
    } else {
        for f in files {
            let loc_id = pool_id.to_owned();
            let loc_path = f.pool_path.clone();
            let dl_id = pool_id.to_owned();
            let dl_path = f.pool_path.clone();
            let open_dir_id = pool_id.to_owned();
            let open_dir_path = f.pool_path.clone();
            let cache_badge: Element<'_, Message> = if f.from_offline_cache {
                badge("Offline cache", t.warning, t.warning_soft)
            } else {
                space().width(0).into()
            };
            let action_btn: Element<'_, Message> = if f.is_dir {
                components::secondary_btn(
                    Icon::FolderOpen,
                    "Open",
                    dark,
                    Some(Message::NavigatePoolDir(open_dir_id, open_dir_path)),
                )
            } else {
                components::secondary_btn(
                    Icon::Download,
                    "Download",
                    dark,
                    Some(Message::DownloadPooledFile(dl_id, dl_path)),
                )
            };
            list = list.push(
                row![
                    icons::icon(
                        if f.is_dir { Icon::Folder } else { Icon::File },
                        14.0,
                        t.text_secondary,
                    ),
                    text(&f.pool_path)
                        .size(FS_CAPTION)
                        .color(t.text_primary)
                        .width(Length::FillPortion(2)),
                    text(format_opt_bytes(f.size_bytes))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                    badge(f.providers.join(", "), t.info, t.info_soft),
                    cache_badge,
                    components::secondary_btn(
                        Icon::Search,
                        "Locate",
                        dark,
                        Some(Message::LocatePooledFile(loc_id, loc_path)),
                    ),
                    action_btn,
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            );
        }
    }

    let up_btn: Element<'_, Message> = if current_dir == "/" {
        space().width(0).into()
    } else {
        let parent = current_dir
            .trim_end_matches('/')
            .rsplit_once('/')
            .map_or_else(
                || "/".to_owned(),
                |(p, _)| {
                    if p.is_empty() {
                        "/".to_owned()
                    } else {
                        p.to_owned()
                    }
                },
            );
        components::secondary_btn(
            Icon::ArrowUp,
            "Up",
            dark,
            Some(Message::NavigatePoolDir(pool_id.to_owned(), parent)),
        )
    };

    card(
        column![
            row![
                text(format!("Pooled Files — {pool_id} ({current_dir})"))
                    .size(FS_BODY)
                    .color(t.text_primary)
                    .width(Length::Fill),
                up_btn,
                components::secondary_btn(
                    Icon::Refresh,
                    "Reload",
                    dark,
                    Some(Message::NavigatePoolDir(
                        pool_id.to_owned(),
                        current_dir.to_owned()
                    )),
                ),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            h_divider(dark),
            list,
            h_divider(dark),
            pool_member_editor_row(app, pool_id, dark),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn pool_member_editor_row<'a>(
    app: &'a DriveQuiltApp,
    pool_id: &'a str,
    dark: bool,
) -> Element<'a, Message> {
    row![
        text_input("Add / update provider ID", &app.pool_edit_account)
            .size(FS_SMALL)
            .padding([6, 8])
            .width(Length::FillPortion(2))
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::PoolEditAccountInput),
        text_input("Priority", &app.pool_edit_priority)
            .size(FS_SMALL)
            .padding([6, 8])
            .width(Length::FillPortion(1))
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::PoolEditPriorityInput),
        text_input("Reserve MiB", &app.pool_edit_reserve_mib)
            .size(FS_SMALL)
            .padding([6, 8])
            .width(Length::FillPortion(1))
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::PoolEditReserveInput),
        components::secondary_btn(
            Icon::Plus,
            "Save Member",
            dark,
            Some(Message::PoolAddOrUpdateMember(pool_id.to_owned())),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center)
    .into()
}

/// Modal dialog for creating a new intelligent storage pool.
#[must_use]
pub(crate) fn create_pool_modal_overlay(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let policies = ["mfs", "epmfs", "lfs", "ff"];
    let mut policy_row = row![].spacing(6);
    for p in policies {
        let active = app.new_pool_policy == p;
        policy_row = policy_row.push(
            button(text(p.to_uppercase()).size(FS_CAPTION))
                .padding([5, 12])
                .style(theme::btn_chip(dark, active))
                .on_press(Message::PoolPolicySelected(p.to_owned())),
        );
    }

    let mut member_checks = column![].spacing(6);
    if let Some(snap) = &app.dashboard {
        for p in &snap.providers {
            let checked = app.new_pool_members.contains(&p.id);
            let pid = p.id.clone();
            member_checks = member_checks.push(
                checkbox(checked)
                    .label(format!("{} ({})", p.name, p.id))
                    .size(15)
                    .text_size(FS_CAPTION)
                    .style(theme::styled_checkbox(dark))
                    .on_toggle(move |on| Message::PoolMemberToggled(pid.clone(), on)),
            );
        }
    }

    let content = column![
        components::modal_header(
            Icon::Layers,
            "Create Storage Pool",
            "Group multiple accounts for automatic file placement and failover recovery.",
            Message::CloseCreatePoolModal,
            dark,
        ),
        h_divider(dark),
        row![
            column![
                text("Pool ID").size(FS_CAPTION).color(t.text_secondary),
                text_input("e.g. main-pool", &app.new_pool_id)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::PoolIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("Display Name")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("e.g. Main Pool", &app.new_pool_name)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::PoolNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        text("Placement Policy")
            .size(FS_CAPTION)
            .color(t.text_secondary),
        policy_row,
        row![
            column![
                text("Reserved Capacity (MiB)")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("0", &app.new_pool_reserve_mib)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::PoolReserveInput),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("Member Priority")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                text_input("0", &app.new_pool_priority)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::PoolPriorityInput),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(SP_MD),
        text("Participating Storage Accounts")
            .size(FS_CAPTION)
            .color(t.text_secondary),
        member_checks,
        row![
            space().width(Length::Fill),
            components::secondary_btn(
                Icon::Close,
                "Cancel",
                dark,
                Some(Message::CloseCreatePoolModal)
            ),
            components::primary_btn(
                Icon::Check,
                "Create Pool",
                dark,
                Some(Message::CreatePoolSubmit)
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(content.into(), 560.0, Message::CloseCreatePoolModal, dark)
}
