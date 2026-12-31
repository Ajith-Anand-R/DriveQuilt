//! Storage Analytics screen backed strictly by real `SQLite` aggregations.

use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};

use crate::backend::DistributionRow;
use crate::charts::{self, ChartSegment};
use crate::components::{self, badge, card, h_divider, status_dot};
use crate::format::{format_bytes, format_relative_ms, now_epoch_ms, plural};
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_KPI, FS_MICRO, FS_SMALL, FS_TITLE, SP_LG, SP_MD,
    SP_SM,
};

const CAT_COLORS: [Color; 7] = [
    Color::from_rgb(0.078, 0.722, 0.651), // Teal
    Color::from_rgb(0.231, 0.510, 0.965), // Blue
    Color::from_rgb(0.063, 0.725, 0.506), // Emerald
    Color::from_rgb(0.922, 0.608, 0.145), // Amber
    Color::from_rgb(0.890, 0.365, 0.443), // Coral
    Color::from_rgb(0.478, 0.565, 0.675), // Slate
    Color::from_rgb(0.376, 0.647, 0.980), // Sky
];

/// Renders the Storage Analytics screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let now_ms = now_epoch_ms();

    let header = row![
        column![
            text("Storage Analytics")
                .size(FS_TITLE)
                .color(t.text_primary),
            text("Powered by vendored RustyFiles, Glint, OpenDAL, and Spacedrive engines.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::HardDrive,
            if app.native_analysis_loading {
                "Analyzing…"
            } else {
                "Native Disk Scan"
            },
            dark,
            (!app.native_analysis_loading).then_some(Message::RunNativeAnalysis),
        ),
        components::primary_btn(Icon::Refresh, "Re-index All", dark, Some(Message::IndexAll)),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let Some(snap) = &app.analytics else {
        let body = if app.analytics_loading {
            card(components::skeleton_rows(6, dark), dark).width(Length::Fill)
        } else {
            card(
                components::empty_state(
                    Icon::BarChart,
                    "No analytics yet",
                    "Index your connected storage providers to inspect real file distribution and size-match duplicate candidates.",
                    Some(components::primary_btn(
                        Icon::Refresh,
                        "Index All Providers",
                        dark,
                        Some(Message::IndexAll),
                    )),
                    dark,
                ),
                dark,
            )
            .width(Length::Fill)
        };
        return container(column![header, body].spacing(SP_LG))
            .padding([20, 24])
            .width(Length::Fill)
            .into();
    };

    let stats = snap.db_stats.as_ref();
    let total_files = stats.map_or(0, |s| s.file_count);
    let total_dirs = stats.map_or(0, |s| s.dir_count);
    let indexed_bytes = stats.map_or(0, |s| s.total_indexed_bytes);
    let db_bytes = stats.map_or(0, |s| s.disk_usage.total_bytes());

    let kpis = row![
        metric_card(
            "Indexed Footprint",
            format_bytes(indexed_bytes),
            "Sum of non-trashed files",
            dark
        ),
        metric_card(
            "Files Indexed",
            format!("{total_files}"),
            &format!("{total_dirs} directories"),
            dark
        ),
        metric_card(
            "Size-Match Groups",
            format!("{}", snap.duplicate_groups.len()),
            "Candidates (not hash-verified)",
            dark,
        ),
        metric_card(
            "Metadata DB Size",
            format_bytes(db_bytes),
            "SQLite WAL + FTS5",
            dark
        ),
    ]
    .spacing(SP_MD);

    // Category Donut + Legend
    let cat_card = build_category_donut(&snap.by_category, indexed_bytes, dark);
    let prov_card = build_distribution_card(
        "By Storage Provider",
        "Indexed bytes and file count per account",
        &snap.by_provider,
        true,
        dark,
    );

    let middle = row![
        container(cat_card).width(Length::FillPortion(5)),
        container(prov_card).width(Length::FillPortion(6)),
    ]
    .spacing(SP_LG);

    // Top Extensions + Duplicate Candidates
    let ext_card = build_distribution_card(
        "Top File Extensions",
        "Largest extensions across indexed storage",
        &snap.top_extensions,
        false,
        dark,
    );

    let mut dup_rows = column![
        row![
            text("Duplicate-Size Candidates")
                .size(FS_HEADING)
                .color(t.text_primary)
                .width(Length::Fill),
            badge("Size match only", t.warning, t.warning_soft),
        ]
        .align_y(Alignment::Center),
        text("Identical sizes do not guarantee identical contents until BLAKE3 hashing is run.")
            .size(FS_MICRO)
            .color(t.text_muted),
        h_divider(dark),
    ]
    .spacing(6);

    if snap.duplicate_groups.is_empty() {
        dup_rows = dup_rows.push(
            text("No duplicate-size candidate groups detected.")
                .size(FS_SMALL)
                .color(t.text_muted),
        );
    } else {
        for g in &snap.duplicate_groups {
            dup_rows = dup_rows.push(
                row![
                    column![
                        text(&g.sample_name).size(FS_SMALL).color(t.text_primary),
                        text(format!(
                            "{} files sharing exact size {}",
                            g.count,
                            format_bytes(g.size_bytes)
                        ))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                    text(format!("up to {}", format_bytes(g.potential_reclaim_bytes)))
                        .size(FS_CAPTION)
                        .color(t.warning),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            );
        }
    }

    let dup_card = card(dup_rows, dark).width(Length::Fill);

    let lower = row![
        container(ext_card).width(Length::FillPortion(5)),
        container(dup_card).width(Length::FillPortion(6)),
    ]
    .spacing(SP_LG);

    // Recent Indexing Runs History
    let mut runs_col = column![
        text("Indexing History")
            .size(FS_HEADING)
            .color(t.text_primary),
        h_divider(dark),
    ]
    .spacing(6);

    if snap.recent_runs.is_empty() {
        runs_col = runs_col.push(
            text("No indexing runs recorded yet.")
                .size(FS_SMALL)
                .color(t.text_muted),
        );
    } else {
        for run in &snap.recent_runs {
            let (fg, bg) = match run.state.as_str() {
                "completed" => (t.success, t.success_soft),
                "failed" => (t.danger, t.danger_soft),
                _ => (t.warning, t.warning_soft),
            };
            runs_col = runs_col.push(
                row![
                    text(&run.account_label)
                        .size(FS_SMALL)
                        .color(t.text_primary)
                        .width(140),
                    badge(&run.mode, t.text_secondary, t.surface_subtle),
                    badge(&run.state, fg, bg),
                    text(format!("{} entries", run.entries_written))
                        .size(FS_CAPTION)
                        .color(t.text_secondary)
                        .width(100),
                    text(format_bytes(run.bytes_scanned))
                        .size(FS_CAPTION)
                        .color(t.text_secondary)
                        .width(96),
                    space().width(Length::Fill),
                    text(format_relative_ms(
                        run.finished_at.or(Some(run.started_at)),
                        now_ms,
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            );
        }
    }

    let runs_card = card(runs_col, dark).width(Length::Fill);
    let native_panel = build_native_analysis_panel(app, dark);

    components::slim_scroll(
        container(
            column![header, kpis, native_panel, middle, lower, runs_card]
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

fn metric_card<'a>(
    label: &'static str,
    value: String,
    subtitle: &str,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    card(
        column![
            text(label).size(FS_CAPTION).color(t.text_muted),
            text(value).size(FS_KPI).color(t.text_primary),
            text(subtitle.to_owned()).size(FS_MICRO).color(t.text_muted),
        ]
        .spacing(4),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn build_category_donut(
    rows: &[DistributionRow],
    total_bytes: u64,
    dark: bool,
) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    #[allow(clippy::cast_precision_loss)]
    let segments: Vec<ChartSegment> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.bytes > 0)
        .map(|(i, r)| ChartSegment {
            value: r.bytes as f64,
            color: CAT_COLORS[i % CAT_COLORS.len()],
        })
        .collect();

    let mut legend = column![].spacing(6).width(Length::Fill);
    if rows.is_empty() {
        legend = legend.push(
            text("No categorized files yet.")
                .size(FS_SMALL)
                .color(t.text_muted),
        );
    } else {
        for (i, r) in rows.iter().enumerate() {
            let c = CAT_COLORS[i % CAT_COLORS.len()];
            legend = legend.push(
                row![
                    status_dot(c, 8.0),
                    text(&r.label)
                        .size(FS_SMALL)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    text(format_bytes(r.bytes))
                        .size(FS_CAPTION)
                        .color(t.text_secondary),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
            );
        }
    }

    #[allow(clippy::cast_precision_loss)]
    let chart = charts::donut_chart(segments, total_bytes as f64, 136.0, 20.0, dark);

    card(
        column![
            text("Category Distribution")
                .size(FS_HEADING)
                .color(t.text_primary),
            text("Based on indexed file extensions")
                .size(FS_MICRO)
                .color(t.text_muted),
            h_divider(dark),
            row![chart, legend]
                .spacing(SP_LG)
                .align_y(Alignment::Center),
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

fn build_distribution_card<'a>(
    title: &'static str,
    subtitle: &'static str,
    rows: &'a [DistributionRow],
    use_provider_colors: bool,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let max_bytes = rows.iter().map(|r| r.bytes).max().unwrap_or(1).max(1);
    let mut col = column![
        text(title).size(FS_HEADING).color(t.text_primary),
        text(subtitle).size(FS_MICRO).color(t.text_muted),
        h_divider(dark),
    ]
    .spacing(8);

    if rows.is_empty() {
        col = col.push(
            text("No data indexed yet.")
                .size(FS_SMALL)
                .color(t.text_muted),
        );
    } else {
        for (i, r) in rows.iter().take(8).enumerate() {
            let color = if use_provider_colors {
                theme::chart_series_color(i, dark)
            } else {
                CAT_COLORS[i % CAT_COLORS.len()]
            };
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let ratio = (r.bytes as f64 / max_bytes as f64).clamp(0.0, 1.0) as f32;
            col = col.push(
                column![
                    row![
                        text(&r.label)
                            .size(FS_SMALL)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        text(plural(r.file_count, "file", "files"))
                            .size(FS_MICRO)
                            .color(t.text_muted),
                        text(format_bytes(r.bytes))
                            .size(FS_BODY)
                            .color(t.text_secondary),
                    ]
                    .spacing(SP_SM)
                    .align_y(Alignment::Center),
                    charts::mini_capacity_bar(ratio, color, dark),
                ]
                .spacing(4),
            );
        }
    }

    card(col, dark).width(Length::Fill).into()
}

#[allow(clippy::too_many_lines)]
fn build_native_analysis_panel(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let mut header = row![
        column![
            text("Native Disk Analyzer & Treemap")
                .size(FS_HEADING)
                .color(t.text_primary),
            text("Powered by Glint NTFS/USN index + RustyFiles squarified treemap (no admin required).")
                .size(FS_MICRO)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(
            Icon::HardDrive,
            if app.native_analysis_loading {
                "Scanning…"
            } else {
                "Scan Local Folder"
            },
            dark,
            (!app.native_analysis_loading).then_some(Message::RunNativeAnalysis),
        ),
    ]
    .align_y(Alignment::Center);

    let Some(res) = &app.native_analysis else {
        if app.native_analysis_loading {
            return card(
                column![header, h_divider(dark), components::skeleton_rows(4, dark)].spacing(SP_SM),
                dark,
            )
            .width(Length::Fill)
            .into();
        }
        return card(
            column![
                header,
                h_divider(dark),
                text("Click 'Scan Local Folder' to measure real folder sizes, largest files, file-type distribution, and interactive treemap tiles.")
                    .size(FS_SMALL)
                    .color(t.text_muted),
            ]
            .spacing(SP_SM),
            dark,
        )
        .width(Length::Fill)
        .into();
    };

    #[allow(clippy::cast_precision_loss)]
    let idx_ms = res.index_elapsed_us as f64 / 1000.0;
    #[allow(clippy::cast_precision_loss)]
    let analysis_ms = res.report.elapsed_us as f64 / 1000.0;
    header = header.push(space().width(6));
    header = header.push(badge(
        format!("{} · {idx_ms:.1} ms", res.index_backend),
        t.accent,
        t.accent_soft,
    ));

    let mut content = column![header, h_divider(dark)].spacing(SP_SM);
    content = content.push(
        row![
            badge(
                "RustyFiles (rf-win-ops · rf-archive)",
                t.accent,
                t.accent_soft
            ),
            badge(
                format!(
                    "Glint ({} files{})",
                    res.glint_tree_files,
                    if res.snapshot_persisted {
                        " · saved"
                    } else {
                        ""
                    }
                ),
                t.info,
                t.info_soft
            ),
            badge("OpenDAL (Cloud)", t.accent, t.accent_soft),
            badge(
                if res.watcher_verified {
                    "Spacedrive (Watch Verified)"
                } else {
                    "Spacedrive (Watch Unavailable)"
                },
                t.info,
                t.info_soft
            ),
            badge("Rclone (Deferred)", t.text_muted, t.surface_elevated),
        ]
        .spacing(6)
        .wrap(),
    );
    if let Some(ref reason) = res.fallback_reason {
        content = content.push(components::callout_banner(
            Icon::Info,
            reason,
            t.info,
            t.info_soft,
        ));
    }

    let growth_label = match res.growth_delta_bytes {
        Some(0) => format!("No change ({} scans)", res.growth_points),
        Some(d) if d > 0 => format!(
            "+{} since last scan ({} scans)",
            format_bytes(d.cast_unsigned()),
            res.growth_points
        ),
        Some(d) => format!(
            "-{} since last scan ({} scans)",
            format_bytes(d.unsigned_abs()),
            res.growth_points
        ),
        None => format!("Baseline recorded ({} scan)", res.growth_points),
    };
    let startup_line = app.glint_startup.as_ref().map(|s| {
        format!(
            "Startup Glint snapshots: {} loaded ({} files, {} stale, {} corrupt removed, {} reconciled) in {} ms",
            s.loaded_snapshots,
            s.total_files,
            s.stale_count,
            s.corrupt_removed,
            s.reconciled_roots,
            s.elapsed_ms,
        )
    });

    content = content.push(
        row![
            text(format!(
                "Root: {}",
                crate::format::display_location(&res.report.root.display().to_string())
            ))
            .size(FS_CAPTION)
            .color(t.text_secondary)
            .width(Length::Fill),
            text(format!(
                "{} entries · {} ({analysis_ms:.1} ms scan) · {growth_label}",
                res.indexed_entries,
                format_bytes(res.report.total_bytes),
            ))
            .size(FS_MICRO)
            .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
    );
    if let Some(ref line) = startup_line {
        content = content.push(text(line.clone()).size(FS_MICRO).color(t.text_muted));
    }

    if let Some(ref vol) = res.report.volume {
        #[allow(clippy::cast_precision_loss)]
        let ratio = (vol.used_pct as f32 / 100.0).clamp(0.0, 1.0);
        content = content.push(
            column![
                row![
                    text("Volume Utilization")
                        .size(FS_CAPTION)
                        .color(t.text_secondary)
                        .width(Length::Fill),
                    text(format!(
                        "{} used / {} total ({}%)",
                        format_bytes(vol.used_bytes),
                        format_bytes(vol.total_bytes),
                        vol.used_pct
                    ))
                    .size(FS_MICRO)
                    .color(t.text_muted),
                ],
                charts::mini_capacity_bar(ratio, t.accent, dark),
            ]
            .spacing(4),
        );
    }

    // Squarified treemap strip (proportional visual blocks using RustyFiles `squarify`).
    // Labels are rendered only inside tiles wide enough to hold them cleanly (zero overlap).
    if !res.treemap_tiles.is_empty() {
        let total = res.report.total_bytes.max(1);
        let mut tiles_row = row![].spacing(4).width(Length::Fill);
        let mut legend = row![].spacing(10).align_y(Alignment::Center);
        for (i, tile) in res.treemap_tiles.iter().take(8).enumerate() {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let raw_pct = (tile.bytes.saturating_mul(100)) / total;
            #[allow(clippy::cast_possible_truncation)]
            let weight = raw_pct.max(3) as u16;
            let color = CAT_COLORS[i % CAT_COLORS.len()];
            let inner: Element<'_, Message> = if raw_pct >= 18 {
                column![
                    text(&tile.name)
                        .size(FS_MICRO)
                        .wrapping(text::Wrapping::None)
                        .color(Color::WHITE),
                    text(format_bytes(tile.bytes))
                        .size(FS_MICRO)
                        .color(Color::from_rgba(1.0, 1.0, 1.0, 0.88)),
                ]
                .spacing(1)
                .into()
            } else if raw_pct >= 9 {
                text(format!("{raw_pct}%"))
                    .size(FS_MICRO)
                    .color(Color::WHITE)
                    .into()
            } else {
                space().width(0).into()
            };
            let tile_el: Element<'_, Message> = if tile.is_dir
                && let Some(ref p) = tile.path
            {
                container(
                    iced::widget::button(container(inner).clip(true))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .padding([6, 8])
                        .style(move |_theme, _status| iced::widget::button::Style {
                            background: Some(iced::Background::Color(color)),
                            text_color: Color::WHITE,
                            border: iced::Border::default().rounded(6.0),
                            ..iced::widget::button::Style::default()
                        })
                        .on_press(Message::AnalyzePath(p.clone())),
                )
                .width(Length::FillPortion(weight))
                .height(58)
                .clip(true)
                .into()
            } else {
                container(inner)
                    .width(Length::FillPortion(weight))
                    .height(58)
                    .padding([6, 8])
                    .clip(true)
                    .style(theme::flat_surface(color, Color::TRANSPARENT, 6.0))
                    .into()
            };
            tiles_row = tiles_row.push(tile_el);
            legend = legend.push(
                row![
                    status_dot(color, 7.0),
                    text(format!("{} ({})", tile.name, format_bytes(tile.bytes)))
                        .size(FS_MICRO)
                        .color(t.text_secondary),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
        content = content.push(tiles_row);
        content = content.push(legend.wrap());
    }

    // Top folders & largest files side by side
    let mut folders_col =
        column![text("Top Folders").size(FS_CAPTION).color(t.text_primary),].spacing(4);
    for f in res.report.children.iter().take(6) {
        folders_col = folders_col.push(
            row![
                text(&f.name)
                    .size(FS_MICRO)
                    .color(t.text_secondary)
                    .width(Length::Fill),
                text(format!("{}%", f.share_pct))
                    .size(FS_MICRO)
                    .color(t.text_muted)
                    .width(36),
                text(format_bytes(f.bytes))
                    .size(FS_MICRO)
                    .color(t.text_primary),
            ]
            .spacing(SP_SM),
        );
    }

    let mut largest_col =
        column![text("Largest Files").size(FS_CAPTION).color(t.text_primary),].spacing(4);
    for lf in res.report.largest_files.iter().take(6) {
        largest_col = largest_col.push(
            row![
                text(&lf.name)
                    .size(FS_MICRO)
                    .color(t.text_secondary)
                    .width(Length::Fill),
                text(format_bytes(lf.size_bytes))
                    .size(FS_MICRO)
                    .color(t.text_primary),
            ]
            .spacing(SP_SM),
        );
    }

    content = content.push(
        row![
            container(folders_col).width(Length::Fill),
            container(largest_col).width(Length::Fill),
        ]
        .spacing(SP_LG),
    );

    card(content, dark).width(Length::Fill).into()
}
