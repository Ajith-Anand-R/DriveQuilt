//! Connected Storage management & guided provider connection workflows.
//!
//! Credentials (OAuth client secrets, tokens, `WebDAV` passwords) are saved strictly
//! in the native OS keyring and never displayed or written to TOML config files.

use iced::widget::{button, checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::backend::ProviderSummary;
use crate::charts;
use crate::components::{self, badge, card, h_divider, provider_avatar};
use crate::format::{display_location, format_opt_bytes, provider_kind_label, usage_percent};
use crate::icons::{self, Icon};
use crate::state::{ConnectProviderKind, DriveQuiltApp, Message};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_MICRO, FS_SMALL, FS_TITLE, ICON_SM, R_MD, SP_LG, SP_MD, SP_SM,
};

/// Renders the Connected Storage screen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let header = row![
        column![
            text("Connected Storage")
                .size(FS_TITLE)
                .color(t.text_primary),
            text("Connect, test health, reauthenticate, and safely manage your storage accounts.")
                .size(FS_SMALL)
                .color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        components::secondary_btn(Icon::Refresh, "Refresh", dark, Some(Message::RefreshAll)),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Center);

    // Quick add provider tiles
    let add_strip = row![
        add_provider_tile(
            "local_fs",
            "Local Storage",
            "Mount folders or external drives",
            ConnectProviderKind::Local,
            dark,
        ),
        add_provider_tile(
            "google_drive",
            "Google Drive",
            "BYO OAuth2 PKCE browser login",
            ConnectProviderKind::GoogleDrive,
            dark,
        ),
        add_provider_tile(
            "alpha_cloud",
            "Alpha Cloud",
            "Authenticated WebDAV endpoint",
            ConnectProviderKind::AlphaCloud,
            dark,
        ),
        add_provider_tile(
            "webdav",
            "WebDAV Server",
            "Nextcloud, ownCloud, or NAS",
            ConnectProviderKind::WebDav,
            dark,
        ),
        add_provider_tile(
            "rclone",
            "rclone (70+ Clouds)",
            "Mega, pCloud, Proton, Box, S3…",
            ConnectProviderKind::Rclone,
            dark,
        ),
    ]
    .spacing(SP_MD);

    // Vault & OAuth client status banner
    let vault_ok = app.dashboard.as_ref().is_some_and(|d| d.vault_available);
    let oauth_ready = app
        .dashboard
        .as_ref()
        .is_some_and(|d| d.oauth_client_configured);
    let security_card = card(
        row![
            icons::icon(
                if vault_ok {
                    Icon::Shield
                } else {
                    Icon::AlertTriangle
                },
                18.0,
                if vault_ok { t.success } else { t.warning },
            ),
            column![
                text(if vault_ok {
                    "OS Credential Vault Ready"
                } else {
                    "OS Credential Vault Unavailable"
                })
                .size(FS_SMALL)
                .color(t.text_primary),
                text(if oauth_ready {
                    "Google Desktop OAuth client is configured in the OS keyring. Zero secrets appear in config.toml."
                } else {
                    "To sign in to Google Drive in-app, configure your BYO Google Desktop OAuth Client ID once."
                })
                .size(FS_MICRO)
                .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            badge(
                if oauth_ready {
                    "OAuth client saved"
                } else {
                    "OAuth optional"
                },
                if oauth_ready { t.success } else { t.text_muted },
                if oauth_ready {
                    t.success_soft
                } else {
                    t.surface_subtle
                },
            ),
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center),
        dark,
    )
    .width(Length::Fill);

    // Existing configured providers list
    let providers_section: Element<'_, Message> = if let Some(snap) = &app.dashboard {
        if snap.providers.is_empty() {
            card(
                components::empty_state(
                    Icon::HardDrive,
                    "No accounts connected yet",
                    "Choose one of the storage providers above to begin the guided connection flow.",
                    None,
                    dark,
                ),
                dark,
            )
            .width(Length::Fill)
            .into()
        } else {
            let mut col = column![].spacing(SP_MD).width(Length::Fill);
            for p in &snap.providers {
                col = col.push(account_card(
                    p,
                    app.testing_provider_id.as_deref() == Some(p.id.as_str()),
                    dark,
                ));
            }
            col.into()
        }
    } else {
        card(components::skeleton_rows(4, dark), dark)
            .width(Length::Fill)
            .into()
    };

    let content = column![
        header,
        components::section_header("Add a Storage Provider", None, None, dark),
        add_strip,
        security_card,
        components::section_header(
            "Configured Accounts",
            Some("Removing an account only disconnects it from DriveQuilt — your files are never deleted.".to_owned()),
            None,
            dark,
        ),
        providers_section,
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

fn add_provider_tile<'a>(
    kind_key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    modal: ConnectProviderKind,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let accent = theme::provider_color(kind_key, dark);
    button(
        container(
            column![
                row![
                    provider_avatar(kind_key, 34.0, dark),
                    space().width(Length::Fill),
                    icons::icon(Icon::Plus, ICON_SM, accent),
                ]
                .align_y(Alignment::Center),
                text(title).size(FS_SMALL).color(t.text_primary),
                text(subtitle).size(FS_MICRO).color(t.text_muted),
            ]
            .spacing(6),
        )
        .padding([12, 14])
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(0)
    .style(theme::btn_card(dark, false))
    .on_press(Message::OpenConnectModal(modal))
    .into()
}

fn account_card(p: &ProviderSummary, is_testing: bool, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let accent = theme::provider_color(&p.kind, dark);
    let (fg, bg, status_label) = if p.is_online {
        (t.success, t.success_soft, "Online")
    } else if p.needs_reauth {
        (t.warning, t.warning_soft, "Needs Sign In")
    } else {
        (t.warning, t.warning_soft, "Offline")
    };

    let mut actions = row![].spacing(6).align_y(Alignment::Center);
    actions = actions.push(components::secondary_btn(
        Icon::Wifi,
        if is_testing { "Testing…" } else { "Test" },
        dark,
        (!is_testing).then_some(Message::TestConnection(p.id.clone())),
    ));
    if p.kind == "google_drive" {
        actions = actions.push(components::primary_btn(
            Icon::Key,
            if p.needs_reauth {
                "Sign In"
            } else {
                "Reauthenticate"
            },
            dark,
            Some(Message::LoginGdrive(p.id.clone())),
        ));
    } else if p.kind == "rclone" {
        actions = actions.push(components::primary_btn(
            Icon::Key,
            "Reconnect",
            dark,
            Some(Message::OpenRcloneReconnect(p.id.clone())),
        ));
    }
    actions = actions.push(components::secondary_btn(
        Icon::FolderOpen,
        "Browse",
        dark,
        Some(Message::NavigateTo(format!("/{}", p.id))),
    ));
    actions = actions.push(components::danger_btn(
        Icon::Trash,
        "Remove",
        dark,
        false,
        Some(Message::RequestRemoveProvider(p.id.clone(), p.name.clone())),
    ));

    let pct = usage_percent(p.used_bytes, p.total_bytes);
    let quota_row: Element<'_, Message> = if let Some(percent) = pct {
        column![
            charts::mini_capacity_bar(percent / 100.0, accent, dark),
            text(format!(
                "{} used · {} available · {} total{}",
                format_opt_bytes(p.used_bytes),
                format_opt_bytes(p.available_bytes),
                format_opt_bytes(p.total_bytes),
                if p.is_shared { " (shared pool)" } else { "" }
            ))
            .size(FS_MICRO)
            .color(t.text_muted),
        ]
        .spacing(4)
        .into()
    } else {
        text(format!(
            "Capacity: {}{}",
            p.quota_status,
            if p.is_shared { " (shared quota)" } else { "" }
        ))
        .size(FS_MICRO)
        .color(t.text_muted)
        .into()
    };

    let mut meta_line = format!("ID: {} · {}", p.id, display_location(&p.location));
    if let Some(email) = &p.remote_email {
        use std::fmt::Write;
        let _ = write!(meta_line, " · Account: {email}");
    }
    if let Some(scope) = &p.scope_label {
        use std::fmt::Write;
        let _ = write!(meta_line, " · Scope: {scope}");
    }

    card(
        column![
            row![
                provider_avatar(&p.kind, 40.0, dark),
                column![
                    row![
                        text(&p.name).size(FS_BODY).color(t.text_primary),
                        badge(provider_kind_label(&p.kind), accent, t.surface_subtle),
                        badge(status_label, fg, bg),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(meta_line).size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(3)
                .width(Length::Fill),
                actions,
            ]
            .spacing(SP_MD)
            .align_y(Alignment::Center),
            h_divider(dark),
            quota_row,
        ]
        .spacing(SP_SM),
        dark,
    )
    .width(Length::Fill)
    .into()
}

/// Guided connection modal overlay rendered cleanly above the app shell.
#[must_use]
pub(crate) fn connect_modal_overlay(
    app: &DriveQuiltApp,
    kind: ConnectProviderKind,
    dark: bool,
) -> Element<'_, Message> {
    let dialog = match kind {
        ConnectProviderKind::Local => local_modal_body(app, dark),
        ConnectProviderKind::GoogleDrive => gdrive_modal_body(app, dark),
        ConnectProviderKind::AlphaCloud => webdav_modal_body(app, true, dark),
        ConnectProviderKind::WebDav => webdav_modal_body(app, false, dark),
        ConnectProviderKind::Rclone => rclone_modal_body(app, dark),
    };
    components::modal_overlay(dialog, 560.0, Message::CloseConnectModal, dark)
}

fn local_modal_body(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    column![
        components::modal_header(
            Icon::Laptop,
            "Connect Local Storage Folder",
            "Mount any local directory, drive, or synced folder with zero cloud upload.",
            Message::CloseConnectModal,
            dark,
        ),
        h_divider(dark),
        field_label("Folder Path", dark),
        row![
            text_input("C:\\Users\\You\\Documents", &app.add_local_path)
                .size(FS_SMALL)
                .padding([8, 10])
                .width(Length::Fill)
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::LocalPathInput),
            components::secondary_btn(
                Icon::FolderOpen,
                "Browse…",
                dark,
                Some(Message::BrowseLocalFolder),
            ),
        ]
        .spacing(SP_SM),
        row![
            column![
                field_label("Account Slug ID", dark),
                text_input("e.g. docs", &app.add_local_id)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::LocalIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("Display Name", dark),
                text_input("e.g. Documents", &app.add_local_name)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::LocalNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        components::callout_banner(
            Icon::Shield,
            "DriveQuilt reads folder contents locally. Removing a mounted folder never deletes files on disk.",
            t.text_secondary,
            t.surface_subtle,
        ),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CloseConnectModal)),
            components::primary_btn(
                Icon::Check,
                "Connect Folder",
                dark,
                Some(Message::AddLocalProvider),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD)
    .into()
}

fn gdrive_modal_body(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let oauth_ready = app
        .dashboard
        .as_ref()
        .is_some_and(|d| d.oauth_client_configured);

    let oauth_section: Element<'_, Message> = column![
        row![
            text("Step 1 · BYO Desktop OAuth Client").size(FS_CAPTION).color(t.text_primary).width(Length::Fill),
            badge(
                if oauth_ready { "Saved in Keyring" } else { "Required once" },
                if oauth_ready { t.success } else { t.warning },
                if oauth_ready { t.success_soft } else { t.warning_soft },
            ),
        ]
        .align_y(Alignment::Center),
        text("Create a 'Desktop app' OAuth Client ID in Google Cloud Console. Credentials are stored strictly in your OS keyring.")
            .size(FS_MICRO)
            .color(t.text_muted),
        text_input("Google OAuth Client ID", &app.oauth_client_id)
            .size(FS_SMALL)
            .padding([7, 10])
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::OAuthClientIdInput),
        row![
            text_input("Client Secret (optional)", &app.oauth_client_secret)
                .secure(true)
                .size(FS_SMALL)
                .padding([7, 10])
                .width(Length::Fill)
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::OAuthClientSecretInput),
            components::secondary_btn(Icon::Key, "Save Client", dark, Some(Message::SaveOAuthClient)),
        ]
        .spacing(SP_SM),
    ]
    .spacing(6)
    .into();

    column![
        components::modal_header(
            Icon::Cloud,
            "Connect Google Drive",
            "Secure OAuth2 PKCE loopback sign-in. Tokens never touch config files.",
            Message::CloseConnectModal,
            dark,
        ),
        h_divider(dark),
        oauth_section,
        h_divider(dark),
        text("Step 2 · Account Details & Permission Scope")
            .size(FS_CAPTION)
            .color(t.text_primary),
        row![
            column![
                field_label("Account Slug ID", dark),
                text_input("e.g. personal", &app.add_gdrive_id)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::GdriveIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("Display Name", dark),
                text_input("e.g. Personal Drive", &app.add_gdrive_name)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::GdriveNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        checkbox(app.add_gdrive_full)
            .label("Request full Drive access (off = restricted drive.file scope)")
            .size(15)
            .text_size(FS_CAPTION)
            .style(theme::styled_checkbox(dark))
            .on_toggle(Message::GdriveFullAccessToggled),
        components::callout_banner(
            Icon::Info,
            "After adding the account, click 'Sign In' on its card in Connected Storage to authorize in your browser.",
            t.info,
            t.info_soft,
        ),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CloseConnectModal)),
            components::primary_btn(
                Icon::Plus,
                "Add Google Drive",
                dark,
                Some(Message::AddGdriveAccount),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD)
    .into()
}

#[allow(clippy::too_many_lines)]
fn webdav_modal_body(app: &DriveQuiltApp, is_alpha: bool, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let title = if is_alpha {
        "Connect Alpha Cloud"
    } else {
        "Connect WebDAV Server"
    };
    let subtitle = if is_alpha {
        "Connect your Alpha Cloud WebDAV endpoint with OS-keyring password storage."
    } else {
        "Connect Nextcloud, ownCloud, Synology NAS, or any standard WebDAV server."
    };
    let placeholder_url = if is_alpha {
        "https://cloud.example.com/dav/"
    } else {
        "https://nas.example.com/remote.php/dav/files/user/"
    };

    column![
        components::modal_header(
            if is_alpha { Icon::Layers } else { Icon::Globe },
            title,
            subtitle,
            Message::CloseConnectModal,
            dark,
        ),
        h_divider(dark),
        row![
            column![
                field_label("Account Slug ID", dark),
                text_input(
                    if is_alpha { "e.g. alpha" } else { "e.g. nas" },
                    &app.add_dav_id,
                )
                .size(FS_SMALL)
                .padding([8, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::DavIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("Display Name", dark),
                text_input(
                    if is_alpha {
                        "e.g. Alpha Cloud"
                    } else {
                        "e.g. Home NAS"
                    },
                    &app.add_dav_name,
                )
                .size(FS_SMALL)
                .padding([8, 10])
                .style(theme::styled_input(dark, R_MD))
                .on_input(Message::DavNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        row![
            column![
                field_label("Endpoint URL", dark),
                text_input(placeholder_url, &app.add_dav_endpoint)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::DavEndpointInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(4)),
            column![
                field_label("Root Path", dark),
                text_input("/", &app.add_dav_root)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::DavRootInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(1)),
        ]
        .spacing(SP_MD),
        row![
            column![
                field_label("Username", dark),
                text_input("Username", &app.add_dav_username)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::DavUsernameInput),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                field_label("Password / App Password", dark),
                text_input("Stored strictly in OS keyring", &app.add_dav_password)
                    .secure(true)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::DavPasswordInput),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(SP_MD),
        row![
            checkbox(app.add_dav_test_first)
                .label("Test connection before saving")
                .size(15)
                .text_size(FS_CAPTION)
                .style(theme::styled_checkbox(dark))
                .on_toggle(Message::DavTestFirstToggled),
            space().width(Length::Fill),
            checkbox(app.add_dav_allow_http)
                .label("Allow insecure HTTP")
                .size(15)
                .text_size(FS_CAPTION)
                .style(theme::styled_checkbox(dark))
                .on_toggle(Message::DavAllowHttpToggled),
        ]
        .align_y(Alignment::Center),
        components::callout_banner(
            Icon::Lock,
            "Passwords are cleared from memory on submit and saved exclusively inside your OS credential vault.",
            t.text_secondary,
            t.surface_subtle,
        ),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CloseConnectModal)),
            components::primary_btn(
                Icon::Check,
                if is_alpha {
                    "Connect Alpha Cloud"
                } else {
                    "Connect WebDAV"
                },
                dark,
                Some(Message::AddWebDavProvider(is_alpha)),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD)
    .into()
}

fn field_label<'a>(label: &'static str, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    text(label).size(FS_CAPTION).color(t.text_secondary).into()
}

#[allow(clippy::too_many_lines)]
fn rclone_modal_body(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);
    let catalog_summary: Element<'_, Message> = if let Some(ref cat) = app.rclone_catalog {
        let q = app.rclone_filter.trim().to_ascii_lowercase();
        let matches: Vec<&str> = cat
            .backends
            .iter()
            .filter(|b| {
                q.is_empty()
                    || b.name.to_ascii_lowercase().contains(&q)
                    || b.description.to_ascii_lowercase().contains(&q)
            })
            .take(8)
            .map(|b| b.name.as_str())
            .collect();
        let mut chip_row = row![].spacing(6);
        for name in matches {
            let active = app.add_rclone_backend == name;
            chip_row = chip_row.push(
                button(text(name.to_owned()).size(FS_MICRO))
                    .padding([4, 8])
                    .style(theme::btn_chip(dark, active))
                    .on_press(Message::RcloneBackendSelect(name.to_owned())),
            );
        }
        column![
            text(format!(
                "Detected rclone {} ({} backends compiled) — {}",
                cat.version,
                cat.backends.len(),
                cat.binary_path
            ))
            .size(FS_MICRO)
            .color(t.success),
            text_input(
                "Filter backends (e.g. mega, pcloud, proton, s3…)",
                &app.rclone_filter
            )
            .size(FS_SMALL)
            .padding([6, 10])
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::RcloneFilterInput),
            chip_row,
        ]
        .spacing(6)
        .into()
    } else if let Some(ref err) = app.rclone_catalog_error {
        components::callout_banner(Icon::AlertTriangle, err, t.warning, t.warning_soft)
    } else {
        row![
            text("Click Discover Backends to enumerate installed rclone providers dynamically.")
                .size(FS_MICRO)
                .color(t.text_muted)
                .width(Length::Fill),
            components::secondary_btn(
                Icon::Search,
                "Discover Backends",
                dark,
                Some(Message::DiscoverRcloneBackends),
            ),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center)
        .into()
    };

    column![
        components::modal_header(
            Icon::Cloud,
            "Connect rclone Cloud Provider",
            "Supports 70+ cloud backends over authenticated loopback RC with zero plaintext config files.",
            Message::CloseConnectModal,
            dark,
        ),
        h_divider(dark),
        catalog_summary,
        row![
            column![
                field_label("Account Slug ID", dark),
                text_input("e.g. mega-backup", &app.add_rclone_id)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneIdInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("Display Name", dark),
                text_input("e.g. Mega Backup", &app.add_rclone_name)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneNameInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        row![
            column![
                field_label("Backend Type", dark),
                text_input("e.g. mega, pcloud, s3, local", &app.add_rclone_backend)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneBackendSelect),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                field_label("Remote Root Path", dark),
                text_input("optional subfolder", &app.add_rclone_root)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneRootInput),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(SP_MD),
        field_label("Non-Secret Options (key=value; key=value)", dark),
        text_input("e.g. user=you@example.com; region=auto", &app.add_rclone_options)
            .size(FS_SMALL)
            .padding([8, 10])
            .style(theme::styled_input(dark, R_MD))
            .on_input(Message::RcloneOptionsInput),
        row![
            column![
                field_label("Secret Option Key (optional)", dark),
                text_input("e.g. pass or token", &app.add_rclone_secret_key)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneSecretKeyInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("Secret Value (OS Keyring Only)", dark),
                text_input("Never written to config.toml", &app.add_rclone_secret_val)
                    .secure(true)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneSecretValInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        checkbox(app.add_rclone_obscure)
            .label("Obscure password fields in rclone memory")
            .size(15)
            .text_size(FS_CAPTION)
            .style(theme::styled_checkbox(dark))
            .on_toggle(Message::RcloneObscureToggled),
        row![
            space().width(Length::Fill),
            components::secondary_btn(Icon::Close, "Cancel", dark, Some(Message::CloseConnectModal)),
            components::primary_btn(
                Icon::Check,
                "Connect rclone Provider",
                dark,
                Some(Message::AddRcloneProvider),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_SM)
    .into()
}

/// Modal overlay to update an existing `rclone` provider's secret in the OS keyring.
#[must_use]
pub(crate) fn rclone_reconnect_overlay<'a>(
    app: &'a DriveQuiltApp,
    provider_id: &'a str,
    dark: bool,
) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let dialog = column![
        components::modal_header(
            Icon::Key,
            "Reconnect rclone Provider",
            "Update credentials in the OS keyring without removing your provider ID or backup pairs.",
            Message::CloseRcloneReconnect,
            dark,
        ),
        h_divider(dark),
        text(format!("Account ID: {provider_id}"))
            .size(FS_SMALL)
            .color(t.text_primary),
        row![
            column![
                field_label("Secret Option Key", dark),
                text_input("e.g. pass or token", &app.add_rclone_secret_key)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneSecretKeyInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                field_label("New Secret Value (OS Keyring Only)", dark),
                text_input("Never written to config.toml", &app.add_rclone_secret_val)
                    .secure(true)
                    .size(FS_SMALL)
                    .padding([8, 10])
                    .style(theme::styled_input(dark, R_MD))
                    .on_input(Message::RcloneSecretValInput),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(SP_MD),
        components::callout_banner(
            Icon::Lock,
            "The new secret is cleared from memory on submit and saved exclusively inside your OS credential vault.",
            t.text_secondary,
            t.surface_subtle,
        ),
        row![
            space().width(Length::Fill),
            components::secondary_btn(
                Icon::Close,
                "Cancel",
                dark,
                Some(Message::CloseRcloneReconnect),
            ),
            components::primary_btn(
                Icon::Check,
                "Save Credentials",
                dark,
                Some(Message::SubmitRcloneReconnect),
            ),
        ]
        .spacing(SP_SM),
    ]
    .spacing(SP_MD);
    components::modal_overlay(dialog.into(), 520.0, Message::CloseRcloneReconnect, dark)
}
