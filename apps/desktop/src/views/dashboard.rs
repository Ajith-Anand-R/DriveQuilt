//! Redesigned Storage Dashboard overview screen.
//!
//! Displays only honest, real values from configured providers and `SQLite`:
//! known vs unavailable/shared capacities, segmented utilization chart,
//! connected provider cards, recent files, active transfers, health & index runs.

use drivequilt_metadata::TransferJobState;
use iced::widget::{button, column, container, progress_bar, row, space, text};
use iced::{Alignment, Color, Element, Length};

use crate::backend::{DashboardSnapshot, ProviderSummary};
use crate::charts::{self, ChartSegment};
use crate::components::{
    self, badge, card, card_compact, gap_v, h_divider, provider_avatar, status_dot,
};
use crate::format::{
    basename, display_location, format_bytes, format_opt_bytes, format_relative_ms, now_epoch_ms,
    plural, provider_kind_label, usage_percent,
};
use crate::icons::{self, Icon};
use crate::state::{ConnectProviderKind, DriveQuiltApp, Message, NavTab};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_KPI, FS_MICRO, FS_SMALL, FS_TITLE, ICON_LG, ICON_SM,
    R_MD, R_PILL, SP_LG, SP_MD, SP_SM,
};

/// Renders the populated Storage Overview dashboard.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let header = row![
        column![
            text("Storage Overview").size(FS_TITLE).color(t.text_primary),
            text("Live capacity, health, recent activity, and transfer status across connected storage.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(Icon::Refresh, "Index All", dark, Some(Message::IndexAll)),
        components::primary_btn(
            Icon::Plus,
            "Connect Storage",
            dark,
            Some(Message::SwitchTab(NavTab::Storage)),
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let Some(snap) = &app.dashboard else {
        return column![
            header,
            gap_v(8.0),
            card(components::skeleton_rows(6, dark), dark).width(Length::Fill),
        ]
        .spacing(SP_LG)
        .into();
    };

    // Row 1: Honest KPI Strip
    let kpis = build_kpi_strip(snap, app.active_transfer_count(), dark);

    // Row 2: Segmented Utilization + Quick Actions
    let util_and_actions = row![
        container(build_utilization_card(snap, dark)).width(Length::FillPortion(7)),
        container(build_quick_actions_card(snap, dark)).width(Length::FillPortion(4)),
    ]
    .spacing(SP_LG);

    // Row 3: Connected Provider Cards
    let providers_section = column![
        components::section_header(
            "Connected Storage",
            Some(format!(
                "{} provider(s) configured · {} online",
                snap.providers.len(),
                snap.providers.iter().filter(|p| p.is_online).count()
            )),
            Some(
                button(
                    row![
                        text("Manage").size(FS_SMALL).color(t.accent),
                        icons::icon(Icon::ChevronRight, ICON_SM, t.accent),
                    ]
                    .spacing(2)
                    .align_y(Alignment::Center),
                )
                .padding([4, 6])
                .style(theme::btn_ghost(dark, false))
                .on_press(Message::SwitchTab(NavTab::Storage))
                .into(),
            ),
            dark,
        ),
        build_provider_grid(snap, dark),
    ]
    .spacing(SP_MD);

    // Row 4: Two-column operational panels (Recent Files | Active Transfers + Health & Indexing)
    let lower_grid = row![
        container(build_recent_files_card(snap, now_ms, dark)).width(Length::FillPortion(6)),
        column![
            build_transfers_card(app, dark),
            build_health_and_indexing_card(snap, now_ms, dark),
        ]
        .spacing(SP_LG)
        .width(Length::FillPortion(5)),
    ]
    .spacing(SP_LG);

    let content = column![
        header,
        kpis,
        util_and_actions,
        providers_section,
        lower_grid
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

fn build_kpi_strip(
    snap: &DashboardSnapshot,
    active_transfers: usize,
    dark: bool,
) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let indexed_entries = snap.db_stats.as_ref().map_or(0, |s| s.total_entries);
    let dup_groups = snap
        .db_stats
        .as_ref()
        .map_or(0, |s| s.duplicate_size_groups);

    let total_val = if snap.known_total_bytes > 0 {
        format_bytes(snap.known_total_bytes)
    } else {
        "—".to_owned()
    };
    let used_val = if snap.known_total_bytes > 0 || snap.known_used_bytes > 0 {
        format_bytes(snap.known_used_bytes)
    } else {
        "—".to_owned()
    };
    let avail_val = if snap.known_total_bytes > 0 || snap.known_available_bytes > 0 {
        format_bytes(snap.known_available_bytes)
    } else {
        "—".to_owned()
    };

    let cap_note = if snap.unknown_quota_count > 0 {
        format!("{} unknown/offline quota", snap.unknown_quota_count)
    } else if snap.shared_quota_count > 0 {
        format!("{} shared-pool quota", snap.shared_quota_count)
    } else {
        "All quotas reported".to_owned()
    };

    row![
        kpi_tile(
            Icon::HardDrive,
            t.accent,
            "Total Known Capacity",
            total_val,
            cap_note,
            snap.is_incomplete_estimate,
            dark,
        ),
        kpi_tile(
            Icon::Database,
            t.info,
            "Reported Quota Used",
            used_val,
            if snap.providers.iter().any(|p| p.kind == "local_fs") {
                "Includes whole local volumes".to_owned()
            } else {
                snap.db_stats.as_ref().map_or_else(
                    || "Run Index All to measure".to_owned(),
                    |s| format!("{} indexed bytes", format_bytes(s.total_indexed_bytes)),
                )
            },
            false,
            dark,
        ),
        kpi_tile(
            Icon::CheckCircle,
            t.emerald,
            "Known Available",
            avail_val,
            if snap.is_incomplete_estimate {
                "Partial estimate"
            } else {
                "Deduplicated sum"
            }
            .to_owned(),
            snap.is_incomplete_estimate,
            dark,
        ),
        kpi_tile(
            Icon::Layers,
            t.prov_webdav,
            "Indexed Entries",
            format!("{indexed_entries}"),
            format!("{dup_groups} size-dup · {active_transfers} active xfer"),
            false,
            dark,
        ),
    ]
    .spacing(SP_MD)
    .into()
}

#[allow(clippy::too_many_arguments)]
fn kpi_tile<'a>(
    ic: Icon,
    accent: Color,
    label: &'static str,
    value: String,
    subtitle: String,
    show_warn: bool,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let icon_box = container(icons::icon(ic, ICON_SM, accent))
        .width(28)
        .height(28)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            Color::from_rgba(accent.r, accent.g, accent.b, if dark { 0.14 } else { 0.10 }),
            Color::TRANSPARENT,
            R_MD,
        ));
    card(
        column![
            row![
                text(label)
                    .size(FS_CAPTION)
                    .color(t.text_muted)
                    .width(Length::Fill),
                icon_box,
            ]
            .align_y(Alignment::Center),
            text(value).size(FS_KPI).color(t.text_primary),
            row![
                if show_warn {
                    Element::from(icons::icon(Icon::AlertTriangle, 11.0, t.warning))
                } else {
                    space().width(0).into()
                },
                text(subtitle).size(FS_MICRO).color(if show_warn {
                    t.warning
                } else {
                    t.text_muted
                }),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        ]
        .spacing(6),
        dark,
    )
    .width(Length::Fill)
    .into()
}

#[allow(clippy::too_many_lines)]
fn build_utilization_card(snap: &DashboardSnapshot, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let mut segments = Vec::new();
    let mut legend = row![].spacing(SP_LG).align_y(Alignment::Center);
    #[allow(clippy::cast_precision_loss)]
    let mut total_basis = snap.known_total_bytes as f64;

    if snap.known_total_bytes > 0 {
        for (idx, p) in snap.providers.iter().enumerate() {
            if let Some(used) = p.used_bytes
                && used > 0
            {
                let c = theme::chart_series_color(idx, dark);
                #[allow(clippy::cast_precision_loss)]
                segments.push(ChartSegment {
                    value: used as f64,
                    color: c,
                });
                legend = legend.push(
                    row![
                        status_dot(c, 8.0),
                        text(format!("{} · {}", p.name, format_bytes(used)))
                            .size(FS_MICRO)
                            .color(t.text_secondary),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                );
            }
        }
        if snap.known_available_bytes > 0 {
            legend = legend.push(
                row![
                    status_dot(t.surface_subtle, 8.0),
                    text(format!(
                        "Available · {}",
                        format_bytes(snap.known_available_bytes)
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            );
        }
    } else if !snap.indexed_by_provider.is_empty() {
        let sum: u64 = snap.indexed_by_provider.iter().map(|r| r.bytes).sum();
        #[allow(clippy::cast_precision_loss)]
        {
            total_basis = sum as f64;
        }
        for (idx, r) in snap.indexed_by_provider.iter().take(4).enumerate() {
            if r.bytes > 0 {
                let c = theme::chart_series_color(idx, dark);
                #[allow(clippy::cast_precision_loss)]
                segments.push(ChartSegment {
                    value: r.bytes as f64,
                    color: c,
                });
                legend = legend.push(
                    row![
                        status_dot(c, 8.0),
                        text(format!("{} · {}", r.label, format_bytes(r.bytes)))
                            .size(FS_MICRO)
                            .color(t.text_secondary),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                );
            }
        }
    }

    let pct_label = if snap.known_total_bytes > 0 {
        #[allow(clippy::cast_precision_loss)]
        let pct = (snap.known_used_bytes as f64 / snap.known_total_bytes as f64) * 100.0;
        format!("{pct:.1}% used of known total")
    } else if total_basis > 0.0 {
        "Indexed footprint (disk quota not reported by providers)".to_owned()
    } else {
        "No reported quota or indexed file sizes yet".to_owned()
    };

    let mut col = column![
        row![
            column![
                text("Storage Utilization")
                    .size(FS_HEADING)
                    .color(t.text_primary),
                text(pct_label).size(FS_CAPTION).color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            if snap.is_incomplete_estimate {
                badge("Incomplete estimate", t.warning, t.warning_soft)
            } else {
                badge("Reported", t.success, t.success_soft)
            },
        ]
        .align_y(Alignment::Center),
        charts::segmented_bar(segments, total_basis, 14.0, dark),
        legend,
    ]
    .spacing(SP_MD);

    if snap.unknown_quota_count > 0 || snap.shared_quota_count > 0 {
        let msg = if snap.unknown_quota_count > 0 && snap.shared_quota_count > 0 {
            format!(
                "{} provider(s) do not report fixed quota and {} share pool quota (e.g., Google One). Figures reflect only verified values.",
                snap.unknown_quota_count, snap.shared_quota_count
            )
        } else if snap.unknown_quota_count > 0 {
            format!(
                "{} provider(s) have unknown, unlimited, or offline quota and are excluded from known totals.",
                snap.unknown_quota_count
            )
        } else {
            format!(
                "{} provider(s) report shared quota across services (e.g., Gmail/Photos/Drive).",
                snap.shared_quota_count
            )
        };
        col = col.push(components::callout_banner(
            Icon::Info,
            msg,
            t.text_secondary,
            t.surface_subtle,
        ));
    }

    let online_n = snap.providers.iter().filter(|p| p.is_online).count();
    let files_n = snap.db_stats.as_ref().map_or(0, |s| s.file_count);
    let idx_bytes = snap.db_stats.as_ref().map_or(0, |s| s.total_indexed_bytes);
    col = col.push(
        row![
            text(format!("Online: {online_n} / {}", snap.providers.len()))
                .size(FS_MICRO)
                .color(t.text_muted),
            text("·").size(FS_MICRO).color(t.text_disabled),
            text(format!(
                "Indexed: {} ({})",
                format_bytes(idx_bytes),
                plural(files_n, "file", "files")
            ))
            .size(FS_MICRO)
            .color(t.text_muted),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );

    card(col, dark).width(Length::Fill).into()
}

fn build_quick_actions_card(snap: &DashboardSnapshot, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let _ = snap;
    let action_tile = |ic: Icon, title: &'static str, sub: &'static str, msg: Message| {
        button(
            row![
                container(icons::icon(ic, ICON_SM, t.accent))
                    .width(30)
                    .height(30)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(theme::flat_surface(t.accent_soft, Color::TRANSPARENT, R_MD)),
                column![
                    text(title).size(FS_SMALL).color(t.text_primary),
                    text(sub).size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                icons::icon(Icon::ChevronRight, ICON_SM, t.text_muted),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([7, 8])
        .style(theme::btn_row(dark, false, R_MD))
        .on_press(msg)
    };

    card(
        column![
            text("Quick Actions").size(FS_HEADING).color(t.text_primary),
            action_tile(
                Icon::FolderOpen,
                "Browse All Files",
                "Unified Explorer across providers",
                Message::SwitchTab(NavTab::Files),
            ),
            action_tile(
                Icon::Plus,
                "Connect Local Folder",
                "Mount a drive or directory",
                Message::OpenConnectModal(ConnectProviderKind::Local),
            ),
            action_tile(
                Icon::Search,
                "Search Everywhere",
                "Instant SQLite FTS5 query",
                Message::SwitchTab(NavTab::Search),
            ),
            action_tile(
                Icon::BarChart,
                "Storage Analytics",
                "Distribution & duplicate candidates",
                Message::SwitchTab(NavTab::Analytics),
            ),
        ]
        .spacing(4),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn build_provider_grid(snap: &DashboardSnapshot, dark: bool) -> Element<'_, Message> {
    if snap.providers.is_empty() {
        return card(
            components::empty_state(
                Icon::HardDrive,
                "No storage providers connected",
                "Connect a local folder, Google Drive account, Alpha Cloud, or WebDAV server to unify your storage.",
                Some(components::primary_btn(
                    Icon::Plus,
                    "Connect Storage",
                    dark,
                    Some(Message::SwitchTab(NavTab::Storage)),
                )),
                dark,
            ),
            dark,
        )
        .width(Length::Fill)
        .into();
    }

    let mut rows_col = column![].spacing(SP_MD);
    for chunk in snap.providers.chunks(2) {
        let mut r = row![].spacing(SP_MD);
        for p in chunk {
            r = r.push(provider_card(p, dark));
        }
        if chunk.len() == 1 {
            r = r.push(space().width(Length::Fill));
        }
        rows_col = rows_col.push(r);
    }
    rows_col.into()
}

fn provider_card(p: &ProviderSummary, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let accent = theme::provider_color(&p.kind, dark);
    let (fg, bg, status_label) = if p.is_online {
        (t.success, t.success_soft, "Online")
    } else if p.needs_reauth {
        (t.warning, t.warning_soft, "Sign in needed")
    } else {
        (t.warning, t.warning_soft, "Offline")
    };

    let pct = usage_percent(p.used_bytes, p.total_bytes);
    let quota_bar: Element<'_, Message> = if let Some(percent) = pct {
        column![
            charts::mini_capacity_bar(percent / 100.0, accent, dark),
            row![
                text(format!(
                    "{} {} of {}",
                    format_opt_bytes(p.used_bytes),
                    if p.kind == "local_fs" {
                        "volume used"
                    } else {
                        "used"
                    },
                    format_opt_bytes(p.total_bytes)
                ))
                .size(FS_MICRO)
                .color(t.text_secondary)
                .width(Length::Fill),
                text(format!("{percent:.0}%"))
                    .size(FS_MICRO)
                    .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(5)
        .into()
    } else {
        let note = if p.is_shared {
            format!("{} · Shared quota", p.quota_status)
        } else {
            p.quota_status.clone()
        };
        text(note).size(FS_MICRO).color(t.text_muted).into()
    };

    let browse_btn = button(
        row![
            text("Browse").size(FS_CAPTION).color(t.text_primary),
            icons::icon(Icon::ChevronRight, 12.0, t.text_muted),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::btn_secondary(dark))
    .on_press(Message::NavigateTo(format!("/{}", p.id)));

    card_compact(
        column![
            row![
                provider_avatar(&p.kind, 34.0, dark),
                column![
                    text(&p.name).size(FS_BODY).color(t.text_primary),
                    text(provider_kind_label(&p.kind))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                badge(status_label, fg, bg),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
            quota_bar,
            row![
                text(display_location(&p.location))
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(Length::Fill),
                browse_btn,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn build_recent_files_card(
    snap: &DashboardSnapshot,
    now_ms: i64,
    dark: bool,
) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut header = row![
        text("Recent Files")
            .size(FS_HEADING)
            .color(t.text_primary)
            .width(Length::Fill),
        button(
            row![
                text("View all").size(FS_CAPTION).color(t.accent),
                icons::icon(Icon::ChevronRight, 12.0, t.accent),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding([3, 6])
        .style(theme::btn_ghost(dark, false))
        .on_press(Message::SwitchTab(NavTab::Recent)),
    ]
    .align_y(Alignment::Center);

    let mut body = column![].spacing(4);
    if snap.recent_files.is_empty() {
        body = body.push(components::empty_state(
            Icon::Clock,
            "No indexed files yet",
            "Run Index All to populate recent files across your connected providers.",
            Some(components::secondary_btn(
                Icon::Refresh,
                "Index All Providers",
                dark,
                Some(Message::IndexAll),
            )),
            dark,
        ));
    } else {
        for f in snap.recent_files.iter().take(7) {
            let vp = f.virtual_path.clone();
            let r = button(
                row![
                    components::file_icon_tile(&f.name, false, "file", 28.0, dark),
                    column![
                        text(&f.name).size(FS_SMALL).color(t.text_primary),
                        text(format!(
                            "{} · {}",
                            f.provider_name,
                            format_relative_ms(f.modified_at.or(Some(f.indexed_at)), now_ms)
                        ))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                    text(format_opt_bytes(f.size_bytes))
                        .size(FS_MICRO)
                        .color(t.text_secondary),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 6])
            .style(theme::btn_row(dark, false, R_MD))
            .on_press(Message::OpenSearchHit(vp));
            body = body.push(r);
        }
    }

    // Silence unused mut warning if needed
    let _ = &mut header;
    card(column![header, h_divider(dark), body].spacing(SP_SM), dark)
        .width(Length::Fill)
        .into()
}

fn build_transfers_card(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let header = row![
        text("Transfers")
            .size(FS_HEADING)
            .color(t.text_primary)
            .width(Length::Fill),
        button(
            row![
                text("Open queue").size(FS_CAPTION).color(t.accent),
                icons::icon(Icon::ChevronRight, 12.0, t.accent),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding([3, 6])
        .style(theme::btn_ghost(dark, false))
        .on_press(Message::SwitchTab(NavTab::Transfers)),
    ]
    .align_y(Alignment::Center);

    let mut body = column![].spacing(8);
    if app.transfers.is_empty() {
        body = body.push(
            row![
                icons::icon(Icon::CheckCircle, ICON_SM, t.success),
                text("All caught up — no pending transfers.")
                    .size(FS_SMALL)
                    .color(t.text_muted),
            ]
            .spacing(SP_SM)
            .align_y(Alignment::Center),
        );
    } else {
        for job in app.transfers.iter().take(4) {
            let progress = match job.total_bytes {
                Some(tot) if tot > 0 => {
                    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
                    {
                        ((job.transferred_bytes as f64 / tot as f64) * 100.0).clamp(0.0, 100.0)
                            as f32
                    }
                }
                _ if job.state == TransferJobState::Completed => 100.0,
                _ => 0.0,
            };
            let bar_color = match job.state {
                TransferJobState::Completed => t.success,
                TransferJobState::Failed => t.danger,
                TransferJobState::Paused | TransferJobState::Cancelled => t.warning,
                _ => t.accent,
            };
            body = body.push(
                column![
                    row![
                        text(basename(&job.src_locator))
                            .size(FS_SMALL)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        text(job.state.as_str()).size(FS_MICRO).color(bar_color),
                    ]
                    .align_y(Alignment::Center),
                    progress_bar(0.0..=100.0, progress)
                        .girth(4)
                        .style(theme::styled_progress(dark, bar_color)),
                ]
                .spacing(4),
            );
        }
    }

    card(column![header, h_divider(dark), body].spacing(SP_SM), dark)
        .width(Length::Fill)
        .into()
}

fn build_health_and_indexing_card(
    snap: &DashboardSnapshot,
    now_ms: i64,
    dark: bool,
) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let online_count = snap.providers.iter().filter(|p| p.is_online).count();
    let total_count = snap.providers.len();

    let health_row = row![
        icons::icon(
            if snap.vault_available {
                Icon::Shield
            } else {
                Icon::AlertTriangle
            },
            ICON_SM,
            if snap.vault_available {
                t.success
            } else {
                t.warning
            },
        ),
        text(if snap.vault_available {
            "OS credential keyring ready"
        } else {
            "OS keyring unavailable"
        })
        .size(FS_SMALL)
        .color(t.text_primary)
        .width(Length::Fill),
        badge(
            format!("{online_count}/{total_count} online"),
            if online_count == total_count {
                t.success
            } else {
                t.warning
            },
            if online_count == total_count {
                t.success_soft
            } else {
                t.warning_soft
            },
        ),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let last_run: Element<'_, Message> = if let Some(run) = snap.recent_runs.first() {
        row![
            icons::icon(Icon::Database, ICON_SM, t.info),
            text(format!(
                "Last index: {} ({} items · {})",
                run.account_label,
                run.entries_written,
                format_relative_ms(run.finished_at.or(Some(run.started_at)), now_ms)
            ))
            .size(FS_CAPTION)
            .color(t.text_secondary)
            .width(Length::Fill),
            container(text(&run.state).size(FS_MICRO).color(t.text_muted))
                .padding([2, 7])
                .style(theme::flat_surface(
                    t.surface_subtle,
                    t.border_subtle,
                    R_PILL
                )),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            icons::icon(Icon::Info, ICON_SM, t.text_muted),
            text("No indexing runs recorded yet.")
                .size(FS_CAPTION)
                .color(t.text_muted),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center)
        .into()
    };

    let db_foot = snap.db_stats.as_ref().map_or_else(
        || "SQLite metadata cache initializing".to_owned(),
        |s| {
            format!(
                "SQLite WAL v{} · {} on disk",
                s.schema_version,
                format_bytes(s.disk_usage.total_bytes())
            )
        },
    );

    card(
        column![
            row![
                text("Health & Indexing")
                    .size(FS_HEADING)
                    .color(t.text_primary)
                    .width(Length::Fill),
                icons::icon(Icon::Wifi, ICON_LG, t.success),
            ]
            .align_y(Alignment::Center),
            h_divider(dark),
            health_row,
            last_run,
            text(db_foot).size(FS_MICRO).color(t.text_muted),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}
