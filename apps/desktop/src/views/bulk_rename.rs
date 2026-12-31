//! Bulk rename modal powered directly by `drivequilt_native_ops::rename` (`RustyFiles`).
//!
//! Features live preview, collision detection, reserved-name safety, swap-safe planning,
//! and one-click undo of the last completed batch.

use drivequilt_native_ops::{CaseKind, RenameItem, RenameMode, RenameSpec, compute_bulk_rename};
use iced::widget::{button, checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, h_divider};
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{self, FS_CAPTION, FS_MICRO, FS_SMALL, R_MD, R_SM, SP_MD, SP_SM};

/// Active bulk rename mode selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BulkRenameModeKind {
    #[default]
    FindReplace,
    Pattern,
    PrefixSuffix,
    Case,
}

/// Flag bundle for bulk rename options.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BulkRenameFlags {
    pub(crate) case_insensitive: bool,
    pub(crate) use_regex: bool,
    pub(crate) include_ext: bool,
}

/// Interactive state for the Bulk Rename modal.
#[derive(Debug, Clone, Default)]
pub(crate) struct BulkRenameState {
    pub(crate) open: bool,
    pub(crate) dir_virtual_path: String,
    pub(crate) items: Vec<RenameItem>,
    pub(crate) existing_siblings: Vec<String>,
    pub(crate) mode_kind: BulkRenameModeKind,
    pub(crate) find: String,
    pub(crate) replace: String,
    pub(crate) pattern: String,
    pub(crate) prefix: String,
    pub(crate) suffix: String,
    pub(crate) case_kind: CaseKindOption,
    pub(crate) flags: BulkRenameFlags,
    pub(crate) busy: bool,
}

/// Wrapper for `CaseKind` with `Default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CaseKindOption {
    #[default]
    Lower,
    Upper,
    Title,
}

impl BulkRenameState {
    /// Builds a [`RenameSpec`] from current form controls.
    #[must_use]
    pub(crate) fn to_spec(&self) -> RenameSpec {
        let mode = match self.mode_kind {
            BulkRenameModeKind::FindReplace => RenameMode::FindReplace {
                find: self.find.clone(),
                replace: self.replace.clone(),
                case_insensitive: self.flags.case_insensitive,
                regex: self.flags.use_regex,
            },
            BulkRenameModeKind::Pattern => RenameMode::Pattern {
                pattern: if self.pattern.is_empty() {
                    "{name}_{n:03}".to_owned()
                } else {
                    self.pattern.clone()
                },
                start: 1,
                step: 1,
            },
            BulkRenameModeKind::PrefixSuffix => RenameMode::PrefixSuffix {
                prefix: self.prefix.clone(),
                suffix: self.suffix.clone(),
            },
            BulkRenameModeKind::Case => RenameMode::Case(match self.case_kind {
                CaseKindOption::Lower => CaseKind::Lower,
                CaseKindOption::Upper => CaseKind::Upper,
                CaseKindOption::Title => CaseKind::Title,
            }),
        };
        RenameSpec {
            mode,
            include_ext: self.flags.include_ext,
            existing: self.existing_siblings.clone(),
        }
    }

    /// Computes live preview rows `(old_name, Result<new_name, err_text>)`.
    #[must_use]
    pub(crate) fn preview(&self) -> Vec<(String, Result<String, String>)> {
        let spec = self.to_spec();
        let computed = compute_bulk_rename(&self.items, &spec);
        self.items
            .iter()
            .zip(computed)
            .map(|(it, res)| (it.name.clone(), res.map_err(|e| e.to_string())))
            .collect()
    }
}

/// Renders the Bulk Rename modal overlay.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn modal_overlay(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let br = &app.bulk_rename;
    let preview = br.preview();
    let has_errors = preview.iter().any(|(_, r)| r.is_err());
    let changed_count = preview
        .iter()
        .filter(|(old, r)| r.as_ref().is_ok_and(|new| new != old))
        .count();

    let mode_tabs = row![
        mode_chip(
            "Find & Replace",
            BulkRenameModeKind::FindReplace,
            br.mode_kind,
            dark
        ),
        mode_chip("Pattern", BulkRenameModeKind::Pattern, br.mode_kind, dark),
        mode_chip(
            "Prefix / Suffix",
            BulkRenameModeKind::PrefixSuffix,
            br.mode_kind,
            dark
        ),
        mode_chip("Case", BulkRenameModeKind::Case, br.mode_kind, dark),
    ]
    .spacing(6);

    let inputs: Element<'_, Message> = match br.mode_kind {
        BulkRenameModeKind::FindReplace => column![
            row![
                text_input("Find…", &br.find)
                    .size(FS_SMALL)
                    .padding([7, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::BulkRenameFindChanged),
                text_input("Replace with…", &br.replace)
                    .size(FS_SMALL)
                    .padding([7, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::BulkRenameReplaceChanged),
            ]
            .spacing(SP_SM),
            row![
                checkbox(br.flags.case_insensitive)
                    .label("Case insensitive")
                    .size(15)
                    .style(theme::styled_checkbox(dark))
                    .on_toggle(Message::BulkRenameToggleIgnoreCase),
                checkbox(br.flags.use_regex)
                    .label("Regex")
                    .size(15)
                    .style(theme::styled_checkbox(dark))
                    .on_toggle(Message::BulkRenameToggleRegex),
                checkbox(br.flags.include_ext)
                    .label("Include extension")
                    .size(15)
                    .style(theme::styled_checkbox(dark))
                    .on_toggle(Message::BulkRenameToggleIncludeExt),
            ]
            .spacing(SP_MD),
        ]
        .spacing(SP_SM)
        .into(),
        BulkRenameModeKind::Pattern => column![
            text_input("Pattern e.g. photo_{n:03}_{today}", &br.pattern)
                .size(FS_SMALL)
                .padding([7, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::BulkRenamePatternChanged),
            text("Tokens: {name} stem · {ext} extension · {n} / {n:03} counter · {date} modified · {today}")
                .size(FS_MICRO)
                .color(t.text_muted),
        ]
        .spacing(6)
        .into(),
        BulkRenameModeKind::PrefixSuffix => row![
            text_input("Prefix…", &br.prefix)
                .size(FS_SMALL)
                .padding([7, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::BulkRenamePrefixChanged),
            text_input("Suffix…", &br.suffix)
                .size(FS_SMALL)
                .padding([7, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::BulkRenameSuffixChanged),
        ]
        .spacing(SP_SM)
        .into(),
        BulkRenameModeKind::Case => row![
            case_chip("lowercase", CaseKindOption::Lower, br.case_kind, dark),
            case_chip("UPPERCASE", CaseKindOption::Upper, br.case_kind, dark),
            case_chip("Title Case", CaseKindOption::Title, br.case_kind, dark),
            space().width(Length::Fill),
            checkbox(br.flags.include_ext)
                .label("Include extension")
                .size(15)
                .style(theme::styled_checkbox(dark))
                .on_toggle(Message::BulkRenameToggleIncludeExt),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center)
        .into(),
    };

    let mut preview_col = column![].spacing(4);
    for (old, res) in preview.iter().take(40) {
        let right: Element<'_, Message> = match res {
            Ok(new) if new == old => text(new.clone()).size(FS_MICRO).color(t.text_muted).into(),
            Ok(new) => text(new.clone()).size(FS_MICRO).color(t.success).into(),
            Err(err) => badge(err.clone(), t.danger, t.danger_soft),
        };
        preview_col = preview_col.push(
            container(
                row![
                    text(old.clone())
                        .size(FS_MICRO)
                        .color(t.text_secondary)
                        .width(Length::FillPortion(5)),
                    text("→").size(FS_MICRO).color(t.text_disabled),
                    container(right).width(Length::FillPortion(6)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 8])
            .style(theme::flat_surface(t.surface_subtle, t.border_subtle, R_SM)),
        );
    }

    let can_apply = !br.busy && !has_errors && changed_count > 0;
    let body = column![
        components::modal_header(
            Icon::Folder,
            "Bulk Rename",
            "Swap-safe preview powered by RustyFiles rename engine",
            Message::CloseBulkRename,
            dark,
        ),
        h_divider(dark),
        mode_tabs,
        inputs,
        text(format!(
            "Preview ({} item(s), {changed_count} change(s))",
            br.items.len()
        ))
        .size(FS_CAPTION)
        .color(t.text_secondary),
        container(components::slim_scroll(preview_col, dark))
            .max_height(240)
            .width(Length::Fill),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CloseBulkRename)),
            components::primary_btn(
                Icon::Check,
                if br.busy {
                    "Renaming…"
                } else {
                    "Apply Rename"
                },
                dark,
                can_apply.then_some(Message::ApplyBulkRename),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);

    components::modal_overlay(body.into(), 640.0, Message::CloseBulkRename, dark)
}

fn mode_chip<'a>(
    label: &'static str,
    target: BulkRenameModeKind,
    active: BulkRenameModeKind,
    dark: bool,
) -> Element<'a, Message> {
    button(text(label).size(FS_MICRO))
        .padding([5, 10])
        .style(theme::btn_chip(dark, target == active))
        .on_press(Message::BulkRenameModeChanged(target))
        .into()
}

fn case_chip<'a>(
    label: &'static str,
    target: CaseKindOption,
    active: CaseKindOption,
    dark: bool,
) -> Element<'a, Message> {
    button(text(label).size(FS_MICRO))
        .padding([5, 10])
        .style(theme::btn_chip(dark, target == active))
        .on_press(Message::BulkRenameCaseChanged(target))
        .into()
}
