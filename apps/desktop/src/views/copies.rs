//! Inspector for reviewed, non-destructive copy placement.

use iced::widget::{column, text, text_input};
use iced::{Element, Length};

use crate::components::{self, kv_row};
use crate::format::format_opt_bytes;
use crate::icons::Icon;
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{self, FS_MICRO, FS_SMALL, R_MD, SP_SM};

pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let verified = app
        .file_copies
        .as_ref()
        .is_some_and(|report| report.selected.content_id.is_some());
    let busy = app.copy_manager.loading || app.copy_manager.queuing || app.copies_loading;
    let mut body = column![
        text("Manage copies").size(FS_SMALL).color(t.text_primary),
        text("Create an additional copy. Existing files and backup locations are retained.")
            .size(FS_MICRO)
            .color(t.text_muted)
            .width(Length::Fill),
        text_input("/storage/folder/filename", &app.copy_manager.target_input)
            .padding([6, 8])
            .size(FS_MICRO)
            .width(Length::Fill)
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::CopyTargetInput)
            .on_submit(Message::PreviewCopyPlacement),
        components::secondary_btn(
            Icon::Eye,
            "Preview copy",
            dark,
            (verified && !busy && !app.copy_manager.target_input.trim().is_empty())
                .then_some(Message::PreviewCopyPlacement)
        ),
    ]
    .spacing(SP_SM)
    .width(Length::Fill);
    if !verified {
        body = body.push(
            text("Verification reads the whole file and may download cloud content.")
                .size(FS_MICRO)
                .color(t.warning)
                .width(Length::Fill),
        );
        if let Some(report) = &app.file_copies {
            body = body.push(components::secondary_btn(
                Icon::Check,
                "Verify selected file",
                dark,
                (!busy).then_some(Message::VerifyIndexedFile(report.selected.entry.id)),
            ));
        }
    }
    if busy {
        body = body.push(
            text(if app.copy_manager.queuing {
                "Rechecking and recording the reviewed plan…"
            } else {
                "Checking file locations…"
            })
            .size(FS_MICRO)
            .color(t.text_muted),
        );
        if app.verification_cancel.is_some() {
            body = body.push(components::secondary_btn(
                Icon::Close,
                "Cancel verification",
                dark,
                Some(Message::CancelFileVerification),
            ));
        }
    }
    if let Some(preview) = &app.copy_manager.preview {
        body = body
            .push(kv_row(
                "Transfer size",
                format_opt_bytes(Some(preview.transfer_bytes)),
                dark,
            ))
            .push(kv_row(
                "Space reclaimed",
                "0 B — existing copies retained",
                dark,
            ));
        for note in &preview.source_notes {
            body = body.push(
                text(note)
                    .size(FS_MICRO)
                    .color(t.warning)
                    .width(Length::Fill),
            );
        }
        for target in &preview.destinations {
            body = body.push(destination(target, dark));
        }
        body = body.push(components::primary_btn(
            Icon::Copy,
            "Queue this copy",
            dark,
            (preview.can_queue() && !busy).then_some(Message::QueueCopyPlacement),
        ));
        body = body.push(text("Queueing rechecks the preview. Transfer execution requires the selected content and never overwrites an existing file. Start queued work in Transfers.")
            .size(FS_MICRO).color(t.text_muted).width(Length::Fill));
    }
    body.into()
}

fn destination(
    target: &drivequilt_transfer::CopyDestinationPreview,
    dark: bool,
) -> Element<'_, Message> {
    use drivequilt_transfer::CopyDestinationState;
    let t = theme::tokens(dark);
    let status = match target.state {
        CopyDestinationState::Ready => "Ready to queue",
        CopyDestinationState::SameLocation => "Source already retained here",
        CopyDestinationState::Conflict => "Destination exists — preserved",
        CopyDestinationState::Unsupported => "Storage cannot accept this copy",
        CopyDestinationState::Unavailable => "Destination unavailable",
        CopyDestinationState::InsufficientSpace => "Insufficient reported space",
    };
    let mut body = column![
        text(target.destination.to_string())
            .size(FS_MICRO)
            .color(t.text_primary)
            .width(Length::Fill),
        text(status)
            .size(FS_MICRO)
            .color(if target.state == CopyDestinationState::Ready {
                t.accent
            } else {
                t.warning
            }),
        kv_row("Available", format_opt_bytes(target.available_bytes), dark),
        kv_row(
            "Pending bytes",
            format_opt_bytes(Some(target.pending_bytes)),
            dark
        ),
    ]
    .spacing(4)
    .width(Length::Fill);
    if target.quota_shared {
        body = body.push(
            text("Capacity is shared with other services.")
                .size(FS_MICRO)
                .color(t.text_muted),
        );
    }
    for note in &target.notes {
        body = body.push(
            text(note)
                .size(FS_MICRO)
                .color(t.text_muted)
                .width(Length::Fill),
        );
    }
    body.into()
}
