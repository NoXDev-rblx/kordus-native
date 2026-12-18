//! Native views. Every screen and component mirrors a part of the Kordus web
//! client; see docs/DESIGN_SYSTEM.md for the source values.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::{Span, Wrapping};
use iced::widget::{
    button, center, checkbox, column, container, image, mouse_area, opaque, qr_code, rich_text, row, scrollable, space, span,
    stack, svg, text, text_editor, text_input, Id,
};
use iced::{font, keyboard, Color, Element, Font, Length, Padding, Size};
use kordus_api::*;
#[allow(unused_imports)]
use std::result::Result;

use crate::app::*;
use crate::chat::ChatMessage;
use crate::emoji;
use crate::format::{self, Piece};
use crate::imgur;
use crate::theme::{self as t, *};

pub const MESSAGES_ID: &str = "messages";
pub const COMPOSER_ID: &str = "composer";

type El<'a> = Element<'a, Msg>;

/// Clickable parts of a message: a user (opens the profile) or a web link.
#[derive(Debug, Clone)]
pub enum Link {
    User(UserId),
    Url(String),
}

fn on_link(l: Link) -> Msg {
    match l {
        Link::User(id) => Msg::ShowProfile(id),
        Link::Url(u) => Msg::OpenUrl(u),
    }
}

/// Splits text into plain runs and `http(s)://` links (`true`).
pub fn split_urls(text: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut rest_start = 0;
    let mut i = 0;
    while i < text.len() {
        let tail = &text[i..];
        if tail.starts_with("https://") || tail.starts_with("http://") {
            let len = tail.find(char::is_whitespace).unwrap_or(tail.len());
            let url = tail[..len].trim_end_matches(['.', ',', ')', '!', '?', ':', ';', '"', '\'']);
            if url.len() > "https://".len() {
                if i > rest_start {
                    out.push((&text[rest_start..i], false));
                }
                out.push((url, true));
                i += url.len();
                rest_start = i;
                continue;
            }
        }
        i += tail.chars().next().map_or(1, char::len_utf8);
    }
    if rest_start < text.len() {
        out.push((&text[rest_start..], false));
    }
    out
}

/// Turns one formatted run into spans: emoji are drawn with Twemoji and
/// web links become clickable.
fn push_text<'a>(spans: &mut Vec<Span<'a, Link>>, text: &str, linkable: bool, style: &dyn Fn(Span<'a, Link>) -> Span<'a, Link>) {
    let parts: Vec<(&str, bool)> = if linkable { split_urls(text) } else { vec![(text, false)] };
    for (part, is_url) in parts {
        for (run, is_emoji) in emoji::split(part) {
            let mut sp = style(span(run.to_owned()));
            if is_emoji {
                sp = sp.font(emoji::FONT);
            }
            if is_url {
                sp = sp.link(Link::Url(part.to_owned())).underline(true);
            }
            spans.push(sp);
        }
    }
}

/// Plain text with Twemoji emoji (bios, previews).
fn emoji_text<'a>(text: &str, size: f32, color: Color) -> El<'a> {
    emoji_text_font(text, size, color, MONO)
}

fn emoji_text_font<'a>(text: &str, size: f32, color: Color, font: Font) -> El<'a> {
    let mut spans: Vec<Span<'a, Link>> = Vec::new();
    push_text(&mut spans, text, true, &|sp| sp.color(color).font(font));
    rich_text(spans).size(size).on_link_click(on_link).into()
}

fn label<'a>(s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(s).size(TEXT_SIZE)
}

fn heading<'a>(app: &App, s: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    text(s).font(t::bank(app.assets.bank)).size(size)
}

fn link_button<'a>(s: impl text::IntoFragment<'a>, msg: Msg) -> El<'a> {
    button(label(s)).padding(0).style(text_button(LINK)).on_press(msg).into()
}

fn hline<'a>(style: fn(&iced::Theme) -> container::Style) -> El<'a> {
    container(space()).width(Length::Fill).height(1).style(style).into()
}

fn avatar<'a>(app: &App, hash: Option<&str>, size: f32) -> El<'a> {
    let inner: El = match hash.and_then(|h| app.avatars.get(h)).and_then(|h| h.clone()) {
        Some(h) => image(h).width(size - 2.0).height(size - 2.0).into(),
        None => space().width(size - 2.0).height(size - 2.0).into(),
    };
    container(inner).padding(1).style(avatar_frame).into()
}

pub fn view(app: &App, id: iced::window::Id) -> El<'_> {
    if app.splash.is_some_and(|(w, _)| w == id) {
        return splash_view(app);
    }
    if let Some(p) = app.popups.iter().find(|p| p.id == id) {
        return popup_view(app, p);
    }
    let content = main_view(app);
    if !app.app_prefs.custom_titlebar {
        return content;
    }
    let framed: El = column![title_bar_view(app), content].into();
    if app.maximized {
        return framed;
    }
    stack![framed, resize_edges()].into()
}

// ---- windows: boot screen, pop-ups, title bar ---------------------------

fn app_icon<'a>(app: &App, size: f32) -> El<'a> {
    match &app.assets.app_icon {
        Some(h) => image(h.clone()).width(size).height(size).into(),
        None => space().width(size).height(size).into(),
    }
}

fn splash_view(app: &App) -> El<'_> {
    let dots = ".".repeat(1 + (chrono::Utc::now().timestamp_millis() / 400 % 3) as usize);
    let status = app.boot_status.trim_end_matches('…').to_owned();
    let body = column![
        app_icon(app, 120.0),
        heading(app, "KORDUS", 34.0).color(rgb(0xB7, 0xB7, 0xB7)),
        heading(app, "CLIENT", 14.0).color(rgb(0x77, 0x77, 0x77)),
        space().height(18),
        label(format!("{status}{}", if status == "Ready" { String::new() } else { dots })).color(MUTED),
    ]
    .spacing(4)
    .align_x(Horizontal::Center);
    let bar = mouse_area(container(center(body)).width(Length::Fill).height(Length::Fill).style(splash_frame)).on_press(Msg::WindowDrag);
    container(bar).width(Length::Fill).height(Length::Fill).into()
}

fn splash_frame(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(PAGE.into()),
        border: iced::Border { color: HBORD, width: 1.0, radius: 0.0.into() },
        ..Default::default()
    }
}

/// Pop-up notification, Steam-style: square avatar, a status bar, the name on
/// top and the message under it. No rounded corners anywhere.
fn popup_view<'a>(app: &'a App, p: &'a Popup) -> El<'a> {
    const H: f32 = 76.0;
    let pic: El = match p.avatar.as_deref().and_then(|h| app.avatars.get(h)).and_then(|h| h.clone()) {
        Some(h) => image(h).width(H).height(H).content_fit(iced::ContentFit::Cover).into(),
        None => container(text(p.title.chars().next().unwrap_or('?').to_uppercase().to_string()).size(30).color(t::parse_color(p.color.as_deref())))
            .width(H)
            .height(H)
            .center_x(H)
            .center_y(H)
            .style(|_| container::Style { background: Some(rgb(0x2A, 0x2D, 0x33).into()), ..Default::default() })
            .into(),
    };
    let bar_color = POPUP_GREEN;
    let bar = container(space()).width(4).height(H).style(move |_| container::Style { background: Some(bar_color.into()), ..Default::default() });
    let name = row![
        text(p.title.as_str()).size(15).font(Font { weight: font::Weight::Bold, ..POPUP_FONT }).color(WHITE).wrapping(Wrapping::None),
        text(p.context.as_str()).size(12).font(POPUP_FONT).color(POPUP_MUTED).wrapping(Wrapping::None),
    ]
    .spacing(6)
    .align_y(Vertical::Center);
    // Small square speech bubble, drawn with boxes (no emoji, no rounding).
    let bubble = column![
        container(space()).width(12).height(8).style(|_| container::Style { background: Some(POPUP_MUTED.into()), ..Default::default() }),
        container(space()).width(4).height(3).style(|_| container::Style { background: Some(POPUP_MUTED.into()), ..Default::default() }),
    ];
    let msg = row![container(bubble).padding([3, 0]), container(emoji_text_font(&p.body, 13.0, POPUP_TEXT, POPUP_FONT)).height(36).clip(true)].spacing(6);
    let info = column![name, msg].spacing(4).padding([10, 10]).width(Length::Fill);
    let close = button(text("✕").size(11).color(POPUP_MUTED)).padding([4, 7]).style(|_, st| button::Style {
        background: matches!(st, button::Status::Hovered | button::Status::Pressed).then(|| rgb(0x3A, 0x3D, 0x44).into()),
        border: iced::Border::default(),
        ..Default::default()
    });
    let card = row![pic, bar, info, container(close.on_press(Msg::PopupClose(p.id))).height(Length::Fill).align_y(Vertical::Top)].height(H);
    mouse_area(container(card).width(Length::Fill).height(Length::Fill).style(popup_frame))
        .on_press(Msg::PopupClicked(p.id))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}

/// Windows UI font for pop-ups (like Steam's); other systems fall back to their sans-serif.
const POPUP_FONT: Font = Font::with_name("Segoe UI");
const POPUP_GREEN: Color = Color::from_rgb(0x59 as f32 / 255.0, 0xBF as f32 / 255.0, 0x40 as f32 / 255.0);
const POPUP_MUTED: Color = Color::from_rgb(0x8F as f32 / 255.0, 0x98 as f32 / 255.0, 0xA0 as f32 / 255.0);
const POPUP_TEXT: Color = Color::from_rgb(0xB8 as f32 / 255.0, 0xBC as f32 / 255.0, 0xBF as f32 / 255.0);

fn popup_frame(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(iced::Background::Gradient(
            iced::gradient::Linear::new(0.0).add_stop(0.0, rgb(0x2B, 0x2E, 0x34)).add_stop(1.0, rgb(0x1C, 0x1E, 0x22)).into(),
        )),
        border: iced::Border { color: rgb(0x10, 0x10, 0x12), width: 1.0, radius: 0.0.into() },
        ..Default::default()
    }
}

const TITLE_BAR: f32 = 30.0;

fn title_bar_view(app: &App) -> El<'_> {
    let mut title = row![app_icon(app, 18.0), heading(app, "KORDUS", 15.0).color(rgb(0xB7, 0xB7, 0xB7))].spacing(8).align_y(Vertical::Center);
    if let Screen::Chat(s) = &app.screen {
        if let Some(r) = s.model.current_room() {
            title = title.push(label(format!("· {}", r.room.name)).color(MUTED));
        }
        let unread = s.model.total_unread();
        if unread > 0 {
            title = title.push(label(format!("({unread}{})", if s.model.any_mentions() { "!" } else { "" })).color(if s.model.any_mentions() { ERROR } else { MUTED }));
        }
        if app.app_prefs.dnd {
            title = title.push(label("· Do not disturb").color(ERROR));
        }
    }
    let drag = mouse_area(container(title).padding([0, 10]).width(Length::Fill).height(Length::Fill).align_y(Vertical::Center))
        .on_press(Msg::WindowDrag)
        .on_double_click(Msg::WindowToggleMaximize);
    let ctl = |glyph: &'static str, msg: Msg, danger: bool| -> El<'static> {
        button(text(glyph).size(14).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Center))
            .width(46)
            .height(Length::Fill)
            .padding(0)
            .style(move |th, st| title_button(th, st, danger))
            .on_press(msg)
            .into()
    };
    let bar = row![
        drag,
        ctl("—", Msg::WindowMinimize, false),
        ctl(if app.maximized { "❐" } else { "□" }, Msg::WindowToggleMaximize, false),
        ctl("✕", Msg::CloseMain, true),
    ]
    .height(TITLE_BAR);
    container(bar).width(Length::Fill).style(window_title).into()
}

fn window_title(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(rgb(0x0B, 0x0B, 0x0B).into()),
        border: iced::Border { color: HBORD, width: 0.0, radius: 0.0.into() },
        ..Default::default()
    }
}

fn title_button(_: &iced::Theme, st: button::Status, danger: bool) -> button::Style {
    let bg = match st {
        button::Status::Hovered | button::Status::Pressed if danger => Some(rgb(0xC4, 0x2B, 0x1C).into()),
        button::Status::Hovered | button::Status::Pressed => Some(rgb(0x2A, 0x2A, 0x2A).into()),
        _ => None,
    };
    button::Style { background: bg, text_color: FG, ..Default::default() }
}

/// Invisible 5 px borders that resize the borderless window.
fn resize_edges<'a>() -> El<'a> {
    use iced::mouse::Interaction as I;
    use iced::window::Direction as D;
    const E: f32 = 5.0;
    let grip = |w: Length, h: Length, dir: D, cursor: I| -> El<'a> { mouse_area(space().width(w).height(h)).on_press(Msg::WindowResize(dir)).interaction(cursor).into() };
    column![
        row![
            grip(Length::Fixed(E), Length::Fixed(E), D::NorthWest, I::ResizingDiagonallyDown),
            grip(Length::Fill, Length::Fixed(E), D::North, I::ResizingVertically),
            grip(Length::Fixed(E), Length::Fixed(E), D::NorthEast, I::ResizingDiagonallyUp),
        ],
        row![
            grip(Length::Fixed(E), Length::Fill, D::West, I::ResizingHorizontally),
            space().width(Length::Fill).height(Length::Fill),
            grip(Length::Fixed(E), Length::Fill, D::East, I::ResizingHorizontally),
        ]
        .height(Length::Fill),
        row![
            grip(Length::Fixed(E), Length::Fixed(E), D::SouthWest, I::ResizingDiagonallyUp),
            grip(Length::Fill, Length::Fixed(E), D::South, I::ResizingVertically),
            grip(Length::Fixed(E), Length::Fixed(E), D::SouthEast, I::ResizingDiagonallyDown),
        ],
    ]
    .into()
}

fn main_view(app: &App) -> El<'_> {
    let body: El = match &app.screen {
        Screen::Loading => center(label("Loading…").color(MUTED)).style(page).into(),
        Screen::Accounts => accounts_screen(app),
        Screen::Login(l) => login_screen(app, l),
        Screen::Chat(s) => chat_screen(app, s),
        Screen::Declined => center(
            column![
                label("You did not accept the rules.").color(rgb(0x8B, 0, 0)),
                link_button("Back to accounts", Msg::ShowAccounts),
            ]
            .spacing(12)
            .align_x(Horizontal::Center),
        )
        .style(page)
        .into(),
    };
    match &app.toast {
        Some(msg) => stack![
            body,
            container(container(label(msg.as_str())).padding([6, 12]).style(notice(FG)))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Bottom)
                .padding(40),
        ]
        .into(),
        None => body,
    }
}

// ---- login & accounts --------------------------------------------------

fn logo(app: &App) -> El<'_> {
    match &app.assets.logo {
        Some(h) => svg(h.clone()).width(300).height(78).into(),
        None => column![heading(app, "KORDUS", 52.0).color(rgb(0xB7, 0xB7, 0xB7)), heading(app, "CLIENT", 18.0).color(rgb(0x77, 0x77, 0x77))]
            .into(),
    }
}

fn login_frame<'a>(app: &'a App, content: El<'a>) -> El<'a> {
    let boxed = container(column![logo(app), content].spacing(14).width(300))
        .padding(Padding { top: 18.0, right: 24.0, bottom: 20.0, left: 24.0 })
        .style(login_box);
    center(boxed).style(page).into()
}

fn steam_button(app: &App) -> El<'_> {
    let content: El = match &app.assets.steam_button {
        Some(h) => image(h.clone()).width(154).into(),
        None => label("Sign in through STEAM").color(WHITE).into(),
    };
    container(button(content).padding(0).style(text_button(WHITE)).on_press(Msg::StartLogin))
        .width(Length::Fill)
        .align_x(Horizontal::Center)
        .into()
}

fn login_screen<'a>(app: &'a App, l: &'a LoginState) -> El<'a> {
    let mut col = column![].spacing(12);
    if let Some(r) = &l.reason {
        col = col.push(label(r.as_str()).color(rgb(0xE4, 0xBA, 0x00)));
    }
    match &l.phase {
        LoginPhase::Idle => {
            col = col
                .push(label("A message board for the Mike Klubnika and Kordus Interactive OÜ community."))
                .push(label("You have to own one of the games to join."))
                .push(steam_button(app));
        }
        LoginPhase::Starting => col = col.push(label("Contacting Steam…")),
        LoginPhase::Scanning => {
            col = col.push(label("Scan this code with the Steam mobile app (Steam Guard → scan a QR code) to sign in."));
            if let Some(data) = &l.qr {
                col = col.push(
                    container(qr_code(data).cell_size(4).style(|_| qr_code::Style { cell: Color::BLACK, background: Color::WHITE }))
                        .width(Length::Fill)
                        .align_x(Horizontal::Center),
                );
            }
            col = col.push(label("Your Steam password is never entered in Kordus Native.").size(11).color(rgb(0x66, 0x66, 0x66)));
        }
        LoginPhase::Finishing(name) => {
            col = col.push(label(format!("Approved for {name}. Signing in to Kordus…")).color(FG));
        }
        LoginPhase::Failed(e) => {
            col = col.push(label(format!("Sign-in failed: {e}")).color(ERROR)).push(steam_button(app));
        }
    }
    let mut links = row![link_button("Privacy Policy", Msg::OpenUrl(format!("{BASE_URL}/privacypolicy.html")))].spacing(16);
    if !app.accounts.is_empty() || matches!(l.phase, LoginPhase::Scanning | LoginPhase::Starting) {
        links = links.push(link_button(if app.accounts.is_empty() { "Cancel" } else { "Back" }, Msg::CancelLogin));
    }
    col = col.push(container(links).width(Length::Fill).align_x(Horizontal::Center));
    login_frame(app, col.into())
}

fn accounts_screen(app: &App) -> El<'_> {
    let mut list = column![label("Choose an account:")].spacing(6);
    for a in &app.accounts {
        let name_color = t::parse_color(a.color.as_deref());
        let info = column![
            label(a.name.as_str()).color(if a.color.is_some() { name_color } else { FG }),
            label(if a.session_valid { "Saved session" } else { "Sign in again" }).size(10).color(if a.session_valid { ONLINE } else { AWAY }),
        ];
        let card = button(row![avatar(app, a.pfphash.as_deref(), 32.0), info].spacing(6).align_y(Vertical::Center))
            .width(Length::Fill)
            .padding(4)
            .style(list_button(false))
            .on_press(Msg::OpenAccount(a.id));
        let remove = button(label("×")).padding([2, 8]).style(dialog_button(true)).on_press(Msg::RemoveAccount(a.id));
        list = list.push(row![card, remove].spacing(4).align_y(Vertical::Center));
    }
    let col = column![
        list,
        button(label("Add account").align_x(Horizontal::Center).width(Length::Fill)).width(Length::Fill).style(dialog_button(false)).on_press(Msg::StartLoginNew),
        container(link_button("Privacy Policy", Msg::OpenUrl(format!("{BASE_URL}/privacypolicy.html")))).width(Length::Fill).align_x(Horizontal::Center),
    ]
    .spacing(12);
    login_frame(app, col.into())
}

// ---- chat ----------------------------------------------------------------

fn panel_title<'a>(app: &App, s: &'a str) -> El<'a> {
    column![
        container(heading(app, s.to_uppercase(), 18.0)).width(Length::Fill).padding([8, 0]).align_x(Horizontal::Center).style(title_bar),
        hline(dotted_rule),
    ]
    .into()
}

fn chat_screen<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    if app.app_prefs.is_4by3 {
        return with_dialog(app, s, four_by_three(app, s));
    }
    let grid = row![
        rooms_panel(app, s),
        column![messages_panel(app, s), composer_panel(app, s)].spacing(GAP).width(Length::Fill),
        users_panel(app, s),
    ]
    .spacing(GAP);
    let main: El = container(grid).padding([16, 24]).style(frame).width(Length::Fill).height(Length::Fill).into();

    with_dialog(app, s, main)
}

fn with_dialog<'a>(app: &'a App, s: &'a Session, base: El<'a>) -> El<'a> {
    match &s.dialog {
        None => base,
        Some(d) => stack![
            base,
            opaque(mouse_area(center(opaque(dialog(app, s, d))).style(backdrop)).on_press(Msg::CloseDialog)),
        ]
        .into(),
    }
}

fn four_by_three<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    iced::widget::responsive(move |size: Size| {
        let w = (size.height * 4.0 / 3.0).min(size.width);
        let h = (w * 3.0 / 4.0).min(size.height);
        let side = ((size.width - w) / 2.0).max(0.0);
        let grid = row![
            rooms_panel(app, s),
            column![messages_panel(app, s), composer_panel(app, s)].spacing(GAP).width(Length::Fill),
            users_panel(app, s),
        ]
        .spacing(GAP);
        let main = container(grid).padding([16, 24]).style(frame).width(w).height(h);
        let edge = |left: bool| -> El {
            match &app.assets.banner {
                Some(hd) if side > 4.0 => container(image(hd.clone()).width(100.0f32.min(side)).height(h).opacity(0.25f32).content_fit(iced::ContentFit::Cover))
                    .width(side)
                    .height(h)
                    .align_x(if left { Horizontal::Right } else { Horizontal::Left })
                    .into(),
                _ => space().width(side).into(),
            }
        };
        container(row![edge(true), container(main).style(|_| container::Style { border: iced::Border { color: rgb(0x5C, 0x5C, 0x5C), width: 1.0, radius: 0.0.into() }, ..Default::default() }), edge(false)])
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Vertical::Center)
            .style(page)
            .into()
    })
    .into()
}

fn rooms_panel<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let m = &s.model;
    let mut list = column![].spacing(4).padding(4);
    if m.rooms.is_empty() {
        list = list.push(label("Loading..."));
    }
    for r in m.sorted_rooms() {
        let selected = m.current == Some(r.room.id);
        let people = m.people_in(r.room.id);
        let status = match people {
            0 => "no people are here".to_owned(),
            1 => "1 person is here".to_owned(),
            n => format!("{n} people are here"),
        };
        let mut name_row = row![];
        if r.unread > 0 {
            name_row = name_row.push(label(format!("({}) ", r.unread)).color(if r.mentions > 0 { ERROR } else { FG }).font(if selected { MONO_BOLD } else { MONO }));
        }
        name_row = name_row.push(label(r.room.name.as_str()).font(if selected { MONO_BOLD } else { MONO }));
        let content = column![name_row, label(status).size(TEXT_SIZE * 0.75)];
        list = list.push(button(content).width(Length::Fill).padding(4).style(list_button(selected)).on_press(Msg::SwitchRoom(r.room.id)));
    }
    let footer = row![
        footer_button("Settings", Msg::OpenSettings),
        container(space()).width(1).height(Length::Fill).style(rule_line),
        footer_button("Profile", Msg::OpenProfile),
        container(space()).width(1).height(Length::Fill).style(rule_line),
        footer_button("Log out", Msg::Logout),
    ]
    .height(23);
    container(column![
        panel_title(app, "Chat Rooms"),
        scrollable(list).height(Length::Fill).style(scrollbar),
        hline(rule_line),
        footer,
    ])
    .width(SIDE_WIDTH)
    .height(Length::Fill)
    .style(side_panel)
    .into()
}

/// Online / Do not disturb switch. DND is local to this app: the server only
/// knows Online and Away, so other people still see you as online.
fn status_toggle<'a>(app: &App) -> El<'a> {
    let dnd = app.app_prefs.dnd;
    let (dot, name, tip) = if dnd {
        (ERROR, "Do not disturb", "No sounds or notifications for incoming messages. Click to go Online.")
    } else {
        (ONLINE, "Online", "Click for Do not disturb (mutes incoming sounds and notifications; others still see you online).")
    };
    let content = row![label("Status:"), container(space()).width(8).height(8).style(move |_| container::Style { background: Some(dot.into()), border: iced::border::rounded(4), ..Default::default() }), label(name), label(" |")]
        .spacing(4)
        .align_y(Vertical::Center);
    iced::widget::tooltip(
        button(content).padding([0, 8]).style(text_button(FG)).on_press(Msg::SetDnd(!dnd)),
        container(label(tip)).padding(4).max_width(320).style(commands_popup_style),
        iced::widget::tooltip::Position::Top,
    )
    .into()
}

fn footer_button<'a>(s: &'a str, msg: Msg) -> El<'a> {
    button(label(s).width(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Center).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(0)
        .style(flat_button)
        .on_press(msg)
        .into()
}

fn users_panel<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let m = &s.model;
    let room = m.current.unwrap_or(-2);
    let mut list = column![].spacing(4).padding(4);
    for p in m.users_in(room) {
        let (dot, status) = if p.status == Presence::Online { (ONLINE, "Online") } else { (AWAY, "Away") };
        let info = column![
            label(p.user.display_name()).wrapping(Wrapping::None),
            row![container(space()).width(10).height(10).style(t::dot(dot)), label(status)].spacing(4).align_y(Vertical::Center),
        ]
        .width(Length::Fill);
        let card = row![avatar(app, p.user.pfphash.as_deref(), 34.0), info].spacing(4).align_y(Vertical::Center);
        list = list.push(
            button(container(card).padding(4).width(Length::Fill).style(user_card(p.user.role())))
                .padding(0)
                .width(Length::Fill)
                .style(text_button(FG))
                .on_press(Msg::ShowProfile(p.id)),
        );
    }
    let online = m.online_in(room);
    container(column![
        panel_title(app, "Room users"),
        scrollable(list).height(Length::Fill).style(scrollbar),
        hline(rule_line),
        container(label(format!("{online} user{} online", if online == 1 { "" } else { "s" })))
            .width(Length::Fill)
            .height(19)
            .padding(2)
            .align_x(Horizontal::Right),
    ])
    .width(SIDE_WIDTH)
    .height(Length::Fill)
    .style(side_panel)
    .into()
}

fn local_time(ts: f64) -> chrono::DateTime<chrono::Local> {
    chrono::DateTime::from_timestamp_millis((ts * 1000.0) as i64).unwrap_or_default().with_timezone(&chrono::Local)
}

fn messages_panel<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let m = &s.model;
    let now = chrono::Local::now();
    let room_text = m
        .current_room()
        .map(|r| if r.room.summary.is_empty() { r.room.name.clone() } else { format!("{} | {}", r.room.name, r.room.summary) })
        .unwrap_or_default();
    let header = container(
        row![
            label(room_text).wrapping(Wrapping::None).width(Length::Fill),
            label(now.format("%Y-%m-%d | %H:%M:%S").to_string()),
        ]
        .spacing(8),
    )
    .padding(4)
    .width(Length::Fill)
    .style(title_bar);

    let (visible, start, more) = m.visible();
    let mut col = column![].padding(8).spacing(2);
    if more {
        col = col.push(container(link_button("Load older messages", Msg::LoadOlder)).width(Length::Fill).align_x(Horizontal::Center));
    }
    for (i, cm) in visible.iter().enumerate() {
        let abs = start + i;
        if m.unread_index == Some(abs) {
            col = col.push(unread_bar());
        }
        col = col.push(message_row(app, s, cm, abs));
    }
    let list = scrollable(col).id(Id::new(MESSAGES_ID)).anchor_bottom().on_scroll(Msg::Scrolled).height(Length::Fill).style(scrollbar);

    let mut layers = stack![list].width(Length::Fill).height(Length::Fill);
    if let Some(n) = connection_notice(s) {
        layers = layers.push(container(n).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Top).padding(12));
    }
    if let Some(p) = commands_popup(s) {
        layers = layers.push(container(p).width(Length::Fill).height(Length::Fill).align_y(Vertical::Bottom));
    }
    if let Some(p) = &s.picker {
        layers = layers.push(container(emoji_picker(p)).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Right).align_y(Vertical::Bottom).padding(4));
    }
    let article = container(column![header, hline(hbord_line), layers]).style(article).width(Length::Fill).height(Length::Fill);
    container(container(article).padding(8)).width(Length::Fill).height(Length::Fill).style(panel).into()
}

fn unread_bar<'a>() -> El<'a> {
    row![
        container(space()).width(Length::Fill).height(1).style(|_| container::Style { background: Some(UNREAD.into()), ..Default::default() }),
        label("unread").size(7).color(UNREAD),
    ]
    .spacing(4)
    .align_y(Vertical::Center)
    .into()
}

fn connection_notice<'a>(s: &'a Session) -> Option<El<'a>> {
    let cached = s.model.from_cache.then(|| {
        let when = s.model.cache_saved_at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string());
        format!("Showing messages saved {}. They may be out of date.", when.map(|w| format!("on {w}")).unwrap_or_else(|| "earlier".into()))
    });
    let (line, color, retry): (Option<String>, Color, bool) = match &s.conn {
        Conn::Connected if s.model.history_received => (None, CONNECTING, false),
        Conn::Connected | Conn::Checking | Conn::Connecting(_) => (Some("Connecting to the server...".into()), CONNECTING, false),
        Conn::Retrying { reason, at, retry_in } => {
            let left = retry_in.saturating_sub(at.elapsed()).as_secs();
            (Some(format!("Connection lost ({reason}). Reconnecting in {left}s…")), AWAY, false)
        }
        Conn::Failed(reason) => (Some(format!("Could not connect: {reason}")), ERROR, true),
    };
    if line.is_none() && cached.is_none() {
        return None;
    }
    let mut col = column![].spacing(4).align_x(Horizontal::Center);
    if let Some(l) = line {
        col = col.push(label(l).color(color));
    }
    if let Some(c) = cached {
        col = col.push(label(c).size(11).color(MUTED));
    }
    if retry {
        col = col.push(button(label("Retry")).style(dialog_button(false)).on_press(Msg::Reconnect));
    }
    Some(container(col).padding([6, 10]).style(notice(color)).into())
}

fn piece_font(p: &Piece, base_bold: bool) -> Font {
    Font {
        weight: if p.bold || base_bold { font::Weight::Bold } else { font::Weight::Normal },
        style: if p.italic { font::Style::Italic } else { font::Style::Normal },
        ..Font::MONOSPACE
    }
}

fn message_row<'a>(_app: &'a App, s: &'a Session, cm: &'a ChatMessage, abs: usize) -> El<'a> {
    let m = &cm.msg;
    let me = s.model.me.id;
    let sender = m.user.as_ref().and_then(|u| u.id);
    if sender.is_some_and(|id| s.prefs.ignored.contains(&id)) {
        return space().height(0).into();
    }
    let highlighted = sender.is_some() && sender != Some(me) && matches_highlight(&m.text, &_app.app_prefs.highlights);
    let alpha = if cm.pending.is_some() { 0.3 } else { 1.0 };
    let fade = |c: Color| Color { a: c.a * alpha, ..c };
    let (base_color, italic, bold, size) = match m.kind {
        MessageType::Error => (ERROR, false, false, TEXT_SIZE),
        MessageType::Activity => (MUTED, true, false, TEXT_SIZE),
        MessageType::Motd => (MOTD, false, false, TEXT_SIZE),
        MessageType::Announcement => (ANNOUNCE, false, true, TEXT_SIZE * 1.6),
        _ => (FG, false, false, TEXT_SIZE),
    };
    let mut spans: Vec<Span<'a, Link>> = Vec::new();
    if _app.app_prefs.timestamps {
        if let Some(c) = m.created {
            spans.push(span(local_time(c).format("[%H:%M] ").to_string()).color(MUTED).font(MONO));
        }
    }
    if m.kind == MessageType::User {
        if let Some(u) = &m.user {
            match u.role() {
                Role::Administrator => spans.push(span("▎").color(fade(ADMIN_MARK))),
                Role::Moderator => spans.push(span("▎").color(fade(MOD_MARK))),
                Role::User => {}
            }
            let mut name = span(format!("{}: ", u.display_name())).color(fade(t::parse_color(u.color.as_deref()))).font(MONO);
            if let Some(id) = u.id {
                name = name.link(Link::User(id));
            }
            spans.push(name);
        }
    }
    let text = if m.kind == MessageType::Announcement && m.extra.as_ref().and_then(|e| e.marquee.as_ref()).is_none() {
        format!("*** {}", m.text)
    } else {
        m.text.clone()
    };
    let users = m.extra.as_ref().and_then(|e| e.users.as_deref());
    for p in format::format(&text, users, me) {
        let font = piece_font(&Piece { italic: p.italic || italic, ..p.clone() }, bold);
        let style = |mut sp: Span<'a, Link>| -> Span<'a, Link> {
            sp = sp.font(font).underline(p.underline);
            if p.mention_me {
                sp = sp.color(fade(PAGE)).background(WHITE);
            } else if p.mention {
                sp = sp.color(fade(Color { a: 0.8, ..base_color }));
            } else {
                sp = sp.color(fade(base_color));
            }
            if let Some(id) = p.user {
                sp = sp.link(Link::User(id));
            }
            sp
        };
        push_text(&mut spans, &p.text, p.user.is_none(), &style);
    }
    let rich = rich_text(spans).size(size).on_link_click(on_link).width(Length::Fill);
    let body: El = match embeds(_app, m) {
        Some(e) => column![rich, e].spacing(4).width(Length::Fill).into(),
        None => rich.into(),
    };
    let hovered = s.hovered == Some(abs);
    let content: El = if hovered {
        let mut meta = row![].spacing(0).align_y(Vertical::Top);
        if let Some(c) = m.created {
            let lt = local_time(c);
            let today = lt.date_naive() == chrono::Local::now().date_naive();
            let stamp = if today { lt.format("%H:%M:%S") } else { lt.format("%Y-%m-%d %H:%M:%S") };
            meta = meta.push(container(label(stamp.to_string()).size(TEXT_SIZE * 0.8)).padding([0, 6]));
        }
        if s.model.can_report(m) {
            meta = meta.push(button(label("report").size(TEXT_SIZE * 0.8)).padding([1, 6]).style(message_button).on_press(Msg::AskReport(m.clone())));
        }
        if s.model.can_delete(m) {
            if let Some(id) = m.id {
                meta = meta.push(button(label("delete").size(TEXT_SIZE * 0.8)).padding([1, 6]).style(message_button).on_press(Msg::AskDelete(id)));
            }
        }
        container(row![body, meta].spacing(6)).style(hovered_message).into()
    } else if highlighted {
        container(body).style(highlight_row).into()
    } else {
        body.into()
    };
    mouse_area(content).on_enter(Msg::Hover(Some(abs))).on_exit(Msg::Hover(None)).into()
}

fn highlight_row(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Color { a: 0.18, ..ERROR }.into()),
        border: iced::Border { color: Color { a: 0.6, ..ERROR }, width: 0.0, radius: 0.0.into() },
        ..Default::default()
    }
}

/// imgur previews under a message.
fn embeds<'a>(app: &'a App, m: &Message) -> Option<El<'a>> {
    if !app.app_prefs.embeds {
        return None;
    }
    let mut r = row![].spacing(6);
    let mut any = false;
    for e in imgur::find(&m.text) {
        match app.embeds.get(&e.image) {
            Some(imgur::State::Ready { handle, width, height }) => {
                let (w, h) = imgur::display_size(*width, *height, 360.0, 280.0);
                let img = image(handle.clone()).width(w).height(h);
                r = r.push(mouse_area(container(img).padding(1).style(avatar_frame)).on_press(Msg::OpenUrl(e.link.clone())).interaction(iced::mouse::Interaction::Pointer));
                any = true;
            }
            Some(imgur::State::Loading) | None => {
                r = r.push(label("loading image…").size(TEXT_SIZE * 0.8).color(MUTED));
                any = true;
            }
            Some(imgur::State::Failed) => {}
        }
    }
    any.then(|| r.into())
}

const PICKER_COLS: usize = 9;

fn emoji_picker<'a>(p: &'a Picker) -> El<'a> {
    let groups = emoji::groups();
    let mut tabs = row![].spacing(2);
    for (i, g) in groups.iter().enumerate() {
        let selected = p.query.trim().is_empty() && i == p.group;
        let icon = g.emojis.first().map(|e| e.0).unwrap_or("?");
        tabs = tabs.push(
            iced::widget::tooltip(
                button(text(icon).font(emoji::FONT).size(18).align_x(Horizontal::Center)).width(34).padding([3, 0]).style(list_button(selected)).on_press(Msg::EmojiGroup(i)),
                container(label(g.name)).padding(4).style(commands_popup_style),
                iced::widget::tooltip::Position::Top,
            ),
        );
    }
    let list: Vec<(&'static str, &'static str)> =
        if p.query.trim().is_empty() { groups.get(p.group).map(|g| g.emojis.clone()).unwrap_or_default() } else { emoji::search(&p.query) };
    let title = if p.query.trim().is_empty() { groups.get(p.group).map(|g| g.name).unwrap_or("") } else { "Search results" };
    let mut grid = column![].spacing(2);
    for chunk in list.chunks(PICKER_COLS) {
        let mut r = row![].spacing(2);
        for (e, _name) in chunk {
            r = r.push(button(text(*e).font(emoji::FONT).size(22).align_x(Horizontal::Center)).width(36).padding([2, 0]).style(flat_button).on_press(Msg::InsertEmoji(e)));
        }
        grid = grid.push(r);
    }
    if list.is_empty() {
        grid = grid.push(label("No emoji found").color(MUTED));
    }
    let search = text_input("Search emoji…", &p.query).on_input(Msg::EmojiQuery).size(TEXT_SIZE).padding(4);
    let body = column![
        tabs,
        search,
        label(title).size(TEXT_SIZE * 0.85).color(MUTED),
        scrollable(grid)
            .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().spacing(4)))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(scrollbar),
        label("Shift-click to add several. Twemoji © Twitter, CC-BY 4.0").size(10).color(MUTED),
    ]
    .spacing(4);
    opaque(container(body).padding(6).width(PICKER_COLS as f32 * 38.0 + 40.0).height(340).style(commands_popup_style))
}

fn commands_popup(s: &Session) -> Option<El<'_>> {
    let input = s.composer.text();
    let input = input.trim_end_matches('\n');
    if !input.starts_with('/') || !s.model.can_write_current() {
        return None;
    }
    let matching: Vec<_> = COMMANDS
        .iter()
        .chain(LOCAL_COMMANDS.iter())
        .filter(|(name, _, _)| {
            let full = format!("/{name}");
            input.starts_with(&full) || full.starts_with(input)
        })
        .collect();
    if matching.is_empty() {
        return None;
    }
    let mut col = column![];
    for (name, args, help) in matching {
        let line = row![
            label(format!("/{name}{}", if args.is_empty() { String::new() } else { format!(" {args}") })).font(MONO_BOLD),
            label(*help).font(Font { style: font::Style::Italic, ..MONO }),
        ]
        .spacing(8);
        col = col.push(button(line).width(Length::Fill).padding([2, 4]).style(flat_button).on_press(Msg::CompleteCommand((*name).to_owned())));
    }
    Some(container(col).width(Length::Fill).style(commands_popup_style).into())
}

fn commands_popup_style(th: &iced::Theme) -> container::Style {
    t::commands_popup(th)
}

fn composer_panel<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let m = &s.model;
    let banned = m.banned_for();
    let my_color = m.my_color.as_deref().map(|c| t::parse_color(Some(c))).unwrap_or(FG);
    let online = {
        match banned {
            Some(secs) => {
                let secs = secs.floor() as u64;
                if secs > 60 {
                    format!("Banned for {}", min_hour_text(secs / 60))
                } else {
                    format!("Banned for {}s", secs + 1)
                }
            }
            None => format!("Online: {}", min_hour_text(s.online_since.elapsed().as_secs() / 60)),
        }
    };
    let status = container(
        row![
            row![label("Connected as: "), button(label(m.me.name.as_str()).color(my_color)).padding(0).style(text_button(my_color)).on_press(Msg::ShowProfile(m.me.id))]
                .width(Length::Fill),
            status_toggle(app),
            label(online),
        ]
        .align_y(Vertical::Center),
    )
    .padding(2)
    .height(19)
    .style(status_line(banned.is_some()));

    let writable = m.can_write_current();
    let body: El = if writable {
        let current = s.composer.text();
        let has_popup = current.starts_with('/') || current.trim_end_matches('\n').rsplit(char::is_whitespace).next().is_some_and(|w| w.starts_with('@') && w.len() > 1);
        let history_up = !s.sent.is_empty() && (current.trim().is_empty() || s.history_pos.is_some());
        let history_down = s.history_pos.is_some();
        let editor = text_editor(&s.composer)
            .id(Id::new(COMPOSER_ID))
            .on_action(Msg::Compose)
            .height(Length::Fill)
            .padding(4)
            .size(TEXT_SIZE)
            .font(MONO)
            .style(t::editor)
            .key_binding(move |kp| {
                use keyboard::key::Named;
                match kp.key.as_ref() {
                    keyboard::Key::Named(Named::Enter) if !kp.modifiers.shift() => Some(text_editor::Binding::Custom(Msg::Send)),
                    keyboard::Key::Named(Named::Tab) if has_popup => Some(text_editor::Binding::Custom(Msg::TabComplete)),
                    keyboard::Key::Named(Named::ArrowUp) if history_up => Some(text_editor::Binding::Custom(Msg::HistoryPrev)),
                    keyboard::Key::Named(Named::ArrowDown) if history_down => Some(text_editor::Binding::Custom(Msg::HistoryNext)),
                    _ => text_editor::Binding::from_key_press(kp),
                }
            });
        let bank = t::bank(app.assets.bank);
        let send = button(text("SEND").font(bank).size(26).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Center))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(0)
            .style(outset_button)
            .on_press(Msg::Send);
        let fmt = |l: &'static str, marker: &'static str| -> El {
            button(text(l).font(bank).size(18).width(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Center).height(Length::Fill))
                .width(Length::Fill)
                .height(33)
                .padding(0)
                .style(outset_button)
                .on_press(Msg::FormatSelection(marker))
                .into()
        };
        let emoji_button: El = button(text("🙂").font(emoji::FONT).size(16).width(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Center).height(Length::Fill))
            .width(Length::Fill)
            .height(33)
            .padding(0)
            .style(outset_button)
            .on_press(Msg::ToggleEmojiPicker)
            .into();
        let buttons = column![send, row![fmt("B", "**"), fmt("I", "*"), fmt("U", "__"), emoji_button]].width(124).height(Length::Fill);
        column![
            row![editor, container(space()).width(1).height(Length::Fill).style(rule_line), buttons].height(Length::Fill),
            hline(rule_line),
            status,
        ]
        .into()
    } else {
        status.into()
    };
    container(body)
        .width(Length::Fill)
        .height(if writable { Length::Fixed(COMPOSER_HEIGHT) } else { Length::Shrink })
        .style(panel)
        .into()
}

pub fn min_hour_text(minutes: u64) -> String {
    if minutes < 60 {
        format!("{minutes} min{}", if minutes == 1 { "" } else { "s" })
    } else if minutes / 60 < 24 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{}d {}h {}m", minutes / 60 / 24, (minutes / 60) % 24, minutes % 60)
    }
}

// ---- dialogs -------------------------------------------------------------

fn dialog_frame<'a>(app: &App, title: Option<&'a str>, width: f32, body: El<'a>) -> El<'a> {
    let mut col = column![].spacing(8);
    if let Some(t) = title {
        col = col.push(heading(app, t.to_uppercase(), 20.0));
    }
    col = col.push(body);
    container(col).padding(16).width(width).style(modal).into()
}

fn dbutton<'a>(s: &'a str, danger: bool, msg: Option<Msg>) -> El<'a> {
    let b = button(label(s).width(Length::Fill).align_x(Horizontal::Center)).width(Length::Fill).padding([2, 0]).style(dialog_button(danger));
    match msg {
        Some(m) => b.on_press(m).into(),
        None => b.into(),
    }
}

fn dialog<'a>(app: &'a App, s: &'a Session, d: &'a Dialog) -> El<'a> {
    match d {
        Dialog::Settings => settings_dialog(app, s),
        Dialog::Profile { name, bio, confirm_name, .. } => profile_dialog(app, s, name, bio, confirm_name.as_deref()),
        Dialog::Color { choices, hovered } => color_dialog(app, s, choices, *hovered),
        Dialog::Popup(id) => profile_popup(app, s, *id),
        Dialog::Report { msg, reason, error } => {
            let preview = container(message_preview(app, s, msg)).padding(8).width(Length::Fill).style(|_| container::Style {
                background: Some(PAGE.into()),
                border: iced::Border { color: HBORD, width: 1.0, radius: 2.0.into() },
                ..Default::default()
            });
            let mut col = column![
                preview,
                label("Why are you reporting this message or user?"),
                text_editor(reason).on_action(Msg::ReportReason).placeholder("Report reason...").height(70).size(TEXT_SIZE).style(boxed_editor),
            ]
            .spacing(6);
            if *error {
                col = col.push(label("Please write a reason").color(ERROR));
            }
            col = col.push(row![dbutton("Cancel", false, Some(Msg::CloseDialog)), dbutton("Report", true, Some(Msg::SendReport))].spacing(4));
            dialog_frame(app, Some("Report a message"), 440.0, col.into())
        }
        Dialog::ConfirmDelete(id) => dialog_frame(
            app,
            None,
            360.0,
            column![
                label("Delete this message? (hold shift to delete instantly)"),
                row![dbutton("Cancel", false, Some(Msg::CloseDialog)), dbutton("Delete", true, Some(Msg::ConfirmDelete(*id)))].spacing(4),
            ]
            .spacing(10)
            .into(),
        ),
        Dialog::DeleteAccount { phase } => {
            let deleting = matches!(phase, DeletePhase::Deleting { .. });
            let mut col = column![
                label("You can delete your account.").color(BIO),
                label("Doing so will delete all of the information associated with your account, such as its name and bio, as well as your entire message history.").color(BIO),
                label("To prevent abuse and ban evasion, your Steam ID will be retained, and you will be unable to create a new account for 24 hours.").color(BIO),
                label("This action cannot be undone.").color(BIO),
            ]
            .spacing(8);
            if deleting {
                col = col.push(label(if matches!(phase, DeletePhase::Deleting { gamble: true }) { "Spinning the cylinder…" } else { "Deleting…" }).color(ERROR));
            } else {
                col = col.push(
                    row![
                        dbutton("CANCEL", false, Some(Msg::CloseDialog)),
                        dbutton("GAMBLE", true, Some(Msg::DeleteAccount(true))),
                        dbutton("DELETE", true, Some(Msg::DeleteAccount(false))),
                    ]
                    .spacing(4),
                );
            }
            dialog_frame(app, Some("Delete your account"), 400.0, col.into())
        }
        Dialog::Rules => {
            let rules: Vec<&ChatMessage> = s.model.rules_room().map(|r| s.model.room_messages(r).filter(|m| m.msg.id.is_some()).collect()).unwrap_or_default();
            let mut list = column![].spacing(4);
            for cm in rules {
                list = list.push(message_preview_text(&cm.msg, s.model.me.id));
            }
            dialog_frame(
                app,
                Some("Rules"),
                520.0,
                column![
                    container(scrollable(list).height(Length::Fixed(300.0)).style(scrollbar)).padding(8).style(|_| container::Style {
                        background: Some(PAGE.into()),
                        border: iced::Border { color: HBORD, width: 1.0, radius: 2.0.into() },
                        ..Default::default()
                    }),
                    row![dbutton("Decline", false, Some(Msg::AcceptRules(false))), dbutton("Accept", false, Some(Msg::AcceptRules(true)))].spacing(4),
                ]
                .spacing(8)
                .into(),
            )
        }
    }
}

fn message_preview<'a>(_app: &'a App, s: &'a Session, m: &'a Message) -> El<'a> {
    message_preview_text(m, s.model.me.id)
}

fn message_preview_text(m: &Message, me: UserId) -> El<'_> {
    let mut spans: Vec<Span<'_, Link>> = Vec::new();
    if let Some(u) = &m.user {
        if u.name.is_some() && m.kind == MessageType::User {
            spans.push(span(format!("{}: ", u.display_name())).color(t::parse_color(u.color.as_deref())));
        }
    }
    for p in format::format(&m.text, m.extra.as_ref().and_then(|e| e.users.as_deref()), me) {
        let font = piece_font(&p, false);
        push_text(&mut spans, &p.text, false, &|sp| sp.font(font).underline(p.underline).color(FG));
    }
    rich_text(spans).size(TEXT_SIZE).into()
}

fn settings_dialog<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let mut accounts = column![heading(app, "ACCOUNTS", 16.0)].spacing(4);
    for a in &app.accounts {
        let active = a.id == s.account;
        let mut r = row![avatar(app, a.pfphash.as_deref(), 24.0), label(a.name.as_str()).width(Length::Fill)].spacing(6).align_y(Vertical::Center);
        if active {
            r = r.push(label("active").color(ONLINE));
        } else {
            r = r.push(button(label(if a.session_valid { "Switch" } else { "Sign in" })).padding([1, 8]).style(dialog_button(false)).on_press(Msg::OpenAccount(a.id)));
        }
        accounts = accounts.push(r);
    }
    accounts = accounts.push(dbutton("Add account", false, Some(Msg::StartLoginNew)));

    let body = column![
        checkbox(app.app_prefs.is_4by3).label("Use 4:3 aspect-ratio").on_toggle(Msg::Toggle4by3).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.sfx).label("Sound effects").on_toggle(Msg::ToggleSfx).size(14).text_size(TEXT_SIZE),
        row![
            label("Volume"),
            iced::widget::slider(0..=100u8, app.app_prefs.sfxvol, Msg::SfxVolume).on_release(Msg::SfxVolumeDone).width(Length::Fill),
        ]
        .spacing(4)
        .align_y(Vertical::Center),
        checkbox(app.app_prefs.sfxinc).label("Incoming message sounds").on_toggle(Msg::ToggleSfxInc).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.dnd).label("Do not disturb (no incoming sounds or notifications)").on_toggle(Msg::SetDnd).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.embeds).label("Show imgur images in chat").on_toggle(Msg::ToggleEmbeds).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.timestamps).label("Always show timestamps").on_toggle(Msg::ToggleTimestamps).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.custom_titlebar).label("Kordus title bar (off: Windows title bar)").on_toggle(Msg::ToggleTitlebar).size(14).text_size(TEXT_SIZE),
        hline(rule_line),
        heading(app, "NOTIFICATIONS", 16.0),
        checkbox(app.app_prefs.notify_pings).label("Pop-up when someone pings me or says a highlight word").on_toggle(Msg::ToggleNotifyPings).size(14).text_size(TEXT_SIZE),
        checkbox(app.app_prefs.notify_all).label("Pop-up for every message in the open room while Kordus is in the background").on_toggle(Msg::ToggleNotifyAll).size(14).text_size(TEXT_SIZE),
        highlights_editor(app, s),
        ignored_list(s),
        dbutton("Download my data", false, Some(Msg::Takeout)),
        dbutton("Delete my account", false, Some(Msg::AskDeleteAccount)),
        link_button("Privacy Policy", Msg::OpenUrl(format!("{BASE_URL}/privacypolicy.html"))),
        hline(rule_line),
        accounts,
        hline(rule_line),
        label("Kordus Client is developed by Lyra Rebane in collaboration with Mike Klubnika.").size(11).color(MUTED),
        label("Kordus Native is an unofficial native desktop client for it.").size(11).color(MUTED),
        dbutton("Close", false, Some(Msg::CloseDialog)),
    ]
    .spacing(8);
    dialog_frame(app, Some("Settings"), 400.0, body.into())
}

fn highlights_editor<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let mut words = row![label("Highlight words:")].spacing(4).align_y(Vertical::Center);
    if app.app_prefs.highlights.is_empty() {
        words = words.push(label("none").color(MUTED));
    }
    for w in &app.app_prefs.highlights {
        words = words.push(button(label(format!("{w} ×"))).padding([1, 6]).style(dialog_button(false)).on_press(Msg::RemoveHighlight(w.clone())));
    }
    let add = row![
        text_input("add a word…", &s.highlight_input).on_input(Msg::HighlightInput).on_submit(Msg::AddHighlight).size(TEXT_SIZE).padding(3),
        dbutton("Add", false, Some(Msg::AddHighlight)),
    ]
    .spacing(4);
    column![words.wrap(), add].spacing(4).into()
}

fn ignored_list<'a>(s: &'a Session) -> El<'a> {
    if s.prefs.ignored.is_empty() {
        return label("Ignored users: none (/ignore name)").color(MUTED).into();
    }
    let mut r = row![label("Ignored users:")].spacing(4).align_y(Vertical::Center);
    for id in &s.prefs.ignored {
        let name = s.model.profiles.get(id).map(|p| p.user.display_name().to_owned()).unwrap_or_else(|| format!("#{id}"));
        r = r.push(button(label(format!("{name} ×"))).padding([1, 6]).style(dialog_button(false)).on_press(Msg::Unignore(*id)));
    }
    r.wrap().into()
}

fn games_row<'a>(app: &'a App, owned: &[i64]) -> El<'a> {
    let mut r = row![].spacing(4);
    for (id, name, _) in GAMES {
        let has = owned.contains(&id);
        let icon: El = match app.assets.games.get(&id) {
            Some(h) => image(h.clone()).width(32).height(32).opacity(if has { 1.0f32 } else { 0.3 }).filter_method(image::FilterMethod::Nearest).into(),
            None => container(label(&name[..1])).width(32).height(32).center_x(32).center_y(32).into(),
        };
        r = r.push(iced::widget::tooltip(container(icon).padding(1).style(game_icon(has)), container(label(name)).padding(4).style(commands_popup_style), iced::widget::tooltip::Position::Bottom));
    }
    r.into()
}

fn joined_text(p: &Profile) -> String {
    let joined = p.user.created.map(|c| local_time(c).format("%Y-%m-%d").to_string()).unwrap_or_else(|| "...".into());
    let mut s = format!("Joined {joined}\nID #{}", p.id);
    if p.id <= 255 {
        let gambler = [23, 25, 44, 60, 76, 80, 107, 113, 126, 131, 177, 200, 215].contains(&p.id);
        s.push_str(if gambler { " | Gambler" } else { " | Tester" });
    }
    s
}

fn profile_popup<'a>(app: &'a App, s: &'a Session, id: UserId) -> El<'a> {
    let Some(p) = s.model.profiles.get(&id).filter(|p| p.user.name.is_some()) else {
        return dialog_frame(app, None, 300.0, column![label("Loading..."), label(format!("Joined ...\nID #{id}"))].spacing(4).into());
    };
    let mut col = column![].spacing(6);
    match p.user.role() {
        Role::Moderator => col = col.push(container(label("This user is a moderator")).width(Length::Fill).padding([2, 8]).style(role_banner(Role::Moderator))),
        Role::Administrator => col = col.push(container(label("This user is an administrator")).width(Length::Fill).padding([2, 8]).style(role_banner(Role::Administrator))),
        Role::User => {}
    }
    let name = text(p.user.display_name()).size(TEXT_SIZE * 1.5).color(t::parse_color(p.user.color.as_deref()));
    col = col.push(row![avatar(app, p.user.pfphash.as_deref(), 64.0), column![name, label(joined_text(p)).size(TEXT_SIZE * 0.8).color(MUTED)].spacing(2)].spacing(6));
    col = col.push(hline(|_| container::Style { background: Some(Color { a: 0.1, ..FG }.into()), ..Default::default() }));
    if let Some(bio) = p.user.bio.as_deref().filter(|b| !b.is_empty()) {
        col = col.push(heading(app, "BIO", TEXT_SIZE + 2.0)).push(container(scrollable(emoji_text(bio, TEXT_SIZE, BIO)).height(Length::Shrink)).max_height(110));
    }
    col = col.push(heading(app, "OWNED GAMES", TEXT_SIZE + 2.0)).push(games_row(app, p.user.owned.as_deref().unwrap_or(&[])));
    container(col).padding(8).width(300).style(modal).into()
}

fn profile_dialog<'a>(app: &'a App, s: &'a Session, name: &'a str, bio: &'a text_editor::Content, confirm: Option<&'a str>) -> El<'a> {
    let p = s.model.profiles.get(&s.account).cloned().unwrap_or_default();
    let mut col = column![].spacing(8);
    match s.model.me.role {
        Role::Moderator => col = col.push(container(label("MODERATOR")).width(Length::Fill).align_x(Horizontal::Center).padding(8).style(role_banner(Role::Moderator))),
        Role::Administrator => col = col.push(container(label("ADMINISTRATOR")).width(Length::Fill).align_x(Horizontal::Center).padding(8).style(role_banner(Role::Administrator))),
        Role::User => {}
    }
    let name_input = text_input("", name).on_input(Msg::ProfileName).on_submit(Msg::SubmitName).size(TEXT_SIZE * 1.5).width(212).style(t::input);
    let color_btn = button(space().width(24).height(24))
        .padding(0)
        .style(|_, st| button::Style {
            background: Some(if matches!(st, button::Status::Hovered) { DANGER } else { rgb(0xEF, 0x66, 0x66) }.into()),
            border: iced::Border { color: rgb(0x85, 0x85, 0x85), width: 1.0, radius: 2.0.into() },
            ..Default::default()
        })
        .on_press(Msg::OpenColors);
    let meta = row![label(joined_text(&p)).size(TEXT_SIZE * 0.8).color(MUTED).width(Length::Fill), iced::widget::tooltip(color_btn, container(label("Change name color")).padding(4).style(commands_popup_style), iced::widget::tooltip::Position::Top)]
        .align_y(Vertical::Center);
    col = col.push(row![avatar(app, p.user.pfphash.as_deref(), 64.0), column![name_input, meta].spacing(4)].spacing(6));
    if let Some(n) = confirm {
        col = col.push(
            column![
                label(format!("Change your name to {n}?")),
                row![dbutton("No", false, Some(Msg::ConfirmName(false))), dbutton("Yes", false, Some(Msg::ConfirmName(true)))].spacing(4),
            ]
            .spacing(4),
        );
    } else {
        col = col.push(label("Press Enter to save the name.").size(10).color(rgb(0x66, 0x66, 0x66)));
    }
    col = col
        .push(hline(|_| container::Style { background: Some(Color { a: 0.1, ..FG }.into()), ..Default::default() }))
        .push(heading(app, "BIO", TEXT_SIZE + 2.0))
        .push(text_editor(bio).on_action(Msg::ProfileBio).height(7.0 * 17.0).size(TEXT_SIZE).style(boxed_editor))
        .push(heading(app, "OWNED GAMES", TEXT_SIZE + 2.0))
        .push(games_row(app, p.user.owned.as_deref().unwrap_or(&[])))
        .push(dbutton("Close", false, Some(Msg::CloseDialog)));
    container(col).padding(16).width(330).style(modal).into()
}

fn color_dialog<'a>(app: &'a App, s: &'a Session, choices: &'a [(f32, f32, f32)], hovered: Option<usize>) -> El<'a> {
    let preview_color = hovered.map(|i| hsl(choices[i].0, choices[i].1, choices[i].2)).unwrap_or_else(|| t::parse_color(s.model.my_color.as_deref()));
    let preview = rich_text::<UserId, _, _, _>([
        span(s.model.me.name.as_str()).color(preview_color),
        span(": Crazy? I Was Crazy Once. They Locked Me In A Room."),
    ])
    .size(TEXT_SIZE)
    .wrapping(Wrapping::None);
    let mut grid = column![].spacing(8);
    for r in 0..4 {
        let mut line = row![].spacing(8);
        for c in 0..4 {
            let i = r * 4 + c;
            let (h, sat, l) = choices[i];
            line = line.push(
                mouse_area(button(space().width(32).height(32)).padding(0).style(swatch(hsl(h, sat, l))).on_press(Msg::PickColor(i)))
                    .on_enter(Msg::HoverColor(Some(i)))
                    .on_exit(Msg::HoverColor(None)),
            );
        }
        grid = grid.push(line);
    }
    dialog_frame(app, Some("Pick a color"), 230.0, column![container(preview).clip(true), grid].spacing(10).into())
}

#[cfg(test)]
mod tests {
    use super::min_hour_text;

    #[test]
    fn online_time_text() {
        assert_eq!(min_hour_text(1), "1 min");
        assert_eq!(min_hour_text(59), "59 mins");
        assert_eq!(min_hour_text(61), "1h 1m");
        assert_eq!(min_hour_text(60 * 25 + 3), "1d 1h 3m");
    }
}
