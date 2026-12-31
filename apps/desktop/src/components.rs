//! Reusable styled UI components for `DriveQuilt` Desktop.
//!
//! Keeps every screen visually cohesive by centralizing badges, avatars,
//! icon buttons, section headers, empty states, skeletons, and overlays.

use iced::widget::{
    button, column, container, mouse_area, row, rule, scrollable, space, text, tooltip,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::icons::{self, Icon};
use crate::theme::{
    self, FS_BODY, FS_CAPTION, FS_HEADING, FS_MICRO, FS_SMALL, ICON_LG, ICON_MD, ICON_SM, R_LG,
    R_MD, R_PILL, R_SM, SP_LG, SP_MD, SP_SM, SP_XL, SP_XS,
};

/// Wraps an element with a crisp styled tooltip.
#[must_use]
pub(crate) fn with_tooltip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let tip = container(text(label.into()).size(FS_CAPTION).color(t.text_primary))
        .padding([5, 9])
        .style(theme::elevated_style(dark, R_SM));
    tooltip(content, tip, position).gap(6).into()
}

/// Bordered primary card container.
#[must_use]
pub(crate) fn card<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    dark: bool,
) -> container::Container<'a, M> {
    container(content)
        .padding(SP_LG)
        .style(theme::card_style(dark))
}

/// Compact card container for dense dashboard rows and lists.
#[must_use]
pub(crate) fn card_compact<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    dark: bool,
) -> container::Container<'a, M> {
    container(content)
        .padding([12, 14])
        .style(theme::card_style(dark))
}

/// Pill badge with soft tinted background and accessible foreground text.
#[must_use]
pub(crate) fn badge<'a, M: 'a>(label: impl Into<String>, fg: Color, bg: Color) -> Element<'a, M> {
    let border = Color::from_rgba(fg.r, fg.g, fg.b, 0.25);
    container(text(label.into()).size(FS_MICRO).color(fg))
        .padding([3, 8])
        .style(theme::badge_style(bg, border))
        .into()
}

/// Small semantic status dot paired alongside text labels.
#[must_use]
pub(crate) fn status_dot<'a, M: 'a>(color: Color, size: f32) -> Element<'a, M> {
    container(space().width(size).height(size))
        .style(theme::badge_style(color, Color::TRANSPARENT))
        .into()
}

/// Circular or squircle provider icon avatar tinted with its restrained brand color.
#[must_use]
pub(crate) fn provider_avatar<'a, M: 'a>(kind: &str, size: f32, dark: bool) -> Element<'a, M> {
    let accent = theme::provider_color(kind, dark);
    let bg = Color::from_rgba(accent.r, accent.g, accent.b, if dark { 0.16 } else { 0.12 });
    let ic = icons::icon_for_provider(kind);
    let icon_sz = (size * 0.54).round();
    container(icons::icon(ic, icon_sz, accent))
        .width(size)
        .height(size)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            bg,
            Color::from_rgba(accent.r, accent.g, accent.b, 0.22),
            (size * 0.26).round(),
        ))
        .into()
}

/// Color-coded native file or folder icon (no heavy background box clutter on compact lists).
#[must_use]
pub(crate) fn file_icon_color(name: &str, is_dir: bool, kind_label: &str, dark: bool) -> Color {
    let t = theme::tokens(dark);
    if is_dir {
        return match kind_label {
            "local_fs" | "local" | "fixed" | "google_drive" | "gdrive" | "alpha_cloud"
            | "webdav" => theme::provider_color(kind_label, dark),
            "removable" => t.warning,
            "remote" => t.info,
            // Warm recognizable desktop folder amber/gold (distinct from teal brand accent)
            _ if dark => Color::from_rgb(0.898, 0.706, 0.302), // #E5B44D
            _ => Color::from_rgb(0.808, 0.569, 0.145),         // #CE9125
        };
    }
    let ic = icons::icon_for_file(name, false, kind_label);
    let ext = crate::format::file_extension(name);
    if ext.as_deref() == Some("pdf") {
        return if dark {
            Color::from_rgb(0.945, 0.459, 0.459)
        } else {
            Color::from_rgb(0.780, 0.196, 0.196)
        };
    }
    match ic {
        Icon::FileImage => t.emerald,
        Icon::FileVideo => {
            if dark {
                Color::from_rgb(0.686, 0.545, 0.969)
            } else {
                Color::from_rgb(0.478, 0.255, 0.851)
            }
        }
        Icon::FileText => t.info,
        Icon::FileAudio => t.warning,
        Icon::FileCode => t.accent,
        Icon::FileArchive => {
            if dark {
                Color::from_rgb(0.886, 0.608, 0.322)
            } else {
                Color::from_rgb(0.722, 0.416, 0.118)
            }
        }
        Icon::FileSheet => t.success,
        _ => t.text_secondary,
    }
}

/// Crisp unboxed vector icon for dense native desktop list rows.
#[must_use]
pub(crate) fn file_icon_plain<'a, M: 'a>(
    name: &str,
    is_dir: bool,
    kind_label: &str,
    size: f32,
    dark: bool,
) -> Element<'a, M> {
    let ic = icons::icon_for_file(name, is_dir, kind_label);
    let color = file_icon_color(name, is_dir, kind_label, dark);
    icons::icon(ic, size, color)
}

/// Subtle tinted icon badge for file entries inside Grid tiles and Details inspector.
#[must_use]
pub(crate) fn file_icon_tile<'a, M: 'a>(
    name: &str,
    is_dir: bool,
    kind_label: &str,
    tile_size: f32,
    dark: bool,
) -> Element<'a, M> {
    let ic = icons::icon_for_file(name, is_dir, kind_label);
    let color = file_icon_color(name, is_dir, kind_label, dark);
    let bg = Color::from_rgba(color.r, color.g, color.b, if dark { 0.14 } else { 0.10 });
    container(icons::icon(ic, (tile_size * 0.58).round(), color))
        .width(tile_size)
        .height(tile_size)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            bg,
            Color::TRANSPARENT,
            (tile_size * 0.22).round(),
        ))
        .into()
}

/// Ghost icon button with optional active tint and tooltip.
#[must_use]
pub(crate) fn icon_btn<'a, M: Clone + 'a>(
    ic: Icon,
    tip: &'static str,
    dark: bool,
    active: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let fg = if on_press.is_none() {
        t.text_disabled
    } else if active {
        t.accent
    } else {
        t.text_secondary
    };
    let mut b = button(icons::icon(ic, ICON_MD, fg))
        .padding(7)
        .style(theme::btn_ghost(dark, active));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    with_tooltip(b, tip, tooltip::Position::Bottom, dark)
}

/// Primary CTA button with leading vector icon.
#[must_use]
pub(crate) fn primary_btn<'a, M: Clone + 'a>(
    ic: Icon,
    label: impl Into<String>,
    dark: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let fg = if on_press.is_some() {
        t.accent_text
    } else {
        t.text_disabled
    };
    let content = row![
        icons::icon(ic, ICON_SM, fg),
        text(label.into()).size(FS_SMALL)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut b = button(content)
        .padding([7, 13])
        .style(theme::btn_primary(dark));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

/// Secondary outlined button with leading vector icon.
#[must_use]
pub(crate) fn secondary_btn<'a, M: Clone + 'a>(
    ic: Icon,
    label: impl Into<String>,
    dark: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let fg = if on_press.is_some() {
        t.text_secondary
    } else {
        t.text_disabled
    };
    let content = row![
        icons::icon(ic, ICON_SM, fg),
        text(label.into()).size(FS_SMALL)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut b = button(content)
        .padding([7, 12])
        .style(theme::btn_secondary(dark));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

/// Danger button with leading trash/close icon.
#[must_use]
pub(crate) fn danger_btn<'a, M: Clone + 'a>(
    ic: Icon,
    label: impl Into<String>,
    dark: bool,
    solid: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let fg = if on_press.is_none() {
        t.text_disabled
    } else if solid {
        Color::WHITE
    } else {
        t.danger
    };
    let content = row![
        icons::icon(ic, ICON_SM, fg),
        text(label.into()).size(FS_SMALL)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut b = button(content)
        .padding([7, 12])
        .style(theme::btn_danger(dark, solid));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

/// Clean section header with optional trailing action element.
#[must_use]
pub(crate) fn section_header<'a, M: 'a>(
    title: impl Into<String>,
    subtitle: Option<String>,
    trailing: Option<Element<'a, M>>,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let mut left = column![text(title.into()).size(FS_HEADING).color(t.text_primary)].spacing(2);
    if let Some(sub) = subtitle {
        left = left.push(text(sub).size(FS_CAPTION).color(t.text_muted));
    }
    let mut r = row![left.width(Length::Fill)].align_y(Alignment::Center);
    if let Some(tr) = trailing {
        r = r.push(tr);
    }
    r.into()
}

/// Polished empty state card with icon halo, title, body copy, and optional CTA.
#[must_use]
pub(crate) fn empty_state<'a, M: 'a>(
    ic: Icon,
    title: impl Into<String>,
    description: impl Into<String>,
    cta: Option<Element<'a, M>>,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let halo = container(icons::icon(ic, ICON_LG, t.accent))
        .width(48)
        .height(48)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(theme::flat_surface(
            t.accent_soft,
            Color::from_rgba(t.accent.r, t.accent.g, t.accent.b, 0.2),
            R_LG,
        ));
    let mut body = column![
        halo,
        text(title.into()).size(FS_HEADING).color(t.text_primary),
        container(
            text(description.into())
                .size(FS_BODY)
                .color(t.text_muted)
                .align_x(Alignment::Center)
        )
        .max_width(420),
    ]
    .spacing(SP_SM)
    .align_x(Alignment::Center);
    if let Some(btn) = cta {
        body = body.push(container(btn).padding(Padding::new(0.0).top(SP_SM)));
    }
    container(body)
        .width(Length::Fill)
        .padding([36, 20])
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

/// Static placeholder skeleton rows displayed during initial directory/data loads.
///
/// Uses zero continuous redraw loops so idle CPU remains near 0%.
#[must_use]
pub(crate) fn skeleton_rows<'a, M: 'a>(count: usize, dark: bool) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let mut col = column![].spacing(6);
    for i in 0..count {
        let name_w = match i % 4 {
            0 => 220.0,
            1 => 160.0,
            2 => 260.0,
            _ => 190.0,
        };
        let r = row![
            container(space().width(24).height(24)).style(theme::flat_surface(
                t.surface_subtle,
                Color::TRANSPARENT,
                R_SM
            )),
            container(space().width(name_w).height(12)).style(theme::flat_surface(
                t.surface_subtle,
                Color::TRANSPARENT,
                R_PILL
            )),
            space().width(Length::Fill),
            container(space().width(64).height(11)).style(theme::flat_surface(
                t.surface_subtle,
                Color::TRANSPARENT,
                R_PILL
            )),
            container(space().width(92).height(11)).style(theme::flat_surface(
                t.surface_subtle,
                Color::TRANSPARENT,
                R_PILL
            )),
        ]
        .spacing(SP_MD)
        .align_y(Alignment::Center);
        col = col.push(container(r).padding([7, 12]));
    }
    col.into()
}

/// Centered modal backdrop + elevated dialog container.
#[must_use]
pub(crate) fn modal_overlay<'a, M: Clone + 'a>(
    dialog: Element<'a, M>,
    max_width: f32,
    on_dismiss: M,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    let card = container(dialog)
        .max_width(max_width)
        .width(Length::Fill)
        .padding(SP_XL)
        .style(theme::modal_style(dark));

    let backdrop = mouse_area(
        container(space().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(t.overlay_scrim)),
                ..container::Style::default()
            }),
    )
    .on_press(on_dismiss);

    iced::widget::stack![
        backdrop,
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(SP_XL)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Subtle horizontal divider styled with `border_subtle`.
#[must_use]
pub(crate) fn h_divider<'a, M: 'a>(dark: bool) -> Element<'a, M> {
    rule::horizontal(1).style(theme::subtle_rule(dark)).into()
}

/// Subtle vertical divider styled with `border_subtle`.
#[must_use]
pub(crate) fn v_divider<'a, M: 'a>(dark: bool) -> Element<'a, M> {
    rule::vertical(1).style(theme::subtle_rule(dark)).into()
}

/// Scrollable wrapper with consistent restrained slim scrollbar.
#[must_use]
pub(crate) fn slim_scroll<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    dark: bool,
) -> scrollable::Scrollable<'a, M> {
    scrollable(content).style(theme::styled_scrollable(dark))
}

/// Compact key-value metadata row used in Details panel and Settings.
#[must_use]
pub(crate) fn kv_row<'a, M: 'a>(
    key: &'static str,
    val: impl Into<String>,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    row![
        text(key).size(FS_CAPTION).color(t.text_muted).width(92),
        text(val.into()).size(FS_CAPTION).color(t.text_primary),
    ]
    .spacing(SP_SM)
    .align_y(Alignment::Start)
    .into()
}

/// Inline status strip banner (warning / info / error).
#[must_use]
pub(crate) fn callout_banner<'a, M: 'a>(
    ic: Icon,
    message: impl Into<String>,
    fg: Color,
    bg: Color,
) -> Element<'a, M> {
    let border = Color::from_rgba(fg.r, fg.g, fg.b, 0.25);
    container(
        row![
            icons::icon(ic, ICON_SM, fg),
            text(message.into()).size(FS_CAPTION).color(fg),
        ]
        .spacing(SP_SM)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(theme::flat_surface(bg, border, R_MD))
    .into()
}

/// Clean icon+text header inside modals.
#[must_use]
pub(crate) fn modal_header<'a, M: Clone + 'a>(
    ic: Icon,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    on_close: M,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    row![
        container(icons::icon(ic, ICON_LG, t.accent))
            .width(38)
            .height(38)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::flat_surface(t.accent_soft, Color::TRANSPARENT, R_MD)),
        column![
            text(title.into()).size(FS_HEADING).color(t.text_primary),
            text(subtitle.into()).size(FS_CAPTION).color(t.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        icon_btn(Icon::Close, "Close (Esc)", dark, false, Some(on_close)),
    ]
    .spacing(SP_MD)
    .align_y(Alignment::Center)
    .into()
}

/// Section spacer helper.
#[must_use]
pub(crate) fn gap_v<'a, M: 'a>(px: f32) -> Element<'a, M> {
    space().height(px).into()
}

/// Tiny dot+label inline badge used for provider pills.
#[must_use]
pub(crate) fn provider_pill<'a, M: 'a>(
    label: impl Into<String>,
    kind: &str,
    dark: bool,
) -> Element<'a, M> {
    let c = theme::provider_color(kind, dark);
    let bg = Color::from_rgba(c.r, c.g, c.b, if dark { 0.14 } else { 0.10 });
    container(
        row![
            status_dot(c, 6.0),
            text(label.into()).size(FS_MICRO).color(c),
        ]
        .spacing(SP_XS)
        .align_y(Alignment::Center),
    )
    .padding([3, 8])
    .style(theme::badge_style(
        bg,
        Color::from_rgba(c.r, c.g, c.b, 0.22),
    ))
    .into()
}
