//! Client-Side Encryption Vault screen integrated directly with `drivequilt_crypto`.

use iced::widget::{checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::components::{self, badge, card, h_divider};
use crate::format::format_bytes;
use crate::icons::{self, Icon};
use crate::state::{DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, R_MD, SP_LG, SP_MD, SP_SM,
};

/// Renders the Encryption Vault screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = row![
        column![
            text("Encryption Vault").size(FS_TITLE).color(t.text_primary),
            text("Client-side chunked XChaCha20-Poly1305 + Argon2id encryption with offline recovery keys.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        if app.vault_handle.is_some() {
            components::secondary_btn(Icon::Lock, "Lock Vault", dark, Some(Message::VaultLock))
        } else {
            space().width(0).into()
        },
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    let notice = components::callout_banner(
        Icon::Shield,
        "Zero-knowledge note: losing both your passphrase and offline recovery key makes encrypted data permanently unrecoverable. Transparent OS Explorer encryption remains deferred until recovery guarantees are established.",
        t.text_secondary,
        t.surface_subtle,
    );

    let recovery_banner: Element<'_, Message> = if let Some(ref rk) = app.vault_recovery_once {
        card(
            column![
                row![
                    icons::icon(Icon::Key, 16.0, t.warning),
                    text("Save Your Offline Recovery Key Now")
                        .size(FS_SMALL)
                        .color(t.warning)
                        .width(Length::Fill),
                    components::secondary_btn(
                        Icon::Check,
                        "I Saved It",
                        dark,
                        Some(Message::VaultDismissRecovery),
                    ),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
                text(rk).size(FS_CAPTION).color(t.text_primary),
                text("This key is shown only once and is never persisted to disk.")
                    .size(FS_MICRO)
                    .color(t.text_muted),
            ]
            .spacing(6),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        space().height(0).into()
    };

    let body: Element<'_, Message> = if let Some(ref status) = app.vault_status {
        let mut list = column![].spacing(6);
        if status.files.is_empty() {
            list = list.push(
                text("Vault is unlocked and empty. Click 'Encrypt File' to protect a file.")
                    .size(FS_CAPTION)
                    .color(t.text_muted),
            );
        } else {
            for f in &status.files {
                let verify_path = f.path.clone();
                let dec_path = f.path.clone();
                let dec_name = f.name.clone();
                let up_path = f.path.clone();
                list = list.push(
                    row![
                        icons::icon(Icon::Lock, 14.0, t.accent),
                        text(&f.name)
                            .size(FS_CAPTION)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        text(format_bytes(f.size_bytes))
                            .size(FS_MICRO)
                            .color(t.text_muted),
                        components::secondary_btn(
                            Icon::CheckCircle,
                            "Verify",
                            dark,
                            Some(Message::VaultVerifyFile(verify_path)),
                        ),
                        components::secondary_btn(
                            Icon::Upload,
                            "Upload",
                            dark,
                            Some(Message::VaultUploadEncrypted(up_path)),
                        ),
                        components::primary_btn(
                            Icon::Download,
                            "Decrypt",
                            dark,
                            Some(Message::VaultDecryptPick(dec_path, dec_name)),
                        ),
                    ]
                    .spacing(SP_SM)
                    .align_y(Alignment::Center),
                );
            }
        }

        card(
            column![
                row![
                    column![
                        row![
                            text("Vault Unlocked").size(FS_BODY).color(t.text_primary),
                            badge("Unlocked", t.success, t.success_soft),
                            if status.recovery_enabled {
                                badge("Recovery Ready", t.info, t.info_soft)
                            } else {
                                space().width(0).into()
                            },
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text(format!(
                            "ID: {} · Folder: {}",
                            status.vault_id,
                            status.vault_dir.display()
                        ))
                        .size(FS_MICRO)
                        .color(t.text_muted),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    components::primary_btn(
                        Icon::Plus,
                        "Encrypt File",
                        dark,
                        Some(Message::VaultEncryptPick),
                    ),
                ]
                .spacing(SP_SM)
                .align_y(Alignment::Center),
                h_divider(dark),
                list,
                h_divider(dark),
                row![
                    text_input(
                        "Target provider ID for encrypted upload (e.g. personal)",
                        &app.vault_upload_provider,
                    )
                    .size(FS_SMALL)
                    .padding([7, 10])
                    .width(Length::Fill)
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::VaultUploadProviderInput),
                ],
                row![
                    text_input("Current passphrase", &app.vault_old_passphrase)
                        .secure(true)
                        .size(FS_SMALL)
                        .padding([7, 10])
                        .width(Length::Fill)
                        .style(theme::styled_input(dark, R_MD))
                        .on_input(Message::VaultOldPassphraseInput),
                    text_input("New passphrase", &app.vault_new_passphrase)
                        .secure(true)
                        .size(FS_SMALL)
                        .padding([7, 10])
                        .width(Length::Fill)
                        .style(theme::styled_input(dark, R_MD))
                        .on_input(Message::VaultNewPassphraseInput),
                    components::secondary_btn(
                        Icon::Key,
                        "Rotate Passphrase",
                        dark,
                        Some(Message::VaultRotatePassphrase),
                    ),
                ]
                .spacing(SP_SM),
            ]
            .spacing(SP_SM),
            dark,
        )
        .width(Length::Fill)
        .into()
    } else {
        card(
            column![
                text("Create or Unlock a Vault")
                    .size(FS_BODY)
                    .color(t.text_primary),
                h_divider(dark),
                text("Vault Folder")
                    .size(FS_CAPTION)
                    .color(t.text_secondary),
                row![
                    text_input(
                        "Choose a folder for your encrypted vault",
                        &app.vault_dir_input
                    )
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::VaultDirInput),
                    components::secondary_btn(
                        Icon::FolderOpen,
                        "Browse…",
                        dark,
                        Some(Message::VaultBrowseDir),
                    ),
                ]
                .spacing(SP_SM),
                text(if app.vault_use_recovery {
                    "Offline Recovery Key"
                } else {
                    "Passphrase"
                })
                .size(FS_CAPTION)
                .color(t.text_secondary),
                text_input(
                    if app.vault_use_recovery {
                        "Paste grouped recovery key"
                    } else {
                        "Enter vault passphrase (cleared on submit)"
                    },
                    &app.vault_secret_input,
                )
                .secure(true)
                .size(FS_SMALL)
                .padding([8, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::VaultSecretInput),
                checkbox(app.vault_use_recovery)
                    .label("Unlock using offline recovery key instead of passphrase")
                    .size(15)
                    .text_size(FS_CAPTION)
                    .style(theme::styled_checkbox(dark))
                    .on_toggle(Message::VaultUseRecoveryToggled),
                row![
                    space().width(Length::Fill),
                    components::secondary_btn(
                        Icon::Plus,
                        "Create New Vault",
                        dark,
                        (!app.vault_use_recovery).then_some(Message::VaultCreateSubmit),
                    ),
                    components::primary_btn(
                        Icon::Key,
                        "Unlock Vault",
                        dark,
                        Some(Message::VaultUnlockSubmit),
                    ),
                ]
                .spacing(SP_SM),
            ]
            .spacing(SP_MD),
            dark,
        )
        .width(Length::Fill)
        .into()
    };

    let content = column![header, notice, recovery_banner, body]
        .spacing(SP_LG)
        .width(Length::Fill);

    components::slim_scroll(
        container(content).padding([20, 24]).width(Length::Fill),
        dark,
    )
    .height(Length::Fill)
    .into()
}
