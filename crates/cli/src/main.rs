//! kordus-cli: a terminal client for scripts and bots.
//!
//! It shares accounts with the desktop app (same database and OS keyring
//! entries), signs in the same way (Steam QR code, shown in the terminal),
//! and speaks the same Socket.IO protocol. Events are printed as JSON lines,
//! and `bot` mode reads JSON commands from stdin, so a bot can be written in
//! any language that can run a process.
//!
//! The session cookie is never printed, logged or written outside the keyring.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use kordus_api::http::KordusHttp;
use kordus_api::socket::{self, Command, Event, SocketConfig};
use kordus_api::{Message, Presence, Room, RoomId, UserId, MESSAGE_MAX};
use kordus_auth::{CredentialStore, KeyringStore, PollStatus, Secret, SteamQrLogin};
use kordus_storage::{AccountRecord, Store};
use serde_json::{json, Value};
use tokio::io::AsyncBufReadExt;

#[derive(Parser)]
#[command(name = "kordus-cli", version, about = "Kordus Client from the terminal, for scripts and bots")]
struct Cli {
    /// Account to use (id or name). Default: the desktop app's active account.
    #[arg(long, global = true)]
    account: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Sign in with the Steam mobile app (QR code in the terminal).
    Login,
    /// List signed-in accounts.
    Accounts,
    /// Make an account the default.
    Use { account: String },
    /// Sign out and forget an account on this device.
    Logout,
    /// List chat rooms.
    Rooms {
        #[arg(long)]
        json: bool,
    },
    /// Send one message and exit.
    Send {
        /// Room name or id.
        #[arg(long, short)]
        room: String,
        /// Message text (joined with spaces).
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Print events (messages, deletes, profiles, rooms) as JSON lines.
    Listen {
        /// Only messages from this room (name or id).
        #[arg(long, short)]
        room: Option<String>,
        /// Also print the message history sent on connect.
        #[arg(long)]
        history: bool,
    },
    /// Bot mode: JSON events on stdout, JSON commands on stdin.
    Bot {
        /// Room to join first (name or id).
        #[arg(long, short)]
        room: Option<String>,
        /// Minimum time between sent messages, in milliseconds.
        #[arg(long, default_value_t = 1500)]
        min_interval: u64,
    },
}

type Res<T> = Result<T, String>;

fn paths() -> (PathBuf, PathBuf) {
    let dirs = directories::ProjectDirs::from("", "", "Kordus Native");
    let data = dirs.map(|d| d.data_local_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("kordus-native-data"));
    let _ = std::fs::create_dir_all(&data);
    (data.join("kordus.sqlite3"), data)
}

fn store() -> Res<Store> {
    Store::open(&paths().0).map_err(|e| format!("could not open the account database: {e}"))
}

fn pick_account(store: &Store, want: Option<&str>) -> Res<AccountRecord> {
    let accounts = store.accounts().map_err(|e| e.to_string())?;
    if accounts.is_empty() {
        return Err("no accounts yet: run `kordus-cli login`".into());
    }
    let found = match want {
        Some(w) => accounts.iter().find(|a| a.id.to_string() == w || a.name.eq_ignore_ascii_case(w)),
        None => {
            let active = store.active_account().ok().flatten();
            accounts.iter().find(|a| Some(a.id) == active).or(accounts.first())
        }
    };
    found.cloned().ok_or_else(|| format!("no account called {}", want.unwrap_or("?")))
}

/// Loads the account's cookie and checks it with the server (saving a rotated cookie).
async fn session(want: Option<&str>) -> Res<(AccountRecord, Secret)> {
    let st = store()?;
    let acc = pick_account(&st, want)?;
    let vault = KeyringStore;
    let cookie = vault.load(acc.id).map_err(|e| format!("no saved session for {} ({e}); run `kordus-cli login`", acc.name))?;
    let mut http = KordusHttp::new(kordus_api::http::client(), cookie.expose().to_owned());
    match http.check_session().await {
        Ok(check) => {
            if let Some(updated) = check.updated_cookie {
                let s = Secret::new(updated);
                let _ = vault.save(acc.id, &s);
                return Ok((acc, s));
            }
            Ok((acc, cookie))
        }
        Err(kordus_api::ApiError::SessionExpired) => {
            let _ = st.set_session_valid(acc.id, false);
            Err(format!("the session for {} has expired; run `kordus-cli login`", acc.name))
        }
        Err(e) => Err(format!("could not reach kordusclient.com: {e}")),
    }
}

fn print_qr(url: &str) {
    let Ok(code) = qrcode::QrCode::new(url.as_bytes()) else {
        println!("{url}");
        return;
    };
    let w = code.width();
    let dark = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w && code[(x as usize, y as usize)] == qrcode::Color::Dark;
    // Two modules per character cell, with a 2-module quiet zone; light on dark terminals.
    let mut out = String::new();
    let mut y = -2;
    while y < w as i32 + 2 {
        for x in -2..w as i32 + 2 {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    println!("{out}");
}

async fn login() -> Res<()> {
    let flow = SteamQrLogin::new();
    let mut qr = flow.begin().await.map_err(|e| format!("Steam did not start a sign-in: {e}"))?;
    println!("Scan this with the Steam mobile app (Steam Guard > scan QR code):\n");
    print_qr(&qr.challenge_url);
    let started = Instant::now();
    let refresh = loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        match flow.poll(&mut qr).await.map_err(|e| e.to_string())? {
            PollStatus::Waiting => {}
            PollStatus::NewChallenge(url) => {
                println!("The code changed, scan this one:\n");
                print_qr(&url);
            }
            PollStatus::Approved { refresh_token, .. } => break refresh_token,
        }
        if started.elapsed() > Duration::from_secs(300) {
            return Err("timed out waiting for the QR code to be approved".into());
        }
    };
    eprintln!("Approved, signing in to Kordus…");
    let l = flow.complete(refresh).await.map_err(|e| format!("sign-in failed: {e}"))?;
    KeyringStore.save(l.me.id, &l.cookie).map_err(|e| format!("could not save the session in the OS keyring: {e}"))?;
    let st = store()?;
    let rec = AccountRecord { id: l.me.id, name: l.me.name.clone(), color: None, pfphash: None, last_used: kordus_storage::now(), session_valid: true };
    st.upsert_account(&rec).map_err(|e| e.to_string())?;
    let _ = st.set_active_account(Some(l.me.id));
    println!("Signed in as {} (#{}).", l.me.name, l.me.id);
    Ok(())
}

/// A live connection that has received the room list.
struct Conn {
    handle: socket::SocketHandle,
    events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    rooms: Vec<Room>,
    me: UserId,
}

async fn connect(want: Option<&str>) -> Res<(Conn, Vec<Event>)> {
    let (acc, cookie) = session(want).await?;
    let (handle, mut events) = socket::spawn(SocketConfig::kordus(cookie.expose().to_owned()));
    drop(cookie);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut early = Vec::new();
    loop {
        let ev = tokio::time::timeout_at(deadline, events.recv()).await.map_err(|_| "timed out connecting".to_string())?;
        match ev {
            Some(Event::Rooms(rooms)) => return Ok((Conn { handle, events, rooms, me: acc.id }, early)),
            Some(Event::Rejected(r)) => return Err(format!("the server refused the connection: {r}")),
            Some(Event::Stopped) | None => return Err("connection closed".into()),
            Some(other) => early.push(other),
        }
    }
}

fn find_room(rooms: &[Room], want: &str) -> Res<RoomId> {
    let w = want.trim_start_matches('#').to_lowercase();
    rooms
        .iter()
        .find(|r| r.id.to_string() == w || r.name.to_lowercase() == w)
        .or_else(|| rooms.iter().find(|r| r.name.to_lowercase().contains(&w)))
        .map(|r| r.id)
        .ok_or_else(|| format!("no room called {want}"))
}

fn event_json(ev: &Event, rooms: &[Room]) -> Option<Value> {
    let room_name = |id: RoomId| rooms.iter().find(|r| r.id == id).map(|r| r.name.clone());
    Some(match ev {
        Event::Connecting { attempt } => json!({"type": "connecting", "attempt": attempt}),
        Event::Connected => json!({"type": "connected"}),
        Event::Disconnected { reason, retry_in } => json!({"type": "disconnected", "reason": reason, "retry_in_ms": retry_in.as_millis() as u64}),
        Event::Rejected(r) => json!({"type": "rejected", "reason": r}),
        Event::Rooms(r) => json!({"type": "rooms", "rooms": r}),
        Event::History(m) => json!({"type": "history", "messages": m}),
        Event::Message(m) => json!({"type": "message", "room_name": room_name(m.room), "message": m}),
        Event::Deleted(ids) => json!({"type": "deleted", "ids": ids}),
        Event::Profiles(p) => json!({"type": "profiles", "profiles": p}),
        Event::Ego(e) => json!({"type": "ego", "ego": e}),
        Event::AccountDeleteResult { .. } => return None,
        Event::Stopped => json!({"type": "stopped"}),
    })
}

fn emit(v: &Value) {
    println!("{v}");
}

fn message_room(ev: &Event) -> Option<RoomId> {
    match ev {
        Event::Message(m) => Some(m.room),
        _ => None,
    }
}

async fn send_once(want: Option<&str>, room: &str, text: String) -> Res<()> {
    if text.chars().count() > MESSAGE_MAX {
        return Err(format!("messages are limited to {MESSAGE_MAX} characters"));
    }
    let (mut c, _) = connect(want).await?;
    let room = find_room(&c.rooms, room)?;
    c.handle.send(Command::RoomChange(room));
    let pending = format!("cli{}", kordus_storage::now());
    c.handle.send(Command::Chat { room, message: text, pending: Some(pending.clone()) });
    // Wait for the server to echo the message back (it resolves our pending id).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let result = loop {
        match tokio::time::timeout_at(deadline, c.events.recv()).await {
            Ok(Some(Event::Message(m))) if m.resolve.as_deref() == Some(pending.as_str()) => break Ok(m),
            Ok(Some(Event::Message(m))) if m.kind == kordus_api::MessageType::Error && m.room == room && m.user.is_none() => {
                break Err(format!("server: {}", m.text));
            }
            Ok(Some(Event::Stopped)) | Ok(None) => break Err("connection closed".into()),
            Ok(Some(_)) => {}
            Err(_) => break Err("no confirmation from the server within 10 s".into()),
        }
    };
    c.handle.send(Command::Shutdown);
    let m: Message = result?;
    emit(&json!({"type": "sent", "message": m}));
    Ok(())
}

async fn listen(want: Option<&str>, room: Option<String>, history: bool) -> Res<()> {
    let (mut c, early) = connect(want).await?;
    let filter = room.map(|r| find_room(&c.rooms, &r)).transpose()?;
    if let Some(r) = filter {
        c.handle.send(Command::RoomChange(r));
    }
    emit(&json!({"type": "ready", "me": c.me, "rooms": c.rooms}));
    for ev in early.iter().filter(|e| history || !matches!(e, Event::History(_))) {
        if let Some(v) = event_json(ev, &c.rooms) {
            emit(&v);
        }
    }
    while let Some(ev) = c.events.recv().await {
        if let Event::Rooms(r) = &ev {
            c.rooms = r.clone();
        }
        if matches!(ev, Event::History(_)) && !history {
            continue;
        }
        if let (Some(f), Some(r)) = (filter, message_room(&ev)) {
            if r != f && r != -1 {
                continue;
            }
        }
        if let Some(v) = event_json(&ev, &c.rooms) {
            emit(&v);
        }
        if matches!(ev, Event::Stopped) {
            break;
        }
    }
    Ok(())
}

/// Commands accepted on stdin in bot mode, one JSON object per line.
/// A line that is not JSON is sent as a message to the current room.
fn bot_help() -> Value {
    json!({"type": "help", "commands": [
        {"op": "send", "text": "hello", "room": "optional name or id"},
        {"op": "join", "room": "hall"},
        {"op": "status", "value": "online | away"},
        {"op": "delete", "id": 123},
        {"op": "profile", "id": 42},
        {"op": "rooms"},
        {"op": "quit"}
    ]})
}

async fn bot(want: Option<&str>, room: Option<String>, min_interval: u64) -> Res<()> {
    let (mut c, _) = connect(want).await?;
    let mut current = match room {
        Some(r) => Some(find_room(&c.rooms, &r)?),
        None => None,
    };
    if let Some(r) = current {
        c.handle.send(Command::RoomChange(r));
    }
    c.handle.send(Command::Status(Presence::Online));
    emit(&json!({"type": "ready", "me": c.me, "room": current, "rooms": c.rooms}));
    emit(&bot_help());
    let mut stdin = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let min_gap = Duration::from_millis(min_interval.max(500));
    let mut last_send = Instant::now() - min_gap;
    let mut stdin_open = true;
    loop {
        tokio::select! {
            ev = c.events.recv() => {
                let Some(ev) = ev else { break };
                if let Event::Rooms(r) = &ev { c.rooms = r.clone(); }
                if matches!(ev, Event::History(_)) { continue; }
                let stop = matches!(ev, Event::Stopped);
                if let Some(v) = event_json(&ev, &c.rooms) { emit(&v); }
                if stop { break; }
            }
            line = stdin.next_line(), if stdin_open => {
                let line = match line {
                    Ok(Some(l)) => l,
                    _ => { stdin_open = false; continue; }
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
                match run_bot_command(&mut c, &mut current, &cmd, &mut last_send, min_gap).await {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(e) => emit(&json!({"type": "error", "error": e})),
                }
            }
        }
    }
    c.handle.send(Command::Shutdown);
    Ok(())
}

/// Returns `Ok(true)` to quit.
async fn run_bot_command(c: &mut Conn, current: &mut Option<RoomId>, cmd: &Value, last_send: &mut Instant, min_gap: Duration) -> Res<bool> {
    let op = cmd.get("op").and_then(Value::as_str).unwrap_or("");
    let room_arg = |c: &Conn| -> Res<Option<RoomId>> {
        match cmd.get("room") {
            Some(Value::Number(n)) => Ok(n.as_i64()),
            Some(Value::String(s)) => find_room(&c.rooms, s).map(Some),
            _ => Ok(None),
        }
    };
    match op {
        "send" => {
            let text = cmd.get("text").and_then(Value::as_str).ok_or("send needs \"text\"")?.to_owned();
            if text.chars().count() > MESSAGE_MAX {
                return Err(format!("messages are limited to {MESSAGE_MAX} characters"));
            }
            let room = room_arg(c)?.or(*current).ok_or("no room: send {\"op\":\"join\",\"room\":\"name\"} first")?;
            if *current != Some(room) {
                c.handle.send(Command::RoomChange(room));
                *current = Some(room);
            }
            // Be a good citizen: space messages out.
            let wait = min_gap.saturating_sub(last_send.elapsed());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            *last_send = Instant::now();
            c.handle.send(Command::Chat { room, message: text, pending: None });
        }
        "join" => {
            let room = room_arg(c)?.ok_or("join needs \"room\"")?;
            c.handle.send(Command::RoomChange(room));
            *current = Some(room);
            emit(&json!({"type": "joined", "room": room}));
        }
        "status" => {
            let p = match cmd.get("value").and_then(Value::as_str) {
                Some("away") => Presence::Away,
                _ => Presence::Online,
            };
            c.handle.send(Command::Status(p));
        }
        "delete" => {
            let id = cmd.get("id").and_then(Value::as_i64).ok_or("delete needs \"id\"")?;
            c.handle.send(Command::Delete(id));
        }
        "profile" => {
            let id = cmd.get("id").and_then(Value::as_i64).ok_or("profile needs \"id\"")?;
            c.handle.send(Command::Profile(id));
        }
        "rooms" => emit(&json!({"type": "rooms", "rooms": c.rooms})),
        "help" => emit(&bot_help()),
        "quit" => return Ok(true),
        other => return Err(format!("unknown op \"{other}\"")),
    }
    Ok(false)
}

async fn run(cli: Cli) -> Res<()> {
    let want = cli.account.as_deref();
    match cli.cmd {
        Cmd::Login => login().await,
        Cmd::Accounts => {
            let st = store()?;
            let active = st.active_account().ok().flatten();
            for a in st.accounts().map_err(|e| e.to_string())? {
                println!("{}{}\t#{}\t{}", if Some(a.id) == active { "* " } else { "  " }, a.name, a.id, if a.session_valid { "signed in" } else { "expired" });
            }
            Ok(())
        }
        Cmd::Use { account } => {
            let st = store()?;
            let a = pick_account(&st, Some(&account))?;
            st.set_active_account(Some(a.id)).map_err(|e| e.to_string())?;
            println!("Using {} (#{}).", a.name, a.id);
            Ok(())
        }
        Cmd::Logout => {
            let st = store()?;
            let a = pick_account(&st, want)?;
            if let Ok(cookie) = KeyringStore.load(a.id) {
                let http = KordusHttp::new(kordus_api::http::client(), cookie.expose().to_owned());
                let _ = http.logout().await;
            }
            let _ = KeyringStore.delete(a.id);
            st.remove_account(a.id).map_err(|e| e.to_string())?;
            if st.active_account().ok().flatten() == Some(a.id) {
                let _ = st.set_active_account(None);
            }
            println!("Signed out {}.", a.name);
            Ok(())
        }
        Cmd::Rooms { json } => {
            let (c, _) = connect(want).await?;
            c.handle.send(Command::Shutdown);
            if json {
                emit(&json!(c.rooms));
            } else {
                let mut rooms = c.rooms.clone();
                rooms.sort_by_key(|r| r.ordering);
                for r in rooms {
                    println!("{}\t{}\t{}", r.id, r.name, r.summary);
                }
            }
            Ok(())
        }
        Cmd::Send { room, text } => send_once(want, &room, text.join(" ")).await,
        Cmd::Listen { room, history } => listen(want, room, history).await,
        Cmd::Bot { room, min_interval } => bot(want, room, min_interval).await,
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("KORDUS_LOG").unwrap_or_else(|_| "warn".into()))
        .init();
    if let Err(e) = run(Cli::parse()).await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: RoomId, name: &str) -> Room {
        Room { id, name: name.into(), summary: String::new(), ordering: 0, minrole: kordus_api::Role::User }
    }

    #[test]
    fn finds_rooms_by_name_or_id() {
        let rooms = vec![room(30, "hall"), room(31, "factory floor")];
        assert_eq!(find_room(&rooms, "hall").unwrap(), 30);
        assert_eq!(find_room(&rooms, "#Hall").unwrap(), 30);
        assert_eq!(find_room(&rooms, "31").unwrap(), 31);
        assert_eq!(find_room(&rooms, "factory").unwrap(), 31);
        assert!(find_room(&rooms, "nope").is_err());
    }

    #[test]
    fn events_become_json_lines() {
        let rooms = vec![room(30, "hall")];
        let m = Message { id: Some(1), created: Some(1.0), kind: kordus_api::MessageType::User, room: 30, text: "hi".into(), user: None, extra: None, resolve: None };
        let v = event_json(&Event::Message(m), &rooms).unwrap();
        assert_eq!(v["type"], "message");
        assert_eq!(v["room_name"], "hall");
        assert_eq!(v["message"]["text"], "hi");
    }
}
