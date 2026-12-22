//! kordus: Kordus in the terminal. With no subcommand it opens the chat
//! client; the subcommands are for scripts and bots.
//!
//! It shares accounts with the desktop app (same database and OS keyring
//! entries), signs in the same way (Steam QR code, shown in the terminal),
//! and speaks the same Socket.IO protocol. Events are printed as JSON lines,
//! and `bot` mode reads JSON commands from stdin, so a bot can be written in
//! any language that can run a process.
//!
//! The session cookie is never printed, logged or written outside the keyring.

use std::time::Duration;

mod botmode;
mod common;
mod tui;
use common::*;

use clap::{Parser, Subcommand};
use kordus_api::http::KordusHttp;
use kordus_api::socket::{Command, Event};
use kordus_api::{Message, Room, RoomId, MESSAGE_MAX};
use kordus_auth::{CredentialStore, KeyringStore};
use serde_json::{json, Value};

#[derive(Parser)]
#[command(name = "kordus", version, about = "Kordus Client in the terminal. Run without a subcommand to chat; subcommands are for scripts and bots")]
struct Cli {
    /// Account to use (id or name). Default: the desktop app's active account.
    #[arg(long, global = true)]
    account: Option<String>,
    /// Kordus server (default: kordusclient.com, or the one chosen in the desktop app).
    #[arg(long, global = true)]
    server: Option<String>,
    /// Chat client: room to open first.
    #[arg(long, short)]
    room: Option<String>,
    /// Chat client: no terminal bell when someone pings you.
    #[arg(long)]
    no_bell: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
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
    /// Bot mode: chat events as JSON lines out, commands as JSON lines in.
    Bot {
        /// Room to join first (name or id).
        #[arg(long, short)]
        room: Option<String>,
        /// Command prefix, like "!" or "kb!": matching messages also arrive as "command" events.
        #[arg(long, short)]
        prefix: Option<String>,
        /// Only report messages from these rooms (comma-separated names or ids).
        #[arg(long, value_delimiter = ',')]
        rooms: Vec<String>,
        /// Run this program as the bot and talk to it over its stdin/stdout.
        #[arg(long, short)]
        exec: Option<String>,
        /// Also report the bot's own messages.
        #[arg(long)]
        include_self: bool,
        /// Add the server's raw message object to each chat event.
        #[arg(long)]
        raw: bool,
        /// Minimum time between sent messages, in milliseconds (at least 500).
        #[arg(long, default_value_t = 1500)]
        min_interval: u64,
    },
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

async fn run(cli: Cli) -> Res<()> {
    choose_server(cli.server.as_deref())?;
    let want = cli.account.as_deref();
    let Some(cmd) = cli.cmd else {
        return tui::run(want, tui::Options { bell: !cli.no_bell, room: cli.room }).await;
    };
    match cmd {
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
        Cmd::Bot { room, prefix, rooms, exec, include_self, raw, min_interval } => {
            botmode::run(want, botmode::Options { room, prefix, rooms, include_self, raw, exec, min_interval }).await
        }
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
