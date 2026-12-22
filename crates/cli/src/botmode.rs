//! `kordus-cli bot`: a JSON-lines bridge for bots written in any language.
//!
//! Events go out one JSON object per line, commands come in the same way.
//! By default that is this process's stdout/stdin; with `--exec "python bot.py"`
//! the bot runs as a child process and talks over its own stdin/stdout, so
//! no shell pipes are needed.
//!
//! The bridge does the fiddly parts so a bot doesn't have to: it expands
//! `%user%`/`%mention%` placeholders, splits off reply quotes, parses prefix
//! commands, spaces messages out, and confirms each send.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use kordus_api::socket::{Command, Event, ProfileField};
use kordus_api::{Message, MessageId, MessageType, Presence, RoomId, UserId, MESSAGE_MAX, NAME_MAX};
use kordus_core::format::{plain_text, reply_text, split_reply};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::common::*;

pub struct Options {
    pub room: Option<String>,
    pub prefix: Option<String>,
    pub rooms: Vec<String>,
    pub include_self: bool,
    pub raw: bool,
    pub exec: Option<String>,
    pub min_interval: u64,
}

/// What a bot can send, as shown by `{"op":"help"}`.
pub fn help() -> Value {
    json!({"type": "help", "commands": [
        {"op": "send", "text": "hello", "room": "optional: name or id", "ref": "optional: echoed back in sent/error"},
        {"op": "reply", "to": 12345, "text": "quotes message 12345, like the reply button"},
        {"op": "join", "room": "hall"},
        {"op": "users", "room": "optional: name or id"},
        {"op": "rooms"},
        {"op": "status", "value": "online | away"},
        {"op": "rename", "name": "new name (16 characters max)"},
        {"op": "bio", "text": "new bio"},
        {"op": "profile", "id": 42},
        {"op": "delete", "id": 12345},
        {"op": "quit"}
    ], "note": "A line that is not JSON is sent as a message to the current room."})
}

struct Cached {
    room: RoomId,
    author: String,
    text: String,
}

struct Person {
    name: String,
    room: Option<RoomId>,
    status: Option<Presence>,
}

struct Out {
    room: RoomId,
    text: String,
    pending: String,
}

struct Bridge {
    me: UserId,
    me_name: String,
    prefix: Option<String>,
    only_rooms: Vec<RoomId>,
    include_self: bool,
    raw: bool,
    cache: HashMap<MessageId, Cached>,
    order: VecDeque<MessageId>,
    people: HashMap<UserId, Person>,
    pending: HashMap<String, Option<Value>>,
    outbox: VecDeque<Out>,
    serial: u64,
}

const CACHE: usize = 1000;

fn kind_name(k: &MessageType) -> &'static str {
    match k {
        MessageType::User => "user",
        MessageType::Error => "error",
        MessageType::Announcement => "announcement",
        MessageType::Activity => "activity",
        MessageType::Motd => "motd",
        MessageType::Unknown(_) => "other",
    }
}

fn presence_name(p: Option<Presence>) -> &'static str {
    match p {
        Some(Presence::Online) => "online",
        Some(Presence::Away) => "away",
        _ => "offline",
    }
}

impl Bridge {
    fn remember(&mut self, m: &Message, author: &str, text: &str) {
        let Some(id) = m.id else { return };
        if self.cache.insert(id, Cached { room: m.room, author: author.to_owned(), text: text.to_owned() }).is_none() {
            self.order.push_back(id);
            if self.order.len() > CACHE {
                if let Some(old) = self.order.pop_front() {
                    self.cache.remove(&old);
                }
            }
        }
    }

    /// A message as a `chat` event, plus a `command` event when it starts
    /// with the prefix. Returns nothing for messages the bot asked not to see.
    fn chat(&mut self, m: &Message, rooms: &[kordus_api::Room]) -> Vec<Value> {
        let (text, mentions) = plain_text(m);
        let author = m.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
        self.remember(m, &author, &text);
        let mine = m.user.as_ref().and_then(|u| u.id) == Some(self.me);
        if mine && !self.include_self {
            return Vec::new();
        }
        if !self.only_rooms.is_empty() && !self.only_rooms.contains(&m.room) && m.room != -1 {
            return Vec::new();
        }
        let (reply, body) = match split_reply(&text) {
            Some((name, quote, rest)) => (json!({"name": name, "quote": quote}), rest.to_owned()),
            None => (Value::Null, text.clone()),
        };
        let me_lower = format!("@{}", self.me_name.to_lowercase());
        let mentions_me = mentions.iter().any(|(id, _)| *id == self.me) || body.to_lowercase().contains(&me_lower);
        let room_name = rooms.iter().find(|r| r.id == m.room).map(|r| r.name.clone());
        let mut v = json!({
            "type": "chat",
            "kind": kind_name(&m.kind),
            "id": m.id,
            "room": m.room,
            "room_name": room_name,
            "author": m.user.as_ref().map(|u| json!({"id": u.id, "name": u.display_name(), "role": format!("{:?}", u.role()).to_lowercase(), "color": u.color})),
            "text": body,
            "reply": reply,
            "mentions": mentions.iter().map(|(id, n)| json!({"id": id, "name": n})).collect::<Vec<_>>(),
            "mentions_me": mentions_me,
            "mine": mine,
            "time": m.created,
        });
        if self.raw {
            v["raw"] = json!(m);
        }
        let mut out = vec![v.clone()];
        if let (Some(p), MessageType::User, false) = (&self.prefix, &m.kind, mine) {
            if let Some(after) = body.trim_start().strip_prefix(p.as_str()) {
                let mut words = after.split_whitespace();
                if let Some(name) = words.next() {
                    let rest = after.trim_start()[name.len()..].trim().to_owned();
                    v["type"] = json!("command");
                    v["name"] = json!(name.to_lowercase());
                    v["args"] = json!(words.collect::<Vec<_>>());
                    v["rest"] = json!(rest);
                    out.push(v);
                }
            }
        }
        out
    }

    fn queue(&mut self, room: RoomId, text: String, reference: Option<Value>) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("empty message".into());
        }
        if text.chars().count() > MESSAGE_MAX {
            return Err(format!("messages are limited to {MESSAGE_MAX} characters"));
        }
        self.serial += 1;
        let pending = format!("bot{}-{}", std::process::id(), self.serial);
        self.pending.insert(pending.clone(), reference);
        self.outbox.push_back(Out { room, text, pending });
        Ok(())
    }
}

/// Lines in and out: stdin/stdout, or a child process.
async fn wire(exec: Option<&str>) -> Res<(mpsc::UnboundedSender<String>, mpsc::UnboundedReceiver<String>, Option<tokio::process::Child>)> {
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<String>();
    let mut child = None;
    match exec {
        None => {
            tokio::spawn(async move {
                let mut w = tokio::io::stdout();
                while let Some(l) = out_rx.recv().await {
                    if w.write_all(format!("{l}\n").as_bytes()).await.is_err() || w.flush().await.is_err() {
                        break;
                    }
                }
            });
            tokio::spawn(async move {
                let mut r = tokio::io::BufReader::new(tokio::io::stdin()).lines();
                while let Ok(Some(l)) = r.next_line().await {
                    if in_tx.send(l).is_err() {
                        break;
                    }
                }
            });
        }
        Some(cmd) => {
            let mut c = if cfg!(windows) {
                let mut c = tokio::process::Command::new("cmd");
                c.args(["/C", cmd]);
                c
            } else {
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", cmd]);
                c
            };
            let mut ch = c
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::inherit())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("could not start {cmd}: {e}"))?;
            let mut w = ch.stdin.take().ok_or("no stdin for the bot")?;
            let r = ch.stdout.take().ok_or("no stdout from the bot")?;
            tokio::spawn(async move {
                while let Some(l) = out_rx.recv().await {
                    if w.write_all(format!("{l}\n").as_bytes()).await.is_err() || w.flush().await.is_err() {
                        break;
                    }
                }
            });
            tokio::spawn(async move {
                let mut r = tokio::io::BufReader::new(r).lines();
                while let Ok(Some(l)) = r.next_line().await {
                    if in_tx.send(l).is_err() {
                        break;
                    }
                }
            });
            child = Some(ch);
        }
    }
    Ok((out_tx, in_rx, child))
}

pub async fn run(want: Option<&str>, opts: Options) -> Res<()> {
    let (acc, _, _) = session_me(want).await?;
    let (mut c, early) = connect(Some(&acc.id.to_string())).await?;
    let mut current = opts.room.as_deref().map(|r| find_room(&c.rooms, r)).transpose()?;
    let only_rooms = opts.rooms.iter().map(|r| find_room(&c.rooms, r)).collect::<Res<Vec<_>>>()?;
    if let Some(r) = current {
        c.handle.send(Command::RoomChange(r));
    }
    c.handle.send(Command::Status(Presence::Online));

    let (out, mut lines, mut child) = wire(opts.exec.as_deref()).await?;
    let emit = |v: &Value| {
        let _ = out.send(v.to_string());
    };
    let mut b = Bridge {
        me: c.me,
        me_name: acc.name.clone(),
        prefix: opts.prefix.filter(|p| !p.is_empty()),
        only_rooms,
        include_self: opts.include_self,
        raw: opts.raw,
        cache: HashMap::new(),
        order: VecDeque::new(),
        people: HashMap::new(),
        pending: HashMap::new(),
        outbox: VecDeque::new(),
        serial: 0,
    };
    // Earlier messages fill the reply cache, but are not reported as new.
    for ev in &early {
        if let Event::History(ms) = ev {
            for m in ms {
                let (t, _) = plain_text(m);
                let a = m.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
                b.remember(m, &a, &t);
            }
        }
    }
    emit(&json!({"type": "ready", "me": {"id": c.me, "name": acc.name}, "room": current, "rooms": c.rooms, "prefix": b.prefix}));

    let min_gap = Duration::from_millis(opts.min_interval.max(500));
    let mut last_send = Instant::now() - min_gap;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut input_open = true;
    loop {
        tokio::select! {
            ev = c.events.recv() => {
                let Some(ev) = ev else { break };
                match &ev {
                    Event::Rooms(r) => {
                        c.rooms = r.clone();
                        emit(&json!({"type": "rooms", "rooms": c.rooms}));
                    }
                    Event::History(ms) => {
                        for m in ms {
                            let (t, _) = plain_text(m);
                            let a = m.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
                            b.remember(m, &a, &t);
                        }
                    }
                    Event::Message(m) => {
                        if let Some(p) = m.resolve.as_ref().and_then(|p| b.pending.remove(p).map(|r| (p, r))) {
                            emit(&json!({"type": "sent", "ref": p.1, "id": m.id, "room": m.room}));
                        }
                        for v in b.chat(m, &c.rooms) {
                            emit(&v);
                        }
                    }
                    Event::Deleted(ids) => emit(&json!({"type": "deleted", "ids": ids})),
                    Event::Profiles(ps) => {
                        for p in ps {
                            let e = b.people.entry(p.id).or_insert(Person { name: String::new(), room: None, status: None });
                            if let Some(u) = &p.user {
                                e.name = u.display_name().to_owned();
                            }
                            if p.status.is_some() {
                                e.status = p.status;
                            }
                            if p.room.is_some() {
                                e.room = p.room;
                            }
                        }
                        emit(&json!({"type": "profiles", "profiles": ps}));
                    }
                    Event::Connected => emit(&json!({"type": "connected"})),
                    Event::Disconnected { reason, retry_in } => {
                        emit(&json!({"type": "disconnected", "reason": reason, "retry_in_ms": retry_in.as_millis() as u64}))
                    }
                    Event::Rejected(r) => emit(&json!({"type": "rejected", "reason": r})),
                    Event::Stopped => {
                        emit(&json!({"type": "stopped"}));
                        break;
                    }
                    _ => {}
                }
            }
            line = lines.recv(), if input_open => {
                let Some(line) = line else {
                    input_open = false;
                    // The bot closed its output (or exited): finish sending, then stop.
                    if b.outbox.is_empty() { break } else { continue }
                };
                let line = line.trim();
                if line.is_empty() { continue; }
                let cmd: Value = if line.starts_with('{') {
                    match serde_json::from_str(line) {
                        Ok(v) => v,
                        Err(e) => { emit(&json!({"type": "error", "error": format!("bad JSON: {e}")})); continue; }
                    }
                } else {
                    json!({"op": "send", "text": line})
                };
                let reference = cmd.get("ref").cloned();
                match command(&mut c, &mut b, &mut current, &cmd, &emit) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(e) => emit(&json!({"type": "error", "ref": reference, "error": e})),
                }
            }
            _ = tick.tick() => {
                if last_send.elapsed() >= min_gap {
                    if let Some(o) = b.outbox.pop_front() {
                        if current != Some(o.room) {
                            c.handle.send(Command::RoomChange(o.room));
                            current = Some(o.room);
                        }
                        c.handle.send(Command::Chat { room: o.room, message: o.text, pending: Some(o.pending) });
                        last_send = Instant::now();
                    }
                }
                if !input_open && b.outbox.is_empty() {
                    break;
                }
            }
        }
    }
    c.handle.send(Command::Shutdown);
    if let Some(ch) = child.as_mut() {
        let _ = tokio::time::timeout(Duration::from_secs(2), ch.wait()).await;
    }
    Ok(())
}

/// Runs one command. `Ok(true)` means quit.
fn command(c: &mut Conn, b: &mut Bridge, current: &mut Option<RoomId>, cmd: &Value, emit: &dyn Fn(&Value)) -> Res<bool> {
    let op = cmd.get("op").and_then(Value::as_str).unwrap_or("");
    let reference = cmd.get("ref").cloned();
    let room_arg = |c: &Conn| -> Res<Option<RoomId>> {
        match cmd.get("room") {
            Some(Value::Number(n)) => Ok(n.as_i64()),
            Some(Value::String(s)) => find_room(&c.rooms, s).map(Some),
            _ => Ok(None),
        }
    };
    let text = || cmd.get("text").and_then(Value::as_str).map(str::to_owned);
    match op {
        "send" => {
            let t = text().ok_or("send needs \"text\"")?;
            let room = room_arg(c)?.or(*current).ok_or("no room yet: send {\"op\":\"join\",\"room\":\"name\"} first, or start with --room")?;
            b.queue(room, t, reference)?;
        }
        "reply" => {
            let to = cmd.get("to").and_then(Value::as_i64).ok_or("reply needs \"to\" (a message id)")?;
            let t = text().ok_or("reply needs \"text\"")?;
            let m = b.cache.get(&to).ok_or("that message is not in the recent history")?;
            let (room, full) = (m.room, reply_text(&m.author, &m.text.replace('\n', " "), &t));
            b.queue(room, full, reference)?;
        }
        "join" => {
            let room = room_arg(c)?.ok_or("join needs \"room\"")?;
            c.handle.send(Command::RoomChange(room));
            *current = Some(room);
            emit(&json!({"type": "joined", "room": room, "ref": reference}));
        }
        "users" => {
            let room = room_arg(c)?.or(*current);
            let mut list: Vec<Value> = b
                .people
                .iter()
                .filter(|(_, p)| p.status.is_some_and(|s| s != Presence::Offline) && (room.is_none() || p.room == room))
                .map(|(id, p)| json!({"id": id, "name": p.name, "status": presence_name(p.status), "room": p.room}))
                .collect();
            list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            emit(&json!({"type": "users", "room": room, "users": list, "ref": reference}));
        }
        "rooms" => emit(&json!({"type": "rooms", "rooms": c.rooms, "ref": reference})),
        "status" => {
            let p = match cmd.get("value").and_then(Value::as_str) {
                Some("away") => Presence::Away,
                _ => Presence::Online,
            };
            c.handle.send(Command::Status(p));
        }
        "rename" => {
            let name = cmd.get("name").and_then(Value::as_str).ok_or("rename needs \"name\"")?.trim().to_owned();
            if name.is_empty() || name.chars().count() > NAME_MAX {
                return Err(format!("names are 1 to {NAME_MAX} characters"));
            }
            c.handle.send(Command::Update(ProfileField::Name, name.clone()));
            b.me_name = name;
        }
        "bio" => {
            let t = text().ok_or("bio needs \"text\"")?;
            c.handle.send(Command::Update(ProfileField::Bio, t));
        }
        "profile" => {
            let id = cmd.get("id").and_then(Value::as_i64).ok_or("profile needs \"id\"")?;
            c.handle.send(Command::Profile(id));
        }
        "delete" => {
            let id = cmd.get("id").and_then(Value::as_i64).ok_or("delete needs \"id\"")?;
            c.handle.send(Command::Delete(id));
        }
        "help" => emit(&help()),
        "quit" => return Ok(true),
        other => return Err(format!("unknown op \"{other}\" (try {{\"op\":\"help\"}})")),
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kordus_api::{MessageExtra, Role, Room, User};

    fn bridge(prefix: Option<&str>) -> Bridge {
        Bridge {
            me: 9,
            me_name: "johnbot".into(),
            prefix: prefix.map(Into::into),
            only_rooms: vec![],
            include_self: false,
            raw: false,
            cache: HashMap::new(),
            order: VecDeque::new(),
            people: HashMap::new(),
            pending: HashMap::new(),
            outbox: VecDeque::new(),
            serial: 0,
        }
    }

    fn msg(id: i64, from: (i64, &str), text: &str, users: Vec<User>) -> Message {
        Message {
            id: Some(id),
            created: Some(1.0),
            kind: MessageType::User,
            room: 30,
            text: text.into(),
            user: Some(User { id: Some(from.0), name: Some(from.1.into()), role: Some(Role::User), ..Default::default() }),
            extra: if users.is_empty() { None } else { Some(MessageExtra { users: Some(users), ..Default::default() }) },
            resolve: None,
        }
    }

    #[test]
    fn chat_and_prefix_commands() {
        let rooms = vec![Room { id: 30, name: "robots".into(), summary: String::new(), ordering: 0, minrole: Role::User }];
        let mut b = bridge(Some("!"));
        let me = User { id: Some(9), name: Some("johnbot".into()), ..Default::default() };
        let out = b.chat(&msg(1, (2, "alice"), "!roll  2d6 fast %mention%", vec![me]), &rooms);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["type"], "chat");
        assert_eq!(out[0]["room_name"], "robots");
        assert_eq!(out[0]["text"], "!roll  2d6 fast @johnbot");
        assert_eq!(out[0]["mentions_me"], true);
        assert_eq!(out[1]["type"], "command");
        assert_eq!(out[1]["name"], "roll");
        assert_eq!(out[1]["args"], json!(["2d6", "fast", "@johnbot"]));
        assert_eq!(out[1]["rest"], "2d6 fast @johnbot");
        // Own messages are skipped by default.
        assert!(b.chat(&msg(2, (9, "johnbot"), "!roll", vec![]), &rooms).is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exec_talks_to_the_child() {
        // `cat` echoes what the bridge writes, so it comes back as input.
        let (out, mut lines, _child) = wire(Some("cat")).await.unwrap();
        out.send(r#"{"type":"ready"}"#.into()).unwrap();
        let back = tokio::time::timeout(Duration::from_secs(5), lines.recv()).await.unwrap().unwrap();
        assert_eq!(back, r#"{"type":"ready"}"#);
    }

    #[test]
    fn replies_are_split_and_quotable() {
        let mut b = bridge(None);
        let out = b.chat(&msg(5, (2, "alice"), "*Reply to @bob \"hi there\"*\nhello back", vec![]), &[]);
        assert_eq!(out[0]["reply"]["name"], "bob");
        assert_eq!(out[0]["reply"]["quote"], "hi there");
        assert_eq!(out[0]["text"], "hello back");
        let cached = b.cache.get(&5).unwrap();
        assert_eq!(cached.author, "alice");
        b.queue(30, reply_text(&cached.author.clone(), "x", "ok"), Some(json!("r1"))).unwrap();
        assert!(b.outbox[0].text.starts_with("*Reply to @alice"));
        assert!(b.queue(30, "x".repeat(MESSAGE_MAX + 1), None).is_err());
    }
}
