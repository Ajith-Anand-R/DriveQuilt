//! Dedicated **Duplicates** smart view showing explicitly verified BLAKE3 duplicate
//! groups, backup protection controls, and safe redundant-copy removal.
//!
//! Size-only candidates remain strictly separated inside Storage Analytics.

use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Element, Length};

use drivequilt_metadata::{VerifiedDuplicateGroup, VerifiedDuplicateMember};

use crate::components::{self, badge, card, h_divider, provider_pill};
use crate::format::{format_bytes, format_relative_ms, now_epoch_ms};
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message, NavTab};
use crate::theme::{
    self, FS_CAPTION, FS_HEADING, FS_KPI, FS_MICRO, FS_SMALL, FS_TITLE, SP_LG, SP_MD, SP_SM,
};

/// Renders the verified Duplicates smart view.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let header = row![
        column![
            text("Verified Duplicates").size(FS_TITLE).color(t.text_primary),
            text("Exact BLAKE3-verified copies across every indexed drive and cloud account. Protect backups or safely remove redundant copies.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::BarChart,
            "Size Candidates",
            dark,
            Some(Message::SwitchTab(NavTab::Analytics)),
        ),
        components::primary_btn(
            Icon::Refresh,
            "Refresh",
            dark,
            (!app.duplicates.busy).then_some(Message::RefreshDuplicates),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let Some(summary) = &app.duplicates.summary else {
        let body = if app.duplicates.loading {
            card(components::skeleton_rows(6, dark), dark).width(Length::Fill)
        } else {
            card(empty_duplicates(dark), dark).width(Length::Fill)
        };
        return container(column![header, body].spacing(SP_LG))
            .padding([20, 24])
            .width(Length::Fill)
            .into();
    };

    let kpis = row![
        kpi_card(
            "Verified Groups",
            format!("{}", summary.group_count),
            "BLAKE3-confirmed identical sets",
            dark,
        ),
        kpi_card(
            "Total Occupied",
            format_bytes(summary.total_occupied_bytes),
            "Across all verified copies",
            dark,
        ),
        kpi_card(
            "Safely Reclaimable",
            format_bytes(summary.total_reclaimable_bytes),
            "Keeps >=1 copy & all backups",
            dark,
        ),
        kpi_card(
            "Protected Backups",
            format!("{}", summary.protected_copy_count),
            "Locked from accidental deletion",
            dark,
        ),
    ]
    .spacing(SP_MD);

    let body: Element<'_, Message> = if summary.groups.is_empty() {
        card(empty_duplicates(dark), dark)
            .width(Length::Fill)
            .into()
    } else {
        let mut list = column![].spacing(SP_MD).width(Length::Fill);
        for group in &summary.groups {
            list = list.push(render_group(app, group, now_ms, dark));
        }
        if summary.has_more {
            list = list.push(
                text("Showing the largest 50 verified duplicate groups.")
                    .size(FS_MICRO)
                    .color(t.text_muted),
            );
        }
        list.into()
    };

    components::slim_scroll(
        container(
            column![header, kpis, body]
                .spacing(SP_LG)
                .width(Length::Fill),
        )
        .padding([20, 24])
        .width(Length::Fill),
        dark,
    )
    .into()
}

fn empty_duplicates(dark: bool) -> Element<'static, Message> {
    components::empty_state(
        Icon::Copy,
        "No verified duplicate groups yet",
        "Verify files from All Files or Global Search (Find duplicates → Verify selected file), or copy files through Transfers. Size-only matches appear separately under Storage Analytics.",
        Some(components::primary_btn(
            Icon::Folder,
            "Browse All Files",
            dark,
            Some(Message::SwitchTab(NavTab::Files)),
        )),
        dark,
    )
}

fn kpi_card(label: &str, value: String, hint: &str, dark: bool) -> Element<'static, Message> {
    let t = theme::tokens(dark);
    card(
        column![
            text(label.to_owned()).size(FS_CAPTION).color(t.text_muted),
            text(value).size(FS_KPI).color(t.text_primary),
            text(hint.to_owned()).size(FS_MICRO).color(t.text_disabled),
        ]
        .spacing(4),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn render_group<'a>(
    app: &'a DriveQuiltApp,
    group: &'a VerifiedDuplicateGroup,
    now_ms: i64,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let sample_name = group
        .members
        .first()
        .map_or("Verified file", |m| m.name.as_str());
    let short_hash = &group.blake3_hex[..group.blake3_hex.len().min(12)];

    let mut content = column![
        row![
            column![
                text(sample_name).size(FS_HEADING).color(t.text_primary),
                text(format!(
                    "{} verified copies · {} each · BLAKE3 {short_hash}…",
                    group.members.len(),
                    format_bytes(group.size_bytes),
                ))
                .size(FS_MICRO)
                .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            badge(
                format!("{} reclaimable", format_bytes(group.reclaimable_bytes)),
                if group.reclaimable_bytes > 0 {
                    t.success
                } else {
                    t.text_muted
                },
                if group.reclaimable_bytes > 0 {
                    t.success_soft
                } else {
                    t.surface_subtle
                },
            ),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
        h_divider(dark),
    ]
    .spacing(SP_SM);

    let can_remove_any = group.members.len() > 1 && !app.duplicates.busy;
    for member in &group.members {
        content = content.push(render_member(
            app,
            member,
            group.size_bytes,
            can_remove_any,
            now_ms,
            dark,
        ));
    }

    card(content, dark).width(Length::Fill).into()
}

fn render_member<'a>(
    app: &'a DriveQuiltApp,
    member: &'a VerifiedDuplicateMember,
    size_bytes: u64,
    can_remove_any: bool,
    now_ms: i64,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let is_online = member.health_state == "online";
    let display_vp = format!("/{}{}", member.account_label, member.logical_path);
    let removable = can_remove_any && !member.is_protected && is_online;

    let protect_btn = if member.is_protected {
        components::secondary_btn(
            Icon::Shield,
            "Protected",
            dark,
            (!app.duplicates.busy).then_some(Message::ToggleCopyProtected(member.entry_id, false)),
        )
    } else {
        components::secondary_btn(
            Icon::Shield,
            "Protect Backup",
            dark,
            (!app.duplicates.busy).then_some(Message::ToggleCopyProtected(member.entry_id, true)),
        )
    };

    let remove_btn = components::danger_btn(
        Icon::Trash,
        "Remove",
        dark,
        removable,
        removable.then_some(Message::RequestRemoveRedundantCopy {
            entry_id: member.entry_id,
            path: display_vp.clone(),
            size_bytes,
        }),
    );

    let status_badge = if member.is_protected {
        badge("Backup Protected", t.accent, t.accent_soft)
    } else if is_online {
        badge("Verified Online", t.success, t.success_soft)
    } else {
        badge("Offline", t.warning, t.warning_soft)
    };

    row![
        provider_pill(&member.account_label, &member.provider_kind, dark),
        column![
            text(display_vp).size(FS_SMALL).color(t.text_primary),
            text(format!(
                "Verified {}",
                format_relative_ms(Some(member.verified_at), now_ms)
            ))
            .size(FS_MICRO)
            .color(t.text_muted),
        ]
        .spacing(1)
        .width(Length::Fill),
        status_badge,
        space().width(4),
        components::secondary_btn(
            Icon::FolderOpen,
            "Open",
            dark,
            Some(Message::OpenDuplicateLocation(
                member.account_label.clone(),
                member.logical_path.clone(),
            )),
        ),
        protect_btn,
        remove_btn,
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center)
    .into()
}
