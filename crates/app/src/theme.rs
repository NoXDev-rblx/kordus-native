//! Visual constants and widget styles taken from the Kordus web client's CSS
//! (see docs/DESIGN_SYSTEM.md).

use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{gradient, Background, Border, Color, Degrees, Font, Shadow, Theme, Vector};

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
}
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba8(r, g, b, a)
}

pub const PAGE: Color = rgb(0, 0, 0);
pub const BG: Color = rgb(0x18, 0x18, 0x18);
pub const PANEL: Color = rgb(0x06, 0x06, 0x06);
pub const BORDER: Color = rgba(0x88, 0x88, 0x88, 0xBB as f32 / 255.0);
pub const HBORD: Color = rgb(0xAA, 0xAA, 0xAA);
pub const FG: Color = rgb(0xDC, 0xDC, 0xDC); // gainsboro
pub const MUTED: Color = rgb(0x88, 0x88, 0x88);
pub const WHITE: Color = rgb(0xFF, 0xFF, 0xFF);
pub const ACTIVE: Color = rgb(0xAA, 0xAA, 0xAA);
pub const DANGER: Color = rgb(0xFF, 0x00, 0x00);
pub const DANGER_ACTIVE: Color = rgb(0xAA, 0x00, 0x00);
pub const ONLINE: Color = rgb(0x1A, 0xA0, 0x00);
pub const AWAY: Color = rgb(0xA0, 0xA0, 0x00);
pub const ANNOUNCE: Color = rgb(0xE4, 0xBA, 0x00);
pub const ERROR: Color = rgb(0xFF, 0x00, 0x00);
pub const MOTD: Color = rgb(0xB1, 0xB1, 0xB1);
pub const CONNECTING: Color = rgb(0x00, 0xFF, 0x00);
pub const UNREAD: Color = rgb(0x88, 0x00, 0x00);
pub const ADMIN_MARK: Color = rgb(0x88, 0x00, 0x00);
pub const MOD_MARK: Color = rgb(0x00, 0x88, 0x00);
pub const LINK: Color = rgb(0x9E, 0x9E, 0xFF);
pub const BIO: Color = rgb(0xCC, 0xCC, 0xCC);
pub const HOVER_ROW: Color = rgba(0xFF, 0xFF, 0xFF, 0x22 as f32 / 255.0);
pub const BANNED_BG: Color = rgb(0x8B, 0x00, 0x00);

pub const TEXT_SIZE: f32 = 13.0;
pub const SIDE_WIDTH: f32 = 256.0; // 16rem
pub const COMPOSER_HEIGHT: f32 = 144.0; // 9rem
pub const GAP: f32 = 16.0;

pub const MONO: Font = Font::MONOSPACE;
pub const MONO_BOLD: Font = Font { weight: iced::font::Weight::Bold, ..Font::MONOSPACE };

/// The "bank" heading font (F25 Bank Printer), loaded at runtime from the
/// Kordus server. Falls back to monospace until it is available.
pub fn bank(name: Option<&'static str>) -> Font {
    match name {
        Some(n) => Font::with_name(n),
        None => MONO_BOLD,
    }
}

fn vgrad(top: Color, bottom: Color) -> Background {
    Background::Gradient(gradient::Linear::new(Degrees(180.0)).add_stop(0.0, top).add_stop(1.0, bottom).into())
}

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border { color, width, radius: radius.into() }
}

const PANEL_SHADOW: Shadow = Shadow { color: rgba(0, 0, 0, 0.4), offset: Vector::new(8.0, 8.0), blur_radius: 3.0 };

// ---- containers --------------------------------------------------------

pub fn frame(_: &Theme) -> container::Style {
    container::Style { background: Some(BG.into()), text_color: Some(FG), ..Default::default() }
}

pub fn page(_: &Theme) -> container::Style {
    container::Style { background: Some(PAGE.into()), text_color: Some(FG), ..Default::default() }
}

/// Rooms / users side panel.
pub fn side_panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Gradient(
            gradient::Linear::new(Degrees(180.0))
                .add_stop(0.0, rgb(0x18, 0x18, 0x18))
                .add_stop(0.075, rgb(0x18, 0x18, 0x18))
                .add_stop(0.45, rgb(0x0A, 0x0A, 0x0A))
                .add_stop(0.825, rgb(0, 0, 0))
                .add_stop(1.0, rgb(0, 0, 0))
                .into(),
        )),
        border: border(BORDER, 1.0, 2.0),
        shadow: PANEL_SHADOW,
        text_color: Some(FG),
        ..Default::default()
    }
}

/// Messages / composer panel.
pub fn panel(_: &Theme) -> container::Style {
    container::Style { background: Some(PANEL.into()), border: border(BORDER, 1.0, 2.0), text_color: Some(FG), ..Default::default() }
}

/// `h2` title bar of a panel.
pub fn title_bar(_: &Theme) -> container::Style {
    container::Style { background: Some(vgrad(rgb(0x33, 0x33, 0x33), rgb(0, 0, 0))), text_color: Some(FG), ..Default::default() }
}

/// Inner bordered article of the messages panel.
pub fn article(_: &Theme) -> container::Style {
    container::Style { border: border(HBORD, 1.0, 1.0), ..Default::default() }
}

pub fn rule_line(_: &Theme) -> container::Style {
    container::Style { background: Some(BORDER.into()), ..Default::default() }
}

pub fn dotted_rule(_: &Theme) -> container::Style {
    container::Style { background: Some(MUTED.into()), ..Default::default() }
}

pub fn hbord_line(_: &Theme) -> container::Style {
    container::Style { background: Some(HBORD.into()), ..Default::default() }
}

pub fn hovered_message(_: &Theme) -> container::Style {
    container::Style { background: Some(HOVER_ROW.into()), ..Default::default() }
}

pub fn modal(_: &Theme) -> container::Style {
    side_panel(&Theme::Dark)
}

pub fn backdrop(_: &Theme) -> container::Style {
    container::Style { background: Some(rgba(0, 0, 0, 0.27).into()), ..Default::default() }
}

/// The glowing login box.
pub fn login_box(_: &Theme) -> container::Style {
    container::Style {
        background: Some(PAGE.into()),
        border: border(rgb(0x5C, 0x5C, 0x5C), 1.0, 0.0),
        shadow: Shadow { color: rgba(255, 255, 255, 0.13), offset: Vector::ZERO, blur_radius: 64.0 },
        text_color: Some(MUTED),
        ..Default::default()
    }
}

pub fn user_card(role: kordus_api::Role) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let top = match role {
            kordus_api::Role::User => rgb(0x22, 0x22, 0x22),
            kordus_api::Role::Moderator => rgb(0x00, 0x44, 0x00),
            kordus_api::Role::Administrator => rgb(0x44, 0x00, 0x00),
        };
        container::Style {
            background: Some(vgrad(top, rgb(0, 0, 0))),
            border: border(BORDER, 1.0, 0.0),
            text_color: Some(FG),
            ..Default::default()
        }
    }
}

pub fn avatar_frame(_: &Theme) -> container::Style {
    container::Style { border: border(rgb(0x41, 0x41, 0x41), 1.0, 2.0), background: Some(rgb(0x10, 0x10, 0x10).into()), ..Default::default() }
}

pub fn role_banner(role: kordus_api::Role) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let (a, b) = match role {
            kordus_api::Role::Moderator => (rgb(0x00, 0x8B, 0x00), rgb(0x10, 0x3B, 0x10)),
            _ => (rgb(0x8B, 0x00, 0x00), rgb(0x3B, 0x10, 0x10)),
        };
        container::Style { background: Some(vgrad(a, b)), border: border(rgb(0x57, 0x57, 0x57), 1.0, 0.0), text_color: Some(WHITE), ..Default::default() }
    }
}

pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), border: border(color, 0.0, 5.0), ..Default::default() }
}

pub fn status_line(banned: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: if banned { Some(BANNED_BG.into()) } else { None },
        text_color: Some(FG),
        ..Default::default()
    }
}

pub fn commands_popup(_: &Theme) -> container::Style {
    container::Style { background: Some(PAGE.into()), border: border(WHITE, 1.0, 0.0), text_color: Some(FG), ..Default::default() }
}

pub fn notice(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(rgba(0, 0, 0, 0.85).into()),
        border: border(color, 1.0, 2.0),
        text_color: Some(color),
        ..Default::default()
    }
}

pub fn game_icon(owned: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        border: border(if owned { rgba(255, 255, 255, 0.4) } else { rgba(255, 255, 255, 0.27) }, 1.0, 2.0),
        ..Default::default()
    }
}

// ---- buttons ----------------------------------------------------------

/// Flat footer/header buttons: transparent, white on hover, grey when pressed.
pub fn flat_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (Some(WHITE.into()), PAGE),
        button::Status::Pressed => (Some(ACTIVE.into()), PAGE),
        button::Status::Disabled => (None, MUTED),
        button::Status::Active => (None, FG),
    };
    button::Style { background: bg, text_color: fg, border: Border::default(), shadow: Shadow::default(), snap: true }
}

/// Bordered dialog buttons (`.modal button`).
pub fn dialog_button(danger: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, fg) = match (status, danger) {
            (button::Status::Hovered, false) => (Some(WHITE.into()), PAGE),
            (button::Status::Pressed, false) => (Some(ACTIVE.into()), PAGE),
            (button::Status::Hovered, true) => (Some(DANGER.into()), PAGE),
            (button::Status::Pressed, true) => (Some(DANGER_ACTIVE.into()), PAGE),
            (button::Status::Disabled, _) => (None, MUTED),
            _ => (None, FG),
        };
        button::Style { background: bg, text_color: fg, border: border(BORDER, 1.0, 2.0), shadow: Shadow::default(), snap: true }
    }
}

/// Room and user list buttons.
pub fn list_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(vgrad(rgb(0x22, 0x22, 0x22), rgb(0, 0, 0))),
            text_color: FG,
            border: border(if selected || hovered { HBORD } else { BORDER }, 1.0, 0.0),
            shadow: if selected {
                Shadow { color: rgb(0x44, 0x44, 0x44), offset: Vector::ZERO, blur_radius: 3.0 }
            } else {
                Shadow::default()
            },
            snap: true,
        }
    }
}

/// Outset composer buttons (SEND / B / I / U).
pub fn outset_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg, edge) = match status {
        button::Status::Hovered => (Some(WHITE.into()), PAGE, rgb(0x77, 0x77, 0x77)),
        button::Status::Pressed => (Some(ACTIVE.into()), PAGE, rgb(0x33, 0x33, 0x33)),
        _ => (None, FG, rgb(0x55, 0x55, 0x55)),
    };
    button::Style { background: bg, text_color: fg, border: border(edge, 2.0, 0.0), shadow: Shadow::default(), snap: true }
}

/// Small hover buttons on messages (`report`, `delete`).
pub fn message_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (WHITE, PAGE),
        button::Status::Pressed => (ACTIVE, PAGE),
        _ => (rgb(0x33, 0x33, 0x33), FG),
    };
    button::Style { background: Some(bg.into()), text_color: fg, border: border(rgb(0x44, 0x44, 0x44), 1.0, 0.0), shadow: Shadow::default(), snap: true }
}

/// Clickable text (usernames, links).
pub fn text_button(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: None,
        text_color: if matches!(status, button::Status::Hovered) { WHITE } else { color },
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn swatch(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(color.into()),
        text_color: PAGE,
        border: border(if matches!(status, button::Status::Hovered) { WHITE } else { rgb(0xEE, 0xEE, 0xEE) }, if matches!(status, button::Status::Hovered) { 3.0 } else { 1.0 }, 0.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

// ---- inputs ------------------------------------------------------------

pub fn editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: border(if focused { HBORD } else { Color::TRANSPARENT }, 1.0, 2.0),
        placeholder: MUTED,
        value: FG,
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn boxed_editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: Background::Color(PANEL),
        border: border(if focused { HBORD } else { BORDER }, 1.0, 2.0),
        placeholder: MUTED,
        value: FG,
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(PANEL),
        border: border(if focused { HBORD } else { BORDER }, 1.0, 2.0),
        icon: FG,
        placeholder: MUTED,
        value: FG,
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn scrollbar(_: &Theme, status: scrollable::Status) -> scrollable::Style {
    let hovered = matches!(status, scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. } | scrollable::Status::Dragged { .. });
    let rail = scrollable::Rail {
        background: None,
        border: border(HBORD, 1.0, 0.0),
        scroller: scrollable::Scroller {
            background: Background::Color(if hovered { DANGER } else { FG }),
            border: border(PAGE, 2.0, 0.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(PAGE),
            border: border(HBORD, 1.0, 0.0),
            shadow: Shadow::default(),
            icon: FG,
        },
    }
}

/// Parses `#rrggbb` (and `hsl(...)` is not sent by the server: it stores colors as hex).
pub fn parse_color(s: Option<&str>) -> Color {
    s.and_then(|s| s.parse::<Color>().ok()).unwrap_or(MUTED)
}

/// HSL → Color for the color picker preview (server receives the `h,s,l` triplet).
pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let s = s / 100.0;
    let l = l / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color::from_rgb(r + m, g + m, b + m)
}
