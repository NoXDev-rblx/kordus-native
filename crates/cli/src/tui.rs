//! `kordus` with no subcommand: a full chat client in the terminal.
//!
//! Rooms on the left, messages in the middle, people on the right, a line to
//! type in at the bottom. Same server, same accounts and the same chat logic
//! (kordus-core) as the desktop app.

use std::io::Write as _;
use std::time::Duration;

use crossterm::event::{Event as TermEvent, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use crossterm::execute;
use futures_util::StreamExt;
use kordus_api::socket::{self, Command, Event, SocketConfig};
use kordus_api::{Message, MessageType, Presence, Role, RoomId, User, MESSAGE_MAX};
use kordus_core::chat::{ChatMessage, ChatModel};
use kordus_core::format::{format as fmt_text, split_reply};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::common::*;

pub struct Options {
    pub bell: bool,
    pub room: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Connecting,
    Connected,
    Retrying(String),
    Failed(String),
}

struct Tui {
    model: ChatModel,
    sock: socket::SocketHandle,
    status: Status,
    input: Vec<char>,
    cursor: usize,
    /// Lines scrolled up from the bottom.
    scroll: u16,
    sent: Vec<String>,
    history_pos: Option<usize>,
    note: Option<String>,
    bell: bool,
    want_room: Option<String>,
    serial: u64,
    replying: Option<(String, String)>,
    show_users: bool,
}

/// Puts the terminal back however we leave (error, panic, Ctrl+C).
struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
        ratatui::restore();
    }
}

pub async fn run(want: Option<&str>, opts: Options) -> Res<()> {
    eprintln!("Connecting to {}…", kordus_api::server().host);
    let (_acc, cookie, me) = session_me(want).await?;
    let (sock, mut events) = socket::spawn(SocketConfig::kordus(cookie.expose().to_owned()));
    drop(cookie);

    let mut term = ratatui::init();
    let _restore = Restore;
    let _ = execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    let mut t = Tui {
        model: ChatModel::new(me),
        sock,
        status: Status::Connecting,
        input: Vec::new(),
        cursor: 0,
        scroll: 0,
        sent: Vec::new(),
        history_pos: None,
        note: Some("Welcome! Tab/Ctrl+N: next room · Enter: send · /help · Ctrl+C: quit".into()),
        bell: opts.bell,
        want_room: opts.room,
        serial: 0,
        replying: None,
        show_users: true,
    };
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        draw(&mut term, &mut t)?;
        tokio::select! {
            ev = events.recv() => match ev {
                Some(Event::Stopped) | None => break,
                Some(ev) => t.on_socket(ev),
            },
            key = keys.next() => match key {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => {
                    if t.on_key(k) {
                        break;
                    }
                }
                Some(Ok(TermEvent::Mouse(m))) => match m.kind {
                    MouseEventKind::ScrollUp => t.scroll = t.scroll.saturating_add(3),
                    MouseEventKind::ScrollDown => t.scroll = t.scroll.saturating_sub(3),
                    _ => {}
                },
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(format!("terminal: {e}")),
                None => break,
            },
            _ = tick.tick() => {}
        }
    }
    t.sock.send(Command::Shutdown);
    Ok(())
}

fn draw(term: &mut DefaultTerminal, t: &mut Tui) -> Res<()> {
    term.draw(|f| t.render(f)).map(|_| ()).map_err(|e| format!("terminal: {e}"))
}

impl Tui {
    fn on_socket(&mut self, ev: Event) {
        match ev {
            Event::Connecting { .. } => self.status = Status::Connecting,
            Event::Connected => {
                self.status = Status::Connected;
                self.sock.send(Command::Status(Presence::Online));
            }
            Event::Disconnected { reason, retry_in } => self.status = Status::Retrying(format!("{reason}, retrying in {}s", retry_in.as_secs())),
            Event::Rejected(r) => self.status = Status::Failed(format!("refused: {r} (try `kordus login`)")),
            Event::Rooms(rooms) => {
                let preferred = self.want_room.take().and_then(|w| find_room(&rooms, &w).ok());
                if let Some(r) = self.model.apply_rooms(rooms, preferred) {
                    self.switch_room(r);
                }
            }
            Event::History(msgs) => self.model.apply_history(msgs),
            Event::Message(m) => {
                let r = self.model.ingest(m, true);
                if r.mentioned_me && self.bell {
                    let _ = std::io::stdout().write_all(b"\x07");
                    let _ = std::io::stdout().flush();
                }
            }
            Event::Deleted(ids) => self.model.delete(&ids),
            Event::Profiles(p) => {
                self.model.apply_profiles(p);
            }
            Event::Ego(e) => {
                if e.banned.is_some() {
                    self.model.me.banned = e.banned;
                }
            }
            Event::AccountDeleteResult { .. } | Event::Stopped => {}
        }
    }

    fn switch_room(&mut self, room: RoomId) {
        self.model.switch_room(room);
        self.model.mark_current_read();
        self.sock.send(Command::RoomChange(room));
        self.scroll = 0;
        self.replying = None;
    }

    fn step_room(&mut self, d: i32) {
        let ids: Vec<RoomId> = self.model.sorted_rooms().iter().map(|r| r.room.id).collect();
        if ids.is_empty() {
            return;
        }
        let cur = self.model.current.and_then(|c| ids.iter().position(|i| *i == c)).unwrap_or(0);
        let next = (cur as i32 + d).rem_euclid(ids.len() as i32) as usize;
        self.switch_room(ids[next]);
    }

    /// Returns true to quit.
    fn on_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        self.note = None;
        match k.code {
            KeyCode::Char('c') | KeyCode::Char('d') if ctrl => return true,
            KeyCode::Char('n') if ctrl => self.step_room(1),
            KeyCode::Char('p') if ctrl => self.step_room(-1),
            KeyCode::Up if alt => self.step_room(-1),
            KeyCode::Down if alt => self.step_room(1),
            KeyCode::Char('u') if ctrl => {
                self.input.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('w') if ctrl => {
                let mut i = self.cursor;
                while i > 0 && self.input[i - 1] == ' ' {
                    i -= 1;
                }
                while i > 0 && self.input[i - 1] != ' ' {
                    i -= 1;
                }
                self.input.drain(i..self.cursor);
                self.cursor = i;
            }
            KeyCode::Char('l') if ctrl => self.show_users = !self.show_users,
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.input.len(),
            KeyCode::Char(c) => {
                self.input.insert(self.cursor, c);
                self.cursor += 1;
                self.history_pos = None;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.input.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.input.len() => {
                self.input.remove(self.cursor);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.input.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.input.len(),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_add(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Esc => {
                self.replying = None;
                self.scroll = 0;
            }
            KeyCode::Up => self.history(-1),
            KeyCode::Down => self.history(1),
            KeyCode::Tab => {
                if !self.complete_name() {
                    self.step_room(1);
                }
            }
            KeyCode::BackTab => self.step_room(-1),
            KeyCode::Enter => self.submit(),
            _ => {}
        }
        false
    }

    fn history(&mut self, d: i32) {
        if self.sent.is_empty() || (!self.input.is_empty() && self.history_pos.is_none()) {
            return;
        }
        let n = self.sent.len() as i32;
        let pos = match self.history_pos {
            None if d < 0 => n - 1,
            None => return,
            Some(p) => p as i32 + d,
        };
        if pos >= n {
            self.history_pos = None;
            self.input.clear();
        } else {
            let pos = pos.max(0) as usize;
            self.history_pos = Some(pos);
            self.input = self.sent[pos].chars().collect();
        }
        self.cursor = self.input.len();
    }

    /// `@par` + Tab → `@partial_name `. False when there's nothing to complete.
    fn complete_name(&mut self) -> bool {
        let before: String = self.input[..self.cursor].iter().collect();
        let word_start = before.rfind(' ').map(|i| i + 1).unwrap_or(0);
        let word = &before[word_start..];
        let Some(part) = word.strip_prefix('@').map(str::to_lowercase) else { return false };
        let room = self.model.current.unwrap_or(-2);
        let mut names: Vec<String> = self.model.users_in(room).iter().map(|p| p.user.display_name().to_owned()).collect();
        names.extend(self.model.profiles.values().filter_map(|p| p.user.name.clone()));
        let Some(name) = names.into_iter().find(|n| n.to_lowercase().starts_with(&part)) else { return true };
        let start = before[..word_start].chars().count();
        let replacement: Vec<char> = format!("@{name} ").chars().collect();
        self.input.splice(start..self.cursor, replacement.clone());
        self.cursor = start + replacement.len();
        true
    }

    fn submit(&mut self) {
        let text: String = self.input.iter().collect::<String>().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.input.clear();
        self.cursor = 0;
        self.history_pos = None;
        self.scroll = 0;
        if self.sent.last() != Some(&text) {
            self.sent.push(text.clone());
        }
        if let Some(rest) = text.strip_prefix('/') {
            let (cmd, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
            match cmd {
                "quit" | "exit" | "q" => {
                    self.sock.send(Command::Shutdown);
                    self.note = Some("Bye!".into());
                    return;
                }
                "join" | "j" => {
                    let rooms: Vec<_> = self.model.rooms.values().map(|r| r.room.clone()).collect();
                    match find_room(&rooms, arg) {
                        Ok(r) => self.switch_room(r),
                        Err(e) => self.note = Some(e),
                    }
                    return;
                }
                "reply" | "r" => {
                    self.start_reply(arg);
                    return;
                }
                "users" => {
                    self.show_users = !self.show_users;
                    return;
                }
                "keys" | "?" => {
                    self.note = Some("Tab/Shift+Tab or Ctrl+N/P: rooms · @na+Tab: complete · ↑↓: your messages · PgUp/PgDn: scroll · /reply name · Ctrl+L: people · Ctrl+C: quit".into());
                    return;
                }
                _ => {} // server commands (/help, /me, /shoot, /tower…) go to the server
            }
        }
        let Some(room) = self.model.current else { return };
        if !self.model.can_write_current() {
            self.note = Some("You can't write in this room.".into());
            return;
        }
        let mut text = text;
        if let Some((name, quote)) = self.replying.take() {
            if !text.starts_with('/') {
                text = reply_text(&name, &quote, &text);
            }
        }
        if text.chars().count() > MESSAGE_MAX {
            self.note = Some(format!("Too long: {} of {MESSAGE_MAX} characters.", text.chars().count()));
            return;
        }
        if text.starts_with('/') {
            self.sock.send(Command::Chat { room, message: text, pending: None });
            return;
        }
        self.serial += 1;
        let pending = format!("t{}{}", self.serial, kordus_storage::now());
        let me = &self.model.me;
        let user = User { id: Some(me.id), name: Some(me.name.clone()), role: Some(me.role), color: self.model.my_color.clone(), ..Default::default() };
        self.model.push_local(Message { id: None, created: None, kind: MessageType::User, room, text: text.clone(), user: Some(user), extra: None, resolve: None }, Some(pending.clone()));
        self.sock.send(Command::Chat { room, message: text, pending: Some(pending) });
    }

    /// `/reply name`: quote that person's last message in this room.
    fn start_reply(&mut self, who: &str) {
        let who = who.trim_start_matches('@').to_lowercase();
        let Some(room) = self.model.current else { return };
        let found = self
            .model
            .room_messages(room)
            .rev()
            .find(|cm| cm.msg.kind == MessageType::User && cm.msg.user.as_ref().is_some_and(|u| who.is_empty() || u.display_name().to_lowercase().starts_with(&who)) && cm.msg.user.as_ref().and_then(|u| u.id) != Some(self.model.me.id));
        match found {
            Some(cm) => {
                let name = cm.msg.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
                let body = split_reply(&cm.msg.text).map(|r| r.2).unwrap_or(&cm.msg.text);
                let one: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut q: String = one.chars().take(40).collect();
                if one.chars().count() > 40 {
                    q.push_str("...");
                }
                self.replying = Some((name, q));
            }
            None => self.note = Some("No message to reply to.".into()),
        }
    }

    // ---- drawing ----------------------------------------------------------

    fn render(&mut self, f: &mut Frame) {
        let area = f.area();
        let [top, body, input_area, help] = Layout::vertical([Constraint::Length(1), Constraint::Min(3), Constraint::Length(3), Constraint::Length(1)]).areas(area);
        let wide = area.width >= 100 && self.show_users;
        let cols: Vec<Constraint> = if wide {
            vec![Constraint::Length(22), Constraint::Min(20), Constraint::Length(22)]
        } else if area.width >= 60 {
            vec![Constraint::Length(20), Constraint::Min(20)]
        } else {
            vec![Constraint::Min(20)]
        };
        let parts = Layout::horizontal(cols).split(body);
        self.top_bar(f, top);
        match parts.len() {
            3 => {
                self.rooms(f, parts[0]);
                self.messages(f, parts[1]);
                self.users(f, parts[2]);
            }
            2 => {
                self.rooms(f, parts[0]);
                self.messages(f, parts[1]);
            }
            _ => self.messages(f, parts[0]),
        }
        self.input_box(f, input_area);
        let help_text = self.note.clone().unwrap_or_else(|| "Enter send · Tab rooms · @+Tab names · PgUp/PgDn scroll · /reply · /keys · Ctrl+C quit".into());
        f.render_widget(Paragraph::new(help_text).style(Style::new().fg(Color::DarkGray)), help);
    }

    fn top_bar(&self, f: &mut Frame, area: Rect) {
        let room = self.model.current_room().map(|r| if r.room.summary.is_empty() { r.room.name.clone() } else { format!("{} | {}", r.room.name, r.room.summary) }).unwrap_or_default();
        let (st, color) = match &self.status {
            Status::Connected if self.model.history_received => ("online".to_owned(), Color::Green),
            Status::Connected | Status::Connecting => ("connecting…".to_owned(), Color::Yellow),
            Status::Retrying(r) => (r.clone(), Color::Yellow),
            Status::Failed(r) => (r.clone(), Color::Red),
        };
        let line = Line::from(vec![
            Span::styled(" KORDUS ", Style::new().fg(Color::Black).bg(Color::Gray).add_modifier(Modifier::BOLD)),
            Span::raw(" "),
            Span::styled(room, Style::new().add_modifier(Modifier::BOLD)),
            Span::raw("  "),
            Span::styled(format!("{} · ", self.model.me.name), Style::new().fg(Color::DarkGray)),
            Span::styled(st, Style::new().fg(color)),
        ]);
        f.render_widget(Paragraph::new(line), area);
    }

    fn rooms(&self, f: &mut Frame, area: Rect) {
        let items: Vec<ListItem> = self
            .model
            .sorted_rooms()
            .iter()
            .map(|r| {
                let sel = self.model.current == Some(r.room.id);
                let mut spans = vec![Span::styled(if sel { "▶ " } else { "  " }, Style::new().fg(Color::Cyan))];
                let mut st = Style::new();
                if sel {
                    st = st.add_modifier(Modifier::BOLD);
                }
                spans.push(Span::styled(r.room.name.clone(), st));
                if r.unread > 0 {
                    spans.push(Span::styled(format!(" ({})", r.unread), Style::new().fg(if r.mentions > 0 { Color::Red } else { Color::Yellow })));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        f.render_widget(List::new(items).block(Block::new().borders(Borders::RIGHT).title(" rooms ")), area);
    }

    fn users(&self, f: &mut Frame, area: Rect) {
        let room = self.model.current.unwrap_or(-2);
        let items: Vec<ListItem> = self
            .model
            .users_in(room)
            .iter()
            .map(|p| {
                let dot = if p.status == Presence::Online { Span::styled("● ", Style::new().fg(Color::Green)) } else { Span::styled("● ", Style::new().fg(Color::Yellow)) };
                let mark = match p.user.role() {
                    Role::Administrator => "@",
                    Role::Moderator => "+",
                    Role::User => "",
                };
                ListItem::new(Line::from(vec![dot, Span::styled(format!("{mark}{}", p.user.display_name()), Style::new().fg(user_color(p.user.color.as_deref())))]))
            })
            .collect();
        let n = items.len();
        f.render_widget(List::new(items).block(Block::new().borders(Borders::LEFT).title(format!(" {n} here "))), area);
    }

    fn messages(&mut self, f: &mut Frame, area: Rect) {
        let (visible, _, more) = self.model.visible();
        let mut lines: Vec<Line> = Vec::new();
        if more {
            lines.push(Line::styled("  (older messages not shown)", Style::new().fg(Color::DarkGray)));
        }
        let unread_at = self.model.unread_index;
        let start = self.model.visible().1;
        for (i, cm) in visible.iter().enumerate() {
            if unread_at == Some(start + i) {
                lines.push(Line::styled("──── unread ────", Style::new().fg(Color::Red)));
            }
            lines.extend(message_lines(cm, self.model.me.id));
        }
        let inner_w = area.width.max(1);
        let para = Paragraph::new(lines).wrap(Wrap { trim: false });
        let total = para.line_count(inner_w) as u16;
        let max_scroll = total.saturating_sub(area.height);
        self.scroll = self.scroll.min(max_scroll);
        let offset = max_scroll - self.scroll;
        f.render_widget(para.scroll((offset, 0)), area);
        if self.scroll > 0 {
            let tag = format!(" ↓ {} more lines (PgDn/Esc) ", self.scroll);
            let w = tag.chars().count() as u16;
            if area.width > w {
                f.render_widget(Paragraph::new(tag).style(Style::new().fg(Color::Black).bg(Color::Yellow)), Rect { x: area.x + area.width - w, y: area.y + area.height - 1, width: w, height: 1 });
            }
        }
    }

    fn input_box(&self, f: &mut Frame, area: Rect) {
        let title = match &self.replying {
            Some((n, q)) => format!(" replying to @{n} \"{q}\" (Esc to cancel) "),
            None if !self.model.can_write_current() => " read only ".into(),
            None => format!(" {} ", self.model.current_room().map(|r| r.room.name.clone()).unwrap_or_default()),
        };
        let count = self.input.len();
        let block = Block::new().borders(Borders::ALL).title(title).title_bottom(Line::from(format!(" {count}/{MESSAGE_MAX} ")).right_aligned());
        let inner_w = area.width.saturating_sub(2) as usize;
        // Keep the cursor in view on long lines.
        let skip = self.cursor.saturating_sub(inner_w.saturating_sub(1));
        let shown: String = self.input.iter().skip(skip).take(inner_w).collect();
        f.render_widget(Paragraph::new(shown).block(block), area);
        f.set_cursor_position((area.x + 1 + (self.cursor - skip) as u16, area.y + 1));
    }
}

pub fn user_color(c: Option<&str>) -> Color {
    let Some(h) = c.and_then(|c| c.strip_prefix('#')) else { return Color::Gray };
    if h.len() != 6 {
        return Color::Gray;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(200);
    Color::Rgb(p(0), p(2), p(4))
}

fn message_lines(cm: &ChatMessage, me: kordus_api::UserId) -> Vec<Line<'static>> {
    let m = &cm.msg;
    let mut out = Vec::new();
    let time = m
        .created
        .and_then(|c| chrono::DateTime::from_timestamp_millis((c * 1000.0) as i64))
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M ").to_string())
        .unwrap_or_else(|| "      ".into());
    let pending = cm.pending.is_some();
    let (base, prefix) = match m.kind {
        MessageType::Error => (Style::new().fg(Color::Red), "-!- "),
        MessageType::Activity => (Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC), "* "),
        MessageType::Motd => (Style::new().fg(Color::Cyan), ""),
        MessageType::Announcement => (Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD), "*** "),
        _ => (Style::new(), ""),
    };
    let base = if pending { base.add_modifier(Modifier::DIM) } else { base };
    let (reply, text) = match split_reply(&m.text).filter(|_| m.kind == MessageType::User) {
        Some((n, q, rest)) => (Some((n.to_owned(), q.to_owned())), rest.to_owned()),
        None => (None, m.text.clone()),
    };
    if let Some((n, q)) = reply {
        out.push(Line::from(vec![
            Span::raw("       ╭ "),
            Span::styled(format!("@{n} "), Style::new().fg(Color::Cyan)),
            Span::styled(q, Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC)),
        ]));
    }
    let mut spans = vec![Span::styled(time, Style::new().fg(Color::DarkGray)), Span::styled(prefix, base)];
    if m.kind == MessageType::User {
        if let Some(u) = &m.user {
            let mark = match u.role() {
                Role::Administrator => "@",
                Role::Moderator => "+",
                Role::User => "",
            };
            spans.push(Span::styled(format!("<{mark}{}> ", u.display_name()), Style::new().fg(user_color(u.color.as_deref())).add_modifier(Modifier::BOLD)));
        }
    }
    let users = m.extra.as_ref().and_then(|e| e.users.as_deref());
    // Multi-line messages: keep the first line next to the name, indent the rest.
    for p in fmt_text(&text, users, me) {
        let mut st = base;
        if p.bold {
            st = st.add_modifier(Modifier::BOLD);
        }
        if p.italic {
            st = st.add_modifier(Modifier::ITALIC);
        }
        if p.underline {
            st = st.add_modifier(Modifier::UNDERLINED);
        }
        if p.mention_me {
            st = st.add_modifier(Modifier::REVERSED);
        } else if p.mention || p.user.is_some() {
            st = st.fg(Color::Cyan);
        }
        let mut first = true;
        for part in p.text.split('\n') {
            if !first {
                out.push(Line::from(std::mem::take(&mut spans)));
                spans.push(Span::raw("      "));
            }
            first = false;
            if !part.is_empty() {
                spans.push(Span::styled(part.to_owned(), st));
            }
        }
    }
    out.push(Line::from(spans));
    out
}

/// Same reply format as the desktop app.
pub fn reply_text(name: &str, quote: &str, text: &str) -> String {
    let mut q: String = quote.chars().map(|c| match c {
        '*' | '_' | '\\' => ' ',
        '"' => '\'',
        c => c,
    }).collect();
    loop {
        let full = format!("*Reply to @{name} \"{q}\"*\n{text}");
        if full.chars().count() <= MESSAGE_MAX {
            return full;
        }
        if q.is_empty() {
            return text.to_owned();
        }
        let n = q.chars().count().saturating_sub(8);
        q = q.chars().take(n).collect::<String>();
        if n > 0 {
            q.push_str("...");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn draws_a_chat_screen() {
        use kordus_api::*;
        let me = Me { id: 325, name: "native_tester".into(), role: Role::User, banned: None };
        let (sock, _rx) = socket::spawn(SocketConfig { url: "ws://127.0.0.1:9/socket.io/?EIO=4&transport=websocket".into(), origin: "http://localhost".into(), cookie: "x=y".into() });
        let mut t = Tui { model: ChatModel::new(me), sock, status: Status::Connected, input: "hello @al".chars().collect(), cursor: 9, scroll: 0, sent: vec![], history_pos: None, note: None, bell: false, want_room: None, serial: 0, replying: None, show_users: true };
        t.model.apply_rooms(
            vec![
                Room { id: 30, name: "hall".into(), summary: "the hall. for chatting!".into(), ordering: 2, minrole: Role::User },
                Room { id: 31, name: "factory floor".into(), summary: String::new(), ordering: 3, minrole: Role::User },
            ],
            Some(30),
        );
        let user = |id, name: &str, role, color: &str| User { id: Some(id), name: Some(name.into()), role: Some(role), color: Some(color.into()), ..Default::default() };
        let a = user(1, "alpha", Role::Administrator, "#e98b49");
        let b = user(2, "bravo", Role::User, "#38fa97");
        let mk = |id: i64, kind, u: Option<User>, text: &str, extra: Option<MessageExtra>| Message { id: Some(id), created: Some(1797527000.0 + id as f64 * 60.0), kind, room: 30, text: text.into(), user: u, extra, resolve: None };
        t.model.apply_history(vec![
            mk(1, MessageType::User, Some(a.clone()), "welcome to the **terminal** client", None),
            mk(2, MessageType::User, Some(b.clone()), "*Reply to @alpha \"welcome to the terminal client\"*\nthis is sick", None),
            mk(3, MessageType::User, Some(a.clone()), "%mention% check *this* out", Some(MessageExtra { users: Some(vec![user(325, "native_tester", Role::User, "#8139fa")]), ..Default::default() })),
            mk(4, MessageType::Activity, Some(b.clone()), "%user% adds a floor to the tower, it is now 44 floors high.", Some(MessageExtra { users: Some(vec![b.clone()]), ..Default::default() })),
            Message { room: 31, ..mk(5, MessageType::User, Some(b.clone()), "elsewhere", None) },
        ]);
        t.model.switch_room(30);
        t.model.rooms.get_mut(&31).unwrap().unread = 2;
        t.model.apply_profiles(vec![
            ProfileUpdate { id: 1, status: Some(Presence::Online), room: Some(30), user: Some(a) },
            ProfileUpdate { id: 2, status: Some(Presence::Away), room: Some(30), user: Some(b) },
        ]);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 16)).unwrap();
        term.draw(|f| t.render(f)).unwrap();
        let buf = term.backend().buffer().clone();
        let mut screen = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                screen.push_str(buf[(x, y)].symbol());
            }
            screen.push('\n');
        }
        println!("{screen}");
        assert!(screen.contains("<@alpha> welcome to the terminal client"));
        assert!(screen.contains("factory floor (2)"));
        assert!(screen.contains("hello @al"));
    }

    #[test]
    fn colors_and_replies() {
        assert_eq!(user_color(Some("#8139fa")), Color::Rgb(0x81, 0x39, 0xfa));
        assert_eq!(user_color(None), Color::Gray);
        let r = reply_text("bob", "hi", "yo");
        assert_eq!(split_reply(&r), Some(("bob", "hi", "yo")));
    }

    #[test]
    fn renders_messages_as_lines() {
        let u = User { id: Some(2), name: Some("bob".into()), color: Some("#ff0000".into()), ..Default::default() };
        let cm = ChatMessage {
            msg: Message { id: Some(1), created: Some(1.0), kind: MessageType::User, room: 1, text: "*Reply to @me \"hey\"*\nline one\nline **two**".into(), user: Some(u), extra: None, resolve: None },
            pending: None,
            local_only: false,
        };
        let lines = message_lines(&cm, 5);
        let text: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect()).collect();
        assert!(text[0].contains("@me") && text[0].contains("hey"));
        assert!(text[1].contains("<bob> line one"));
        assert!(text[2].trim_start().starts_with("line two"));
    }
}
