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
use crate::format::{self, Piece};
use crate::theme::{self as t, *};

pub const MESSAGES_ID: &str = "messages";
pub const COMPOSER_ID: &str = "composer";

type El<'a> = Element<'a, Msg>;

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

pub fn view(app: &App) -> El<'_> {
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
    let alpha = if cm.pending.is_some() { 0.3 } else { 1.0 };
    let fade = |c: Color| Color { a: c.a * alpha, ..c };
    let (base_color, italic, bold, size) = match m.kind {
        MessageType::Error => (ERROR, false, false, TEXT_SIZE),
        MessageType::Activity => (MUTED, true, false, TEXT_SIZE),
        MessageType::Motd => (MOTD, false, false, TEXT_SIZE),
        MessageType::Announcement => (ANNOUNCE, false, true, TEXT_SIZE * 1.6),
        _ => (FG, false, false, TEXT_SIZE),
    };
    let mut spans: Vec<Span<'a, UserId>> = Vec::new();
    if m.kind == MessageType::User {
        if let Some(u) = &m.user {
            match u.role() {
                Role::Administrator => spans.push(span("▎").color(fade(ADMIN_MARK))),
                Role::Moderator => spans.push(span("▎").color(fade(MOD_MARK))),
                Role::User => {}
            }
            let mut name = span(format!("{}: ", u.display_name())).color(fade(t::parse_color(u.color.as_deref()))).font(MONO);
            if let Some(id) = u.id {
                name = name.link(id);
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
        let mut sp = span(p.text.clone()).font(piece_font(&Piece { italic: p.italic || italic, ..p.clone() }, bold)).underline(p.underline);
        if p.mention_me {
            sp = sp.color(fade(PAGE)).background(WHITE);
        } else if p.mention {
            sp = sp.color(fade(Color { a: 0.8, ..base_color }));
        } else {
            sp = sp.color(fade(base_color));
        }
        if let Some(id) = p.user {
            sp = sp.link(id);
        }
        spans.push(sp);
    }
    let body = rich_text(spans).size(size).on_link_click(Msg::ShowProfile).width(Length::Fill);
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
    } else {
        body.into()
    };
    mouse_area(content).on_enter(Msg::Hover(Some(abs))).on_exit(Msg::Hover(None)).into()
}

fn commands_popup(s: &Session) -> Option<El<'_>> {
    let input = s.composer.text();
    let input = input.trim_end_matches('\n');
    if !input.starts_with('/') || !s.model.can_write_current() {
        return None;
    }
    let matching: Vec<_> = COMMANDS
        .iter()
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
            label(online),
        ]
        .align_y(Vertical::Center),
    )
    .padding(2)
    .height(19)
    .style(status_line(banned.is_some()));

    let writable = m.can_write_current();
    let body: El = if writable {
        let has_popup = s.composer.text().starts_with('/');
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
        let buttons = column![send, row![fmt("B", "**"), fmt("I", "*"), fmt("U", "__")]].width(100).height(Length::Fill);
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
    let mut spans: Vec<Span<'_, UserId>> = Vec::new();
    if let Some(u) = &m.user {
        if u.name.is_some() && m.kind == MessageType::User {
            spans.push(span(format!("{}: ", u.display_name())).color(t::parse_color(u.color.as_deref())));
        }
    }
    for p in format::format(&m.text, m.extra.as_ref().and_then(|e| e.users.as_deref()), me) {
        spans.push(span(p.text.clone()).font(piece_font(&p, false)).underline(p.underline).color(FG));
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
        col = col.push(heading(app, "BIO", TEXT_SIZE + 2.0)).push(container(scrollable(label(bio).color(BIO)).height(Length::Shrink)).max_height(110));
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
