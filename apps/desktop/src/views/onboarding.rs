//! First Launch onboarding experience displayed when zero storage providers are connected.

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};

use crate::components::{self, provider_avatar};
use crate::icons::{self, Icon};
use crate::state::{ConnectProviderKind, DriveQuiltApp, Message};
use crate::theme::{
    self, FS_CAPTION, FS_DISPLAY, FS_HEADING, FS_MICRO, FS_SMALL, ICON_SM, R_LG, R_PILL, R_XL,
    SP_LG, SP_SM, SP_XL,
};

struct ProviderOption {
    kind_key: &'static str,
    title: &'static str,
    description: &'static str,
    detail: &'static str,
    available: Option<ConnectProviderKind>,
}

const PRIMARY_PROVIDERS: [ProviderOption; 4] = [
    ProviderOption {
        kind_key: "google_drive",
        title: "Google Drive",
        description: "Connect one or more Google accounts using secure PKCE browser sign-in.",
        detail: "Restricted drive.file scope by default · Tokens stay in OS keyring",
        available: Some(ConnectProviderKind::GoogleDrive),
    },
    ProviderOption {
        kind_key: "local_fs",
        title: "Local Storage",
        description: "Mount local folders, external SSDs, or synced directories into DriveQuilt.",
        detail: "Zero cloud upload · Instant metadata indexing & offline browsing",
        available: Some(ConnectProviderKind::Local),
    },
    ProviderOption {
        kind_key: "alpha_cloud",
        title: "Alpha Cloud",
        description: "Connect to your Alpha Cloud instance over authenticated WebDAV.",
        detail: "App passwords stored strictly in your OS credential vault",
        available: Some(ConnectProviderKind::AlphaCloud),
    },
    ProviderOption {
        kind_key: "webdav",
        title: "WebDAV Server",
        description: "Link Nextcloud, ownCloud, Synology NAS, or any standard WebDAV endpoint.",
        detail: "HTTPS enforced by default · Optional pre-save connection test",
        available: Some(ConnectProviderKind::WebDav),
    },
];

const PLANNED_PROVIDERS: [(&str, &str); 5] = [
    ("OneDrive", "Planned — Phase 7+"),
    ("Dropbox", "Planned — Phase 7+"),
    ("S3-Compatible", "Planned — Phase 7+"),
    ("SFTP / SSH", "Planned — Phase 7+"),
    ("SMB", "Planned — Phase 7+"),
];

/// Renders the welcoming first-launch screen instead of an empty zeroed dashboard.
#[must_use]
pub(crate) fn view(app: &DriveQuiltApp, dark: bool) -> Element<'_, Message> {
    let t = theme::tokens(dark);

    let logo_badge = container(icons::icon(Icon::BrandLogo, 24.0, t.accent))
        .width(46)
        .height(46)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            t.accent_soft,
            Color::from_rgba(t.accent.r, t.accent.g, t.accent.b, 0.28),
            R_XL,
        ));

    let hero = column![
        logo_badge,
        text("Welcome to DriveQuilt")
            .size(FS_DISPLAY)
            .color(t.text_primary),
        text("All your storage. One place.")
            .size(FS_HEADING)
            .color(t.accent),
        container(
            text("Unify local drives, Google Drive accounts, Alpha Cloud, and WebDAV servers in a fast, private, native desktop workspace with encrypted OS keyring storage and instant offline search.")
                .size(FS_SMALL)
                .color(t.text_secondary)
                .align_x(Alignment::Center),
        )
        .max_width(580),
    ]
    .spacing(5)
    .align_x(Alignment::Center);

    let top_row = row![
        provider_card(&PRIMARY_PROVIDERS[0], dark),
        provider_card(&PRIMARY_PROVIDERS[1], dark),
    ]
    .spacing(SP_LG);

    let second_row = row![
        provider_card(&PRIMARY_PROVIDERS[2], dark),
        provider_card(&PRIMARY_PROVIDERS[3], dark),
    ]
    .spacing(SP_LG);

    // Honestly labeled planned integrations strip
    let mut planned_pills = row![].spacing(SP_SM).align_y(Alignment::Center);
    for (name, status) in PLANNED_PROVIDERS {
        planned_pills = planned_pills.push(
            container(
                row![
                    icons::icon(Icon::Server, 12.0, t.text_muted),
                    text(name).size(FS_CAPTION).color(t.text_secondary),
                    text("·").size(FS_CAPTION).color(t.text_disabled),
                    text(status).size(FS_MICRO).color(t.text_muted),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(theme::flat_surface(
                t.surface_subtle,
                t.border_subtle,
                R_PILL,
            )),
        );
    }

    let trust_strip = row![
        trust_item(Icon::Shield, "Credentials stay in your OS keyring", dark),
        trust_item(
            Icon::Database,
            "Local SQLite metadata & offline search",
            dark
        ),
        trust_item(Icon::Lock, "Zero telemetry, zero cloud middleman", dark),
    ]
    .spacing(SP_XL)
    .align_y(Alignment::Center);

    let skip_row = row![components::secondary_btn(
        Icon::ExternalLink,
        "Explore Empty Dashboard",
        dark,
        Some(Message::DismissOnboarding),
    ),]
    .align_y(Alignment::Center);

    let inner = column![
        hero,
        column![top_row, second_row].spacing(12).width(Length::Fill),
        container(
            column![
                text("UPCOMING INTEGRATIONS (NOT YET IMPLEMENTED)")
                    .size(FS_MICRO)
                    .color(t.text_muted),
                planned_pills,
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .align_x(Alignment::Center)
        .style(theme::flat_surface(t.surface, t.border_subtle, R_LG)),
        trust_strip,
        skip_row,
    ]
    .spacing(12)
    .max_width(960)
    .width(Length::Fill)
    .align_x(Alignment::Center);

    let _ = app;
    components::slim_scroll(
        container(inner)
            .width(Length::Fill)
            .padding([16, 24])
            .align_x(Alignment::Center),
        dark,
    )
    .height(Length::Fill)
    .into()
}

fn provider_card<'a>(opt: &'static ProviderOption, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    let accent = theme::provider_color(opt.kind_key, dark);
    let action_badge = components::badge("Available", t.success, t.success_soft);

    let body = column![
        row![
            provider_avatar(opt.kind_key, 42.0, dark),
            space().width(Length::Fill),
            action_badge,
        ]
        .align_y(Alignment::Center),
        text(opt.title).size(FS_HEADING).color(t.text_primary),
        text(opt.description).size(FS_SMALL).color(t.text_secondary),
        container(
            row![
                icons::icon(Icon::CheckCircle, 12.0, accent),
                text(opt.detail).size(FS_MICRO).color(t.text_muted),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 0]),
        row![
            text("Connect").size(FS_SMALL).color(accent),
            icons::icon(Icon::ArrowRight, ICON_SM, accent),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    ]
    .spacing(SP_SM);

    let msg = opt.available.map(Message::OpenConnectModal);
    let mut b = button(container(body).padding([14, 18]).width(Length::Fill))
        .width(Length::Fill)
        .padding(0)
        .style(theme::btn_card(dark, false));
    if let Some(m) = msg {
        b = b.on_press(m);
    }
    b.into()
}

fn trust_item<'a>(ic: Icon, label: &'static str, dark: bool) -> Element<'a, Message> {
    let t = theme::tokens(dark);
    row![
        icons::icon(ic, ICON_SM, t.accent),
        text(label).size(FS_CAPTION).color(t.text_muted),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}
