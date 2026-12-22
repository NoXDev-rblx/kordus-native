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
pub const SEARCH_ID: &str = "search";
pub const SWITCHER_ID: &str = "switcher";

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
    emoji_text_font(text, size, color, MONO())
}

fn emoji_text_font<'a>(text: &str, size: f32, color: Color, font: Font) -> El<'a> {
    let mut spans: Vec<Span<'a, Link>> = Vec::new();
    push_text(&mut spans, text, true, &|sp| sp.color(color).font(font));
    rich_text(spans).size(size).on_link_click(on_link).into()
}

fn label<'a>(s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(s).size(TEXT_SIZE()).font(MONO())
}

fn heading<'a>(app: &App, s: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    text(s).font(t::bank(app.assets.bank)).size(size)
}

fn link_button<'a>(s: impl text::IntoFragment<'a>, msg: Msg) -> El<'a> {
    button(label(s)).padding(0).style(text_button(LINK())).on_press(msg).into()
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
        label(format!("{status}{}", if status == "Ready" { String::new() } else { dots })).color(MUTED()),
    ]
    .spacing(4)
    .align_x(Horizontal::Center);
    let bar = mouse_area(container(center(body)).width(Length::Fill).height(Length::Fill).style(splash_frame)).on_press(Msg::WindowDrag);
    container(bar).width(Length::Fill).height(Length::Fill).into()
}

fn splash_frame(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(PAGE().into()),
        border: iced::Border { color: HBORD(), width: 1.0, radius: 0.0.into() },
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
        text(p.title.as_str()).size(15).font(Font { weight: font::Weight::Bold, ..POPUP_FONT }).color(WHITE()).wrapping(Wrapping::None),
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
const POPUP_FONT: Font = crate::theme::SANS;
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
    let mut title = row![app_icon(app, 18.0), heading(app, "KORDUS", 15.0).color(if pal().light { Color::WHITE } else { rgb(0xB7, 0xB7, 0xB7) })].spacing(8).align_y(Vertical::Center);
    if let Screen::Chat(s) = &app.screen {
        if let Some(r) = s.model.current_room() {
            title = title.push(label(format!("· {}", r.room.name)).color(if pal().light { Color { a: 0.75, ..Color::WHITE } } else { MUTED() }));
        }
        let unread = s.model.total_unread();
        if unread > 0 {
            title = title.push(label(format!("({unread}{})", if s.model.any_mentions() { "!" } else { "" })).color(if s.model.any_mentions() { ERROR() } else { MUTED() }));
        }
        if app.app_prefs.dnd {
            title = title.push(label("· Do not disturb").color(ERROR()));
        }
    }
    if !kordus_api::server().is_official() {
        title = title.push(label(format!("· {}", kordus_api::server().host)).color(AWAY()));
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
    // macOS draws its own traffic lights over the left end of the bar.
    let bar = if cfg!(target_os = "macos") {
        row![space().width(72), drag].height(TITLE_BAR)
    } else {
        row![
            drag,
            ctl("—", Msg::WindowMinimize, false),
            ctl(if app.maximized { "❐" } else { "□" }, Msg::WindowToggleMaximize, false),
            ctl("✕", Msg::CloseMain, true),
        ]
        .height(TITLE_BAR)
    };
    container(bar).width(Length::Fill).style(window_title).into()
}

fn window_title(_: &iced::Theme) -> container::Style {
    let p = pal();
    let bg: iced::Background = match p.layout {
        Layout::Kordus => rgb(0x0B, 0x0B, 0x0B).into(),
        Layout::Irc => iced::Background::Gradient(iced::gradient::Linear::new(iced::Degrees(90.0)).add_stop(0.0, p.title_top).add_stop(1.0, p.title_bottom).into()),
        Layout::Cozy => p.title_top.into(),
    };
    container::Style {
        background: Some(bg),
        border: iced::Border { color: HBORD(), width: 0.0, radius: 0.0.into() },
        ..Default::default()
    }
}

fn title_button(_: &iced::Theme, st: button::Status, danger: bool) -> button::Style {
    let bg = match st {
        button::Status::Hovered | button::Status::Pressed if danger => Some(rgb(0xC4, 0x2B, 0x1C).into()),
        button::Status::Hovered | button::Status::Pressed => Some(rgb(0x2A, 0x2A, 0x2A).into()),
        _ => None,
    };
    button::Style { background: bg, text_color: if pal().light { Color::WHITE } else { FG() }, ..Default::default() }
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
        Screen::Loading => center(label("Loading…").color(MUTED())).style(page).into(),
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
            container(container(label(msg.as_str())).padding([6, 12]).style(notice(FG())))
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
        None => label("Sign in through STEAM").color(WHITE()).into(),
    };
    container(button(content).padding(0).style(text_button(WHITE())).on_press(Msg::StartLogin))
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
            col = col.push(label(format!("Approved for {name}. Signing in to Kordus…")).color(FG()));
        }
        LoginPhase::Failed(e) => {
            col = col.push(label(format!("Sign-in failed: {e}")).color(ERROR())).push(steam_button(app));
        }
    }
    let mut links = row![link_button("Privacy Policy", Msg::OpenUrl(format!("{}/privacypolicy.html", kordus_api::base_url())))].spacing(16);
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
            label(a.name.as_str()).color(if a.color.is_some() { name_color } else { FG() }),
            label(if a.session_valid { "Saved session" } else { "Sign in again" }).size(10).color(if a.session_valid { ONLINE() } else { AWAY() }),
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
        container(link_button("Privacy Policy", Msg::OpenUrl(format!("{}/privacypolicy.html", kordus_api::base_url())))).width(Length::Fill).align_x(Horizontal::Center),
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
            name_row = name_row.push(label(format!("({}) ", r.unread)).color(if r.mentions > 0 { ERROR() } else { SIDE_FG() }).font(if selected { MONO_BOLD() } else { MONO() }));
        }
        name_row = name_row.push(label(r.room.name.as_str()).font(if selected { MONO_BOLD() } else { MONO() }));
        let content = column![name_row, label(status).size(TEXT_SIZE() * 0.75)];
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
        (ERROR(), "Do not disturb", "No sounds or notifications for incoming messages. Click to go Online.")
    } else {
        (ONLINE(), "Online", "Click for Do not disturb (mutes incoming sounds and notifications; others still see you online).")
    };
    let content = row![label("Status:"), container(space()).width(8).height(8).style(move |_| container::Style { background: Some(dot.into()), border: iced::border::rounded(4), ..Default::default() }), label(name), label(" |")]
        .spacing(4)
        .align_y(Vertical::Center);
    iced::widget::tooltip(
        button(content).padding([0, 8]).style(text_button(FG())).on_press(Msg::SetDnd(!dnd)),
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
        let (dot, status) = if p.status == Presence::Online { (ONLINE(), "Online") } else { (AWAY(), "Away") };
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
                .style(text_button(SIDE_FG()))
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
    let mut col = column![].padding(8).spacing(crate::theme::message_spacing());
    if more {
        col = col.push(container(link_button("Load older messages", Msg::LoadOlder)).width(Length::Fill).align_x(Horizontal::Center));
    }
    let query = s.search.as_deref().map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty());
    let mut matches = 0usize;
    let mut prev: Option<&ChatMessage> = None;
    for (i, cm) in visible.iter().enumerate() {
        let abs = start + i;
        if let Some(q) = &query {
            let name = cm.msg.user.as_ref().map(|u| u.display_name().to_lowercase()).unwrap_or_default();
            if !cm.msg.text.to_lowercase().contains(q.as_str()) && !name.contains(q.as_str()) {
                continue;
            }
            matches += 1;
        }
        if hidden_message(app, s, cm) {
            continue;
        }
        if query.is_none() && m.unread_index == Some(abs) {
            col = col.push(unread_bar());
        }
        col = col.push(message_row(app, s, cm, prev, abs));
        prev = Some(cm);
    }
    if query.is_some() && matches == 0 {
        col = col.push(container(label("No messages match your search.").color(MUTED())).width(Length::Fill).align_x(Horizontal::Center).padding(12));
    }
    let list = scrollable(col).id(Id::new(MESSAGES_ID)).anchor_bottom().on_scroll(Msg::Scrolled).height(Length::Fill).style(scrollbar);

    let mut layers = stack![list].width(Length::Fill).height(Length::Fill);
    if let Some(n) = connection_notice(s) {
        layers = layers.push(container(n).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Top).padding(12));
    }
    if let Some(p) = commands_popup(s) {
        layers = layers.push(container(p).width(Length::Fill).height(Length::Fill).align_y(Vertical::Bottom));
    }
    if s.away_from_bottom && query.is_none() {
        let jump = button(label("Jump to latest ↓").color(PAGE())).padding([3, 10]).style(jump_button).on_press(Msg::JumpToLatest);
        layers = layers.push(container(jump).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Bottom).padding(8));
    }
    if let Some((name, quote)) = &s.replying {
        let bar = container(
            row![
                rich_text::<'_, Link, _, _, _>(vec![span("Replying to ").color(MUTED()), span(format!("@{name}")).color(LINK()), span(format!("  \"{quote}\"")).color(MUTED())])
                    .size(TEXT_SIZE())
                    .font(MONO())
                    .width(Length::Fill),
                button(label("× cancel")).padding([0, 6]).style(message_button).on_press(Msg::CancelReply),
            ]
            .align_y(Vertical::Center),
        )
        .padding([3, 8])
        .width(Length::Fill)
        .style(commands_popup_style);
        layers = layers.push(container(bar).width(Length::Fill).height(Length::Fill).align_y(Vertical::Bottom));
    }
    if let Some(p) = &s.picker {
        layers = layers.push(container(emoji_picker(p)).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Right).align_y(Vertical::Bottom).padding(4));
    }
    if let Some(q) = &s.switcher {
        layers = layers.push(container(switcher(s, q)).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Top).padding(24));
    }
    let header: El = match &s.search {
        Some(q) => column![
            header,
            container(
                row![
                    text_input("Search messages in this room…", q).id(Id::new(SEARCH_ID)).on_input(Msg::SearchInput).size(TEXT_SIZE()).padding(3).font(MONO()),
                    label(if query.is_some() { format!("{matches} found") } else { String::new() }).color(MUTED()),
                    button(label("×")).padding([0, 6]).style(message_button).on_press(Msg::ToggleSearch),
                ]
                .spacing(6)
                .align_y(Vertical::Center),
            )
            .padding([3, 4]),
        ]
        .into(),
        None => header.into(),
    };
    let article = container(column![header, hline(hbord_line), layers]).style(article).width(Length::Fill).height(Length::Fill);
    container(container(article).padding(8)).width(Length::Fill).height(Length::Fill).style(panel).into()
}

fn unread_bar<'a>() -> El<'a> {
    row![
        container(space()).width(Length::Fill).height(1).style(|_| container::Style { background: Some(UNREAD().into()), ..Default::default() }),
        label("unread").size(7).color(UNREAD()),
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
        Conn::Connected if s.model.history_received => (None, CONNECTING(), false),
        Conn::Connected | Conn::Checking | Conn::Connecting(_) => (Some("Connecting to the server...".into()), CONNECTING(), false),
        Conn::Retrying { reason, at, retry_in } => {
            let left = retry_in.saturating_sub(at.elapsed()).as_secs();
            (Some(format!("Connection lost ({reason}). Reconnecting in {left}s…")), AWAY(), false)
        }
        Conn::Failed(reason) => (Some(format!("Could not connect: {reason}")), ERROR(), true),
    };
    if line.is_none() && cached.is_none() {
        return None;
    }
    let mut col = column![].spacing(4).align_x(Horizontal::Center);
    if let Some(l) = line {
        col = col.push(label(l).color(color));
    }
    if let Some(c) = cached {
        col = col.push(label(c).size(11).color(MUTED()));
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
        ..MONO()
    }
}

/// Messages the user chose not to see (ignored users, activity lines).
fn hidden_message(app: &App, s: &Session, cm: &ChatMessage) -> bool {
    let m = &cm.msg;
    if m.user.as_ref().and_then(|u| u.id).is_some_and(|id| s.prefs.ignored.contains(&id)) {
        return true;
    }
    app.app_prefs.hide_activity && m.kind == MessageType::Activity
}

/// Local time as the user's clock shows it (24h or 12h).
pub fn clock(app: &App, lt: chrono::DateTime<chrono::Local>, seconds: bool) -> String {
    let f = match (app.app_prefs.clock_24h, seconds) {
        (true, false) => "%H:%M",
        (true, true) => "%H:%M:%S",
        (false, false) => "%-I:%M %p",
        (false, true) => "%-I:%M:%S %p",
    };
    lt.format(f).to_string()
}

/// A square avatar, or the first letter of the name on the user's color.
fn sender_avatar<'a>(app: &App, s: &Session, u: &User, size: f32) -> El<'a> {
    let hash = u.id.and_then(|id| s.model.profiles.get(&id)).and_then(|p| p.user.pfphash.as_deref());
    if let Some(h) = hash.and_then(|h| app.avatars.get(h)).and_then(|h| h.clone()) {
        return image(h).width(size).height(size).into();
    }
    let color = t::parse_color(u.color.as_deref());
    let letter: String = u.display_name().chars().next().unwrap_or('?').to_uppercase().collect();
    container(text(letter).size(size * 0.5).font(Font { weight: font::Weight::Bold, ..MONO() }).color(Color::WHITE))
        .width(size)
        .height(size)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(Color { a: 1.0, ..t::name_color(color) }.scale_alpha(0.85).into()),
            border: iced::Border { radius: (pal().radius * 2.0).min(size / 2.0).into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

fn same_group(prev: Option<&ChatMessage>, m: &Message) -> bool {
    let Some(p) = prev.map(|p| &p.msg) else { return false };
    p.kind == MessageType::User
        && m.kind == MessageType::User
        && p.user.as_ref().and_then(|u| u.id).is_some()
        && p.user.as_ref().and_then(|u| u.id) == m.user.as_ref().and_then(|u| u.id)
        && match (p.created, m.created) {
            (Some(a), Some(b)) => (b - a).abs() < 300.0,
            _ => true,
        }
}

fn message_row<'a>(app: &'a App, s: &'a Session, cm: &'a ChatMessage, prev: Option<&'a ChatMessage>, abs: usize) -> El<'a> {
    let m = &cm.msg;
    let me = s.model.me.id;
    let layout = pal().layout;
    let sender = m.user.as_ref().and_then(|u| u.id);
    let highlighted = sender.is_some() && sender != Some(me) && matches_highlight(&m.text, &app.app_prefs.highlights);
    let alpha = if cm.pending.is_some() { 0.3 } else { 1.0 };
    let fade = |c: Color| Color { a: c.a * alpha, ..c };
    let (base_color, italic, bold, size) = match m.kind {
        MessageType::Error => (ERROR(), false, false, TEXT_SIZE()),
        MessageType::Activity => (MUTED(), true, false, TEXT_SIZE()),
        MessageType::Motd => (MOTD(), false, false, TEXT_SIZE()),
        MessageType::Announcement if layout == Layout::Kordus => (ANNOUNCE(), false, true, TEXT_SIZE() * 1.6),
        MessageType::Announcement => (ANNOUNCE(), false, true, TEXT_SIZE()),
        _ => (FG(), false, false, TEXT_SIZE()),
    };
    let user_msg = m.kind == MessageType::User && m.user.is_some();
    let grouped = layout == Layout::Cozy && same_group(prev, m);

    // The reply quote, if this message is a reply.
    let (reply, raw) = match format::split_reply(&m.text).filter(|_| user_msg) {
        Some((name, quote, rest)) => (Some((name, quote)), rest.to_owned()),
        None => (None, m.text.clone()),
    };

    let mut spans: Vec<Span<'a, Link>> = Vec::new();
    let created = m.created.map(local_time);
    match layout {
        Layout::Irc => {
            if let Some(c) = created {
                spans.push(span(format!("[{}] ", clock(app, c, false))).color(MUTED()).font(MONO()));
            }
            match m.kind {
                MessageType::Activity => spans.push(span("* ").color(fade(MUTED()))),
                MessageType::Error | MessageType::Announcement => spans.push(span("-!- ").color(fade(base_color)).font(MONO_BOLD())),
                _ => {}
            }
        }
        Layout::Kordus => {
            if app.app_prefs.timestamps {
                if let Some(c) = created {
                    spans.push(span(format!("[{}] ", clock(app, c, false))).color(MUTED()).font(MONO()));
                }
            }
        }
        Layout::Cozy => {}
    }
    if user_msg && layout != Layout::Cozy {
        let u = m.user.as_ref().unwrap();
        let color = fade(t::name_color(t::parse_color(u.color.as_deref())));
        let mut name = match layout {
            Layout::Irc => {
                let op = match u.role() {
                    Role::Administrator | Role::Moderator => "@",
                    Role::User => "",
                };
                span(format!("<{op}{}> ", u.display_name())).color(color).font(MONO())
            }
            _ => {
                match u.role() {
                    Role::Administrator => spans.push(span("▎").color(fade(ADMIN_MARK()))),
                    Role::Moderator => spans.push(span("▎").color(fade(MOD_MARK()))),
                    Role::User => {}
                }
                span(format!("{}: ", u.display_name())).color(color).font(MONO())
            }
        };
        if let Some(id) = u.id {
            name = name.link(Link::User(id));
        }
        spans.push(name);
    }
    let body_text = if m.kind == MessageType::Announcement && layout == Layout::Kordus && m.extra.as_ref().and_then(|e| e.marquee.as_ref()).is_none() {
        format!("*** {raw}")
    } else {
        raw
    };
    let users = m.extra.as_ref().and_then(|e| e.users.as_deref());
    for p in format::format(&body_text, users, me) {
        let font = piece_font(&Piece { italic: p.italic || italic, ..p.clone() }, bold);
        let style = |mut sp: Span<'a, Link>| -> Span<'a, Link> {
            sp = sp.font(font).underline(p.underline);
            if p.mention_me && pal().light {
                sp = sp.color(fade(Color::WHITE)).background(LINK());
            } else if p.mention_me {
                sp = sp.color(fade(PAGE())).background(WHITE());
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
    let mut body = column![].spacing(2).width(Length::Fill);
    if let Some((name, quote)) = reply {
        body = body.push(
            row![
                container(space()).width(2).height(TEXT_SIZE() + 2.0).style(|_| container::Style { background: Some(MUTED().into()), ..Default::default() }),
                rich_text::<'_, Link, _, _, _>(vec![span(format!("@{name} ")).color(LINK()).font(MONO_BOLD()), span(quote.to_owned()).color(MUTED()).font(Font { style: font::Style::Italic, ..MONO() })])
                    .size(TEXT_SIZE() * 0.9)
                    .wrapping(Wrapping::None),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        );
    }
    body = body.push(rich);
    if let Some(e) = embeds(app, m) {
        body = body.push(e);
    }
    let body: El = body.into();

    // Cozy: avatar + name/time header for the first message of a group.
    const GUTTER: f32 = 36.0;
    let body: El = match layout {
        Layout::Cozy if user_msg && !grouped => {
            let u = m.user.as_ref().unwrap();
            let color = fade(t::name_color(t::parse_color(u.color.as_deref())));
            let mut name = button(text(u.display_name().to_owned()).size(TEXT_SIZE() + 1.0).font(MONO_BOLD()).color(color)).padding(0).style(text_button(color));
            if let Some(id) = u.id {
                name = name.on_press(Msg::ShowProfile(id));
            }
            let mut head = row![name].spacing(8).align_y(Vertical::Center);
            match u.role() {
                Role::Administrator => head = head.push(role_badge("ADMIN", ADMIN_MARK())),
                Role::Moderator => head = head.push(role_badge("MOD", MOD_MARK())),
                Role::User => {}
            }
            if let Some(c) = created {
                let today = c.date_naive() == chrono::Local::now().date_naive();
                let when = if today { format!("Today at {}", clock(app, c, false)) } else { format!("{} {}", c.format("%Y-%m-%d"), clock(app, c, false)) };
                head = head.push(text(when).size(TEXT_SIZE() * 0.8).color(MUTED()));
            }
            let av: El = match u.id {
                Some(id) => mouse_area(sender_avatar(app, s, u, GUTTER)).on_press(Msg::ShowProfile(id)).interaction(iced::mouse::Interaction::Pointer).into(),
                None => sender_avatar(app, s, u, GUTTER),
            };
            let main = column![head, body].spacing(2).width(Length::Fill);
            let line: El = if t::tweaks().avatars { row![av, main].spacing(10).into() } else { main.into() };
            container(line).padding(Padding { top: if prev.is_some() { 8.0 } else { 0.0 }, ..Padding::ZERO }).into()
        }
        Layout::Cozy if !t::tweaks().avatars => body,
        Layout::Cozy => {
            let side: El = match (grouped && s.hovered == Some(abs), created) {
                (true, Some(c)) => container(text(clock(app, c, false)).size(9).color(MUTED())).width(GUTTER).align_x(Horizontal::Right).into(),
                _ => space().width(GUTTER).into(),
            };
            row![side, body].spacing(10).into()
        }
        _ => body,
    };

    let hovered = s.hovered == Some(abs);
    let content: El = if hovered {
        let mut meta = row![].spacing(0).align_y(Vertical::Top);
        if layout != Layout::Cozy {
            if let Some(c) = created {
                let today = c.date_naive() == chrono::Local::now().date_naive();
                let stamp = if today { clock(app, c, true) } else { format!("{} {}", c.format("%Y-%m-%d"), clock(app, c, true)) };
                meta = meta.push(container(label(stamp).size(TEXT_SIZE() * 0.8)).padding([0, 6]));
            }
        }
        let small = |l: &'static str, msg: Msg| button(label(l).size(TEXT_SIZE() * 0.8)).padding([1, 6]).style(message_button).on_press(msg);
        if user_msg && cm.pending.is_none() && s.model.can_write_current() {
            let name = m.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
            meta = meta.push(small("reply", Msg::ReplyTo(name.clone(), m.text.clone())));
            if sender != Some(me) {
                meta = meta.push(small("@", Msg::Mention(name)));
            }
        }
        meta = meta.push(small("copy", Msg::CopyText(format::split_reply(&m.text).map(|r| r.2.to_owned()).unwrap_or_else(|| m.text.clone()))));
        if s.model.can_report(m) {
            meta = meta.push(small("report", Msg::AskReport(m.clone())));
        }
        if s.model.can_delete(m) {
            if let Some(id) = m.id {
                meta = meta.push(small("delete", Msg::AskDelete(id)));
            }
        }
        container(row![body, meta].spacing(6)).style(hovered_message).into()
    } else if highlighted {
        container(body).style(highlight_row).into()
    } else {
        body
    };
    mouse_area(content).on_enter(Msg::Hover(Some(abs))).on_exit(Msg::Hover(None)).into()
}

fn role_badge<'a>(l: &'a str, c: Color) -> El<'a> {
    container(text(l).size(9).font(MONO_BOLD()).color(Color::WHITE))
        .padding([0, 4])
        .style(move |_| container::Style { background: Some(c.into()), border: iced::Border { radius: 3.0.into(), ..Default::default() }, ..Default::default() })
        .into()
}

fn jump_button(_: &iced::Theme, st: button::Status) -> button::Style {
    let bg = if matches!(st, button::Status::Hovered | button::Status::Pressed) { LINK() } else { FG() };
    button::Style { background: Some(bg.into()), text_color: PAGE(), border: iced::Border { radius: pal().radius.into(), ..Default::default() }, ..Default::default() }
}

/// Ctrl+K: type part of a room name, Enter to go there.
fn switcher<'a>(s: &'a Session, q: &'a str) -> El<'a> {
    let ql = q.trim().to_lowercase();
    let mut list = column![].spacing(1);
    let mut first = true;
    for r in s.model.sorted_rooms().into_iter().filter(|r| r.room.name.to_lowercase().contains(&ql)).take(10) {
        let unread = r.unread;
        let mut line = row![label(format!("# {}", r.room.name)).width(Length::Fill)].spacing(6);
        if unread > 0 {
            line = line.push(label(format!("{unread} new")).color(UNREAD()));
        }
        list = list.push(button(line).width(Length::Fill).padding([3, 6]).style(list_button(first)).on_press(Msg::SwitcherPick(Some(r.room.id))));
        first = false;
    }
    if first {
        list = list.push(label("No room matches.").color(MUTED()));
    }
    let body = column![
        label("Jump to a room").color(MUTED()),
        text_input("Room name…", q).id(Id::new(SWITCHER_ID)).on_input(Msg::SwitcherInput).on_submit(Msg::SwitcherPick(None)).size(TEXT_SIZE() + 2.0).padding(5).font(MONO()),
        list,
        label("Enter to open · Esc to close · Alt+↑/↓ to step through rooms").size(10).color(MUTED()),
    ]
    .spacing(6);
    opaque(container(body).padding(10).width(380).style(commands_popup_style))
}

fn highlight_row(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Color { a: 0.18, ..ERROR() }.into()),
        border: iced::Border { color: Color { a: 0.6, ..ERROR() }, width: 0.0, radius: 0.0.into() },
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
                r = r.push(label("loading image…").size(TEXT_SIZE() * 0.8).color(MUTED()));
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
        grid = grid.push(label("No emoji found").color(MUTED()));
    }
    let search = text_input("Search emoji…", &p.query).on_input(Msg::EmojiQuery).size(TEXT_SIZE()).padding(4);
    let body = column![
        tabs,
        search,
        label(title).size(TEXT_SIZE() * 0.85).color(MUTED()),
        scrollable(grid)
            .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().spacing(4)))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(scrollbar),
        label("Shift-click to add several. Twemoji © Twitter, CC-BY 4.0").size(10).color(MUTED()),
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
            label(format!("/{name}{}", if args.is_empty() { String::new() } else { format!(" {args}") })).font(MONO_BOLD()),
            label(*help).font(Font { style: font::Style::Italic, ..MONO() }),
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
    let my_color = m.my_color.as_deref().map(|c| t::parse_color(Some(c))).unwrap_or(FG());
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
            .size(TEXT_SIZE())
            .font(MONO())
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
        Dialog::Settings(tab) => settings_dialog(app, s, *tab),
        Dialog::Profile { name, bio, confirm_name, .. } => profile_dialog(app, s, name, bio, confirm_name.as_deref()),
        Dialog::Color { choices, hovered } => color_dialog(app, s, choices, *hovered),
        Dialog::Popup(id) => profile_popup(app, s, *id),
        Dialog::Report { msg, reason, error } => {
            let preview = container(message_preview(app, s, msg)).padding(8).width(Length::Fill).style(|_| container::Style {
                background: Some(PAGE().into()),
                border: iced::Border { color: HBORD(), width: 1.0, radius: 2.0.into() },
                ..Default::default()
            });
            let mut col = column![
                preview,
                label("Why are you reporting this message or user?"),
                text_editor(reason).on_action(Msg::ReportReason).placeholder("Report reason...").height(70).size(TEXT_SIZE()).style(boxed_editor),
            ]
            .spacing(6);
            if *error {
                col = col.push(label("Please write a reason").color(ERROR()));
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
                label("You can delete your account.").color(BIO()),
                label("Doing so will delete all of the information associated with your account, such as its name and bio, as well as your entire message history.").color(BIO()),
                label("To prevent abuse and ban evasion, your Steam ID will be retained, and you will be unable to create a new account for 24 hours.").color(BIO()),
                label("This action cannot be undone.").color(BIO()),
            ]
            .spacing(8);
            if deleting {
                col = col.push(label(if matches!(phase, DeletePhase::Deleting { gamble: true }) { "Spinning the cylinder…" } else { "Deleting…" }).color(ERROR()));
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
                        background: Some(PAGE().into()),
                        border: iced::Border { color: HBORD(), width: 1.0, radius: 2.0.into() },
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
        push_text(&mut spans, &p.text, false, &|sp| sp.font(font).underline(p.underline).color(FG()));
    }
    rich_text(spans).size(TEXT_SIZE()).into()
}

/// Accent presets for Settings > Appearance.
const ACCENTS: [&str; 10] = ["#38fa97", "#5865f2", "#e01e5a", "#f0a020", "#1d9bf0", "#a970ff", "#ff5c8a", "#2ec4b6", "#e98b49", "#dcdcdc"];

/// A row of choices, one of them selected.
fn choices<'a>(name: &'a str, items: &[&'a str], current: u8, msg: impl Fn(u8) -> Msg) -> El<'a> {
    let mut r = row![].spacing(4).align_y(Vertical::Center);
    for (i, it) in items.iter().enumerate() {
        r = r.push(button(label(*it).wrapping(Wrapping::None)).padding([2, 8]).style(list_button(i as u8 == current)).on_press(msg(i as u8)));
    }
    row![label(name).width(110), r.wrap().vertical_spacing(4)].align_y(Vertical::Center).into()
}

/// A `#rrggbb` color field with a swatch; empty keeps the theme's color.
fn color_field<'a>(name: &'a str, value: &Option<String>, set: impl Fn(Option<String>) -> Msg + 'a) -> El<'a> {
    let raw = value.clone().unwrap_or_default();
    let shown = t::parse_hex(&raw);
    let swatch = container(space().width(18).height(18)).style(move |_| container::Style {
        background: shown.map(Into::into),
        border: iced::Border { color: BORDER(), width: 1.0, radius: 2.0.into() },
        ..Default::default()
    });
    let bad = !raw.is_empty() && shown.is_none();
    let set = std::rc::Rc::new(set);
    let s2 = set.clone();
    row![
        label(name).width(110),
        swatch,
        text_input("theme default", &raw)
            .on_input(move |v| s2(if v.trim().is_empty() { None } else { Some(v.trim().chars().take(7).collect()) }))
            .size(TEXT_SIZE())
            .font(MONO())
            .padding(3)
            .width(110),
        button(label("reset")).padding([1, 6]).style(message_button).on_press(set(None)),
        label(if bad { "use #rrggbb" } else { "" }).color(ERROR()),
    ]
    .spacing(6)
    .align_y(Vertical::Center)
    .into()
}

/// Settings > Appearance > Customize: changes on top of the chosen theme.
fn customize<'a>(l: &kordus_storage::Look) -> El<'a> {
    let with = |f: &dyn Fn(&mut kordus_storage::Look)| {
        let mut n = l.clone();
        f(&mut n);
        Msg::SetLook(n)
    };
    let mut accents = row![label("Accent").width(110)].spacing(4).align_y(Vertical::Center);
    for hex in ACCENTS {
        let c = t::parse_hex(hex).unwrap_or(Color::WHITE);
        let on = l.accent.as_deref() == Some(hex);
        accents = accents.push(
            button(space().width(16).height(16))
                .padding(0)
                .style(move |_, st| button::Style {
                    background: Some(c.into()),
                    border: iced::Border {
                        color: if on || st == button::Status::Hovered { WHITE() } else { Color::TRANSPARENT },
                        width: 2.0,
                        radius: 3.0.into(),
                    },
                    ..Default::default()
                })
                .on_press(with(&|n| n.accent = Some(hex.to_owned()))),
        );
    }
    let mut col = column![
        section("CUSTOMIZE"),
        label("These go on top of any theme. Leave a color empty to keep the theme's.").color(MUTED()),
        accents,
        color_field("Accent color", &l.accent, {
            let l = l.clone();
            move |v| Msg::SetLook(kordus_storage::Look { accent: v, ..l.clone() })
        }),
        color_field("Background", &l.background, {
            let l = l.clone();
            move |v| Msg::SetLook(kordus_storage::Look { background: v, ..l.clone() })
        }),
        color_field("Text", &l.text, {
            let l = l.clone();
            move |v| Msg::SetLook(kordus_storage::Look { text: v, ..l.clone() })
        }),
        choices("Font", &["Theme", "Sans-serif", "Monospace"], l.font, |v| with(&|n| n.font = v)),
        choices("Corners", &["Theme", "Square", "Rounded", "Round"], l.corners, |v| with(&|n| n.corners = v)),
        choices("Spacing", &["Compact", "Normal", "Roomy"], l.density, |v| with(&|n| n.density = v)),
        row![
            label("Text size").width(110),
            iced::widget::slider(10.0..=20.0f32, l.text_size, {
                let l = l.clone();
                move |v| Msg::SetLook(kordus_storage::Look { text_size: v, ..l.clone() })
            })
            .step(1.0f32)
            .width(Length::Fill),
            label(format!("{:.0} pt", l.text_size)).width(48),
        ]
        .spacing(6)
        .align_y(Vertical::Center),
        checkbox(l.avatars)
            .label("Avatars next to messages (Blurple and Aubergine)")
            .on_toggle({
                let l = l.clone();
                move |v| Msg::SetLook(kordus_storage::Look { avatars: v, ..l.clone() })
            })
            .size(14)
            .text_size(TEXT_SIZE())
            .font(MONO())
            .style(t::check_box),
    ]
    .spacing(8);
    col = column![col]
        .push(section("POP-UPS"))
        .push(choices(
            "Corner",
            &["Usual", "Top right", "Bottom right", "Top left", "Bottom left"],
            l.popup_corner,
            |v| with(&|n| n.popup_corner = v),
        ))
        .push(
            row![
                label("Stay up for").width(110),
                iced::widget::slider(3..=30u8, l.popup_seconds.clamp(3, 30), {
                    let l = l.clone();
                    move |v| Msg::SetLook(kordus_storage::Look { popup_seconds: v, ..l.clone() })
                })
                .width(Length::Fill),
                label(format!("{} s", l.popup_seconds)).width(48),
                button(label("Test")).padding([1, 8]).style(dialog_button(false)).on_press(Msg::PreviewPopup),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        )
        .push(section(if cfg!(target_os = "macos") { "MENU BAR AND DOCK" } else { "TRAY" }))
        .push(
            checkbox(l.tray_icon)
                .label(if cfg!(target_os = "macos") { "Menu bar icon (off: closing the window quits)" } else { "Tray icon (off: closing the window quits)" })
                .on_toggle({
                    let l = l.clone();
                    move |v| Msg::SetLook(kordus_storage::Look { tray_icon: v, ..l.clone() })
                })
                .size(14)
                .text_size(TEXT_SIZE())
                .font(MONO())
                .style(t::check_box),
        )
        .spacing(8);
    if cfg!(target_os = "macos") {
        col = col
            .push(
                checkbox(l.show_dock)
                    .label("Show Kordus in the Dock (off: menu bar only)")
                    .on_toggle({
                        let l = l.clone();
                        move |v| Msg::SetLook(kordus_storage::Look { show_dock: v, tray_icon: l.tray_icon || !v, ..l.clone() })
                    })
                    .size(14)
                    .text_size(TEXT_SIZE())
                    .font(MONO())
                    .style(t::check_box),
            )
            .push(
                row![
                    label("Window opacity").width(110),
                    iced::widget::slider(60..=100u8, l.opacity.clamp(60, 100), {
                        let l = l.clone();
                        move |v| Msg::SetLook(kordus_storage::Look { opacity: v, ..l.clone() })
                    })
                    .width(Length::Fill),
                    label(format!("{}%", l.opacity)).width(48),
                ]
                .spacing(6)
                .align_y(Vertical::Center),
            );
    }
    col.push(button(label("Reset all customization")).padding([3, 10]).style(dialog_button(true)).on_press(Msg::ResetLook)).into()
}

fn check<'a>(on: bool, l: &'a str, msg: fn(bool) -> Msg) -> El<'a> {
    checkbox(on).label(l).on_toggle(msg).size(14).text_size(TEXT_SIZE()).font(MONO()).style(t::check_box).into()
}

fn section<'a>(l: &'a str) -> El<'a> {
    label(l).font(MONO_BOLD()).color(MUTED()).into()
}

fn hour_picker<'a>(value: u8, msg: fn(u8) -> Msg) -> El<'a> {
    row![
        button(label("−")).padding([0, 6]).style(dialog_button(false)).on_press(msg((value + 23) % 24)),
        container(label(format!("{value:02}:00"))).width(46).align_x(Horizontal::Center),
        button(label("+")).padding([0, 6]).style(dialog_button(false)).on_press(msg((value + 1) % 24)),
    ]
    .spacing(2)
    .align_y(Vertical::Center)
    .into()
}

fn settings_dialog<'a>(app: &'a App, s: &'a Session, tab: SettingsTab) -> El<'a> {
    let p = &app.app_prefs;
    let tabs = [
        (SettingsTab::General, "General"),
        (SettingsTab::Appearance, "Appearance"),
        (SettingsTab::Customize, "Customize"),
        (SettingsTab::Chat, "Chat"),
        (SettingsTab::Notifications, "Notifications"),
        (SettingsTab::Presence, "Rich presence"),
        (SettingsTab::Accounts, "Accounts"),
    ];
    let mut side = column![].spacing(2).width(130);
    for (t, l) in tabs {
        side = side.push(button(label(l)).width(Length::Fill).padding([4, 8]).style(list_button(t == tab)).on_press(Msg::SettingsTab(t)));
    }
    side = side.push(space().height(Length::Fill));
    side = side.push(dbutton("Close", false, Some(Msg::CloseDialog)));

    let body: El = match tab {
        SettingsTab::General => column![
            section("STARTUP"),
            check(p.autostart, if cfg!(target_os = "macos") { "Open Kordus Native when you log in" } else { "Start Kordus Native when Windows starts" }, Msg::ToggleAutostart),
            check(p.start_minimized, if cfg!(target_os = "macos") { "Start hidden in the menu bar" } else { "Start hidden in the tray" }, Msg::ToggleStartMinimized),
            check(p.custom_titlebar, if cfg!(target_os = "macos") { "Kordus title bar (off: the standard macOS one)" } else { "Kordus title bar (off: Windows title bar)" }, Msg::ToggleTitlebar),
            section("SOUND"),
            check(p.sfx, "Sound effects", Msg::ToggleSfx),
            row![label("Volume").width(80), iced::widget::slider(0..=100u8, p.sfxvol, Msg::SfxVolume).on_release(Msg::SfxVolumeDone).width(Length::Fill), label(format!("{}%", p.sfxvol)).width(40)]
                .spacing(6)
                .align_y(Vertical::Center),
            check(p.sfxinc, "Incoming message sounds", Msg::ToggleSfxInc),
            section("SERVER"),
            server_settings(app),
            section("DATA"),
            row![dbutton("Download my data", false, Some(Msg::Takeout)), dbutton("Delete my account", true, Some(Msg::AskDeleteAccount))].spacing(6),
            link_button("Privacy Policy", Msg::OpenUrl(format!("{}/privacypolicy.html", kordus_api::base_url()))),
            space().height(Length::Fill),
            label("Kordus Client is developed by Lyra Rebane in collaboration with Mike Klubnika.").size(11).color(MUTED()),
            label(format!("Kordus Native {} is an unofficial native desktop client for it.", env!("CARGO_PKG_VERSION"))).size(11).color(MUTED()),
        ]
        .spacing(8)
        .into(),
        SettingsTab::Appearance => {
            let mut grid = column![].spacing(6);
            for (i, th) in THEMES.iter().enumerate() {
                grid = grid.push(theme_card(i, th, i == t::current()));
            }
            column![
                section("THEME"),
                grid,
                section("SIZE"),
                row![
                    label("UI scale").width(80),
                    iced::widget::slider(0.8..=1.5f32, p.ui_scale, Msg::SetScale).step(0.05f32).width(Length::Fill),
                    label(format!("{:.0}%", p.ui_scale * 100.0)).width(48),
                ]
                .spacing(6)
                .align_y(Vertical::Center),
                check(p.is_4by3, "Use 4:3 aspect ratio", Msg::Toggle4by3),
            ]
            .spacing(8)
            .into()
        }
        SettingsTab::Customize => customize(&p.look),
        SettingsTab::Chat => column![
            section("MESSAGES"),
            check(p.timestamps, "Always show timestamps (IRC Classic always does)", Msg::ToggleTimestamps),
            check(p.clock_24h, "24-hour clock", Msg::ToggleClock24),
            check(p.hide_activity, "Hide join, leave and other activity lines", Msg::ToggleHideActivity),
            check(p.embeds, "Show imgur images in chat", Msg::ToggleEmbeds),
            section("IGNORED"),
            ignored_list(s),
            section("SHORTCUTS"),
            label("Ctrl+F search this room · Ctrl+K jump to a room · Alt+↑/↓ previous/next room").color(MUTED()),
            label("↑ in an empty box: your last message · Tab: complete @names and /commands · Esc: close").color(MUTED()),
            label("Hover a message for reply, copy, report and delete.").color(MUTED()),
        ]
        .spacing(8)
        .into(),
        SettingsTab::Notifications => column![
            section("POP-UPS"),
            check(p.notify_pings, "When someone pings me or says a highlight word", Msg::ToggleNotifyPings),
            check(p.notify_all, "For every message in the open room while Kordus is in the background", Msg::ToggleNotifyAll),
            highlights_editor(app, s),
            section("DO NOT DISTURB"),
            check(p.dnd, "Do not disturb now (no incoming sounds or pop-ups)", Msg::SetDnd),
            check(p.quiet_hours, "Quiet hours: turn on Do not disturb every day", Msg::ToggleQuietHours),
            row![label("from"), hour_picker(p.quiet_from, Msg::QuietFrom), label("to"), hour_picker(p.quiet_to, Msg::QuietTo)].spacing(8).align_y(Vertical::Center),
            label("Do not disturb only affects this app. Others still see you as online.").size(11).color(MUTED()),
        ]
        .spacing(8)
        .into(),
        SettingsTab::Presence => presence_settings(app, s),
        SettingsTab::Accounts => {
            let mut accounts = column![].spacing(6);
            for a in &app.accounts {
                let active = a.id == s.account;
                let mut r = row![avatar(app, a.pfphash.as_deref(), 28.0), label(a.name.as_str()).width(Length::Fill)].spacing(8).align_y(Vertical::Center);
                if active {
                    r = r.push(label("active").color(ONLINE()));
                } else {
                    r = r.push(button(label(if a.session_valid { "Switch" } else { "Sign in" })).padding([1, 8]).style(dialog_button(false)).on_press(Msg::OpenAccount(a.id)));
                }
                accounts = accounts.push(r);
            }
            column![section("ACCOUNTS"), accounts, dbutton("Add account", false, Some(Msg::StartLoginNew))].spacing(8).into()
        }
    };
    let content = row![
        side.height(Length::Fill),
        container(space()).width(1).height(Length::Fill).style(rule_line),
        scrollable(container(body).padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill).width(Length::Fill).style(scrollbar),
    ]
    .spacing(12)
    .height(460);
    dialog_frame(app, Some("Settings"), 680.0, content.into())
}

fn server_settings<'a>(app: &'a App) -> El<'a> {
    let cur = kordus_api::server();
    let mut col = column![
        label(if cur.is_official() { "Connected to kordusclient.com (the official server).".to_owned() } else { format!("Connected to a custom server: {}", cur.host) }).color(if cur.is_official() { MUTED() } else { AWAY() }),
        row![
            text_input("https://my-kordus.example", &app.server_input).on_input(Msg::ServerInput).on_submit(Msg::ServerApply).size(TEXT_SIZE()).padding(3).font(MONO()),
            button(label("Switch")).padding([2, 10]).style(dialog_button(false)).on_press(Msg::ServerApply),
        ]
        .spacing(6),
    ]
    .spacing(6);
    if !cur.is_official() {
        col = col.push(link_button("Back to kordusclient.com", Msg::ServerReset));
    }
    match &app.server_status {
        Some(Ok(t)) => col = col.push(label(t.as_str()).color(MUTED())),
        Some(Err(e)) => col = col.push(label(e.as_str()).color(ERROR())),
        None => {}
    }
    col.push(label("For self-hosted copies of the Kordus server. Each server has its own accounts and sign-in; switching restarts the app.").size(11).color(MUTED())).into()
}

/// A small preview of a theme: its colors and a sample message line.
fn theme_card<'a>(i: usize, th: &'static Palette, selected: bool) -> El<'a> {
    let font = if th.sans { SANS } else { Font::MONOSPACE };
    let sample: El = match th.layout {
        Layout::Irc => rich_text::<'_, Link, _, _, _>(vec![span("[21:37] ").color(th.muted), span("<@tester> ").color(th.link), span("hello world").color(th.fg)]).font(font).size(12).into(),
        Layout::Cozy => row![
            container(space()).width(22).height(22).style(move |_| container::Style { background: Some(th.link.into()), border: iced::Border { radius: 11.0.into(), ..Default::default() }, ..Default::default() }),
            column![text("tester").font(Font { weight: font::Weight::Bold, ..font }).size(12).color(th.strong), text("hello world").font(font).size(12).color(th.fg)],
        ]
        .spacing(6)
        .into(),
        Layout::Kordus => rich_text::<'_, Link, _, _, _>(vec![span("tester: ").color(th.link), span("hello world").color(th.fg)]).font(font).size(12).into(),
    };
    let swatches = [th.side_top, th.bg, th.panel, th.link, th.fg]
        .iter()
        .fold(row![].spacing(0), |r, c| {
            let c = *c;
            r.push(container(space()).width(14).height(28).style(move |_| container::Style { background: Some(c.into()), ..Default::default() }))
        });
    let preview = container(row![swatches, container(sample).padding([0, 8]).width(Length::Fill)].align_y(Vertical::Center))
        .width(Length::Fill)
        .style(move |_| container::Style { background: Some(th.panel.into()), border: iced::Border { color: th.border, width: 1.0, radius: th.radius.into() }, ..Default::default() });
    let desc = match i {
        0 => "The look of the Kordus website",
        1 => "Green phosphor terminal",
        2 => "Grey windows, [time] <nick> lines",
        3 => "Dark, roomy, grouped with avatars",
        _ => "Light, purple sidebar, grouped with avatars",
    };
    button(
        row![
            column![label(th.name).font(MONO_BOLD()), label(desc).size(11).color(MUTED())].width(200).spacing(2),
            preview,
        ]
        .spacing(8)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(4)
    .style(list_button(selected))
    .on_press(Msg::SetTheme(i))
    .into()
}

fn presence_settings<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let p = &app.app_prefs;
    let modes = [(0u8, "Off"), (1, "Custom text"), (2, "App or game I'm using"), (3, "Spotify song")];
    let mut mode_row = row![].spacing(4);
    for (m, l) in modes {
        mode_row = mode_row.push(button(label(l)).padding([3, 8]).style(list_button(p.presence_mode == m)).on_press(Msg::PresenceMode(m)));
    }
    let mut col = column![
        label("Puts a status line at the top of your public bio, like Discord's \"Playing\" status. Everyone who opens your profile sees it.").color(MUTED()),
        section("SHOW"),
        mode_row.wrap(),
    ]
    .spacing(8);
    if p.presence_mode == 1 {
        col = col.push(row![label("Playing:"), text_input("Godot Engine", &p.presence_custom).on_input(Msg::PresenceCustom).size(TEXT_SIZE()).padding(4).font(MONO())].spacing(6).align_y(Vertical::Center));
    }
    if p.presence_mode == 2 {
        col = col.push(label("Detects Steam games and common apps (Godot, Blender, VS Code, Photoshop…) from the window you have open.").size(11).color(MUTED()));
    }
    if p.presence_mode == 3 {
        col = col.push(label("Reads the song from the Spotify desktop app's window title. Nothing is sent while Spotify is paused.").size(11).color(MUTED()));
        col = col.push(check(p.presence_scroll, "Scroll long song names", Msg::TogglePresenceScroll));
    }
    col = col.push(section("LOCAL TIME"));
    col = col.push(check(p.bio_clock, "Show my local time and how long I've been online", Msg::ToggleBioClock));
    col = col.push(section("UPDATE RATE"));
    col = col.push(
        row![
            label("Every"),
            iced::widget::slider(crate::presence::MIN_INTERVAL..=120u32, p.presence_interval.max(crate::presence::MIN_INTERVAL), Msg::PresenceInterval).step(5u32).width(Length::Fill),
            label(format!("{} s", p.presence_interval.max(crate::presence::MIN_INTERVAL))).width(48),
        ]
        .spacing(6)
        .align_y(Vertical::Center),
    );
    col = col.push(label("Your bio is only re-sent when the text changes, and never more often than this.").size(11).color(MUTED()));
    // Preview of what goes on top of the bio.
    let preview = app.presence_preview(s);
    col = col.push(section("PREVIEW"));
    col = col.push(
        container(label(if preview.is_empty() { "(nothing yet)".to_owned() } else { preview }).color(BIO()))
            .padding(8)
            .width(Length::Fill)
            .style(|_| container::Style { background: Some(PAGE().into()), border: iced::Border { color: HBORD(), width: 1.0, radius: pal().radius.into() }, ..Default::default() }),
    );
    col.into()
}

fn highlights_editor<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let mut words = row![label("Highlight words:")].spacing(4).align_y(Vertical::Center);
    if app.app_prefs.highlights.is_empty() {
        words = words.push(label("none").color(MUTED()));
    }
    for w in &app.app_prefs.highlights {
        words = words.push(button(label(format!("{w} ×"))).padding([1, 6]).style(dialog_button(false)).on_press(Msg::RemoveHighlight(w.clone())));
    }
    let add = row![
        text_input("add a word…", &s.highlight_input).on_input(Msg::HighlightInput).on_submit(Msg::AddHighlight).size(TEXT_SIZE()).padding(3),
        dbutton("Add", false, Some(Msg::AddHighlight)),
    ]
    .spacing(4);
    column![words.wrap(), add].spacing(4).into()
}

fn ignored_list<'a>(s: &'a Session) -> El<'a> {
    if s.prefs.ignored.is_empty() {
        return label("Ignored users: none (/ignore name)").color(MUTED()).into();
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
    let name = text(p.user.display_name()).size(TEXT_SIZE() * 1.5).color(t::parse_color(p.user.color.as_deref()));
    col = col.push(row![avatar(app, p.user.pfphash.as_deref(), 64.0), column![name, label(joined_text(p)).size(TEXT_SIZE() * 0.8).color(MUTED())].spacing(2)].spacing(6));
    col = col.push(hline(|_| container::Style { background: Some(Color { a: 0.1, ..FG() }.into()), ..Default::default() }));
    if let Some(bio) = p.user.bio.as_deref().filter(|b| !b.is_empty()) {
        col = col.push(heading(app, "BIO", TEXT_SIZE() + 2.0)).push(container(scrollable(emoji_text(bio, TEXT_SIZE(), BIO())).height(Length::Shrink)).max_height(110));
    }
    col = col.push(heading(app, "OWNED GAMES", TEXT_SIZE() + 2.0)).push(games_row(app, p.user.owned.as_deref().unwrap_or(&[])));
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
    let name_input = text_input("", name).on_input(Msg::ProfileName).on_submit(Msg::SubmitName).size(TEXT_SIZE() * 1.5).width(212).style(t::input);
    let color_btn = button(space().width(24).height(24))
        .padding(0)
        .style(|_, st| button::Style {
            background: Some(if matches!(st, button::Status::Hovered) { DANGER() } else { rgb(0xEF, 0x66, 0x66) }.into()),
            border: iced::Border { color: rgb(0x85, 0x85, 0x85), width: 1.0, radius: 2.0.into() },
            ..Default::default()
        })
        .on_press(Msg::OpenColors);
    let meta = row![label(joined_text(&p)).size(TEXT_SIZE() * 0.8).color(MUTED()).width(Length::Fill), iced::widget::tooltip(color_btn, container(label("Change name color")).padding(4).style(commands_popup_style), iced::widget::tooltip::Position::Top)]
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
        .push(hline(|_| container::Style { background: Some(Color { a: 0.1, ..FG() }.into()), ..Default::default() }))
        .push(heading(app, "BIO", TEXT_SIZE() + 2.0))
        .push(text_editor(bio).on_action(Msg::ProfileBio).height(7.0 * 17.0).size(TEXT_SIZE()).style(boxed_editor))
        .push(heading(app, "OWNED GAMES", TEXT_SIZE() + 2.0))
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
    .size(TEXT_SIZE())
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
