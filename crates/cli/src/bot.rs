//! John Kordus (formerly KordusBot): mini-games for Kordus chat, prefix `kb!`.
//!
//! Run it in a terminal. The first time (or when the session expires) it shows
//! a Steam QR code: scan it with the Steam app signed in to the account that
//! should be the bot. The session is kept in the OS keyring like the desktop
//! app's; the bot's account is not made the app's default account.

mod common;
mod games;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::Parser;
use common::*;
use games::{Ctx, Games, Saved};
use kordus_api::socket::{Command, Event};
use kordus_api::{Message, MessageType, Presence, Role, RoomId, UserId, MESSAGE_MAX};
use serde::{Deserialize, Serialize};

#[derive(Parser)]
#[command(name = "kordusbot", version, about = "John Kordus: mini-games for Kordus chat (prefix kb!)")]
struct Args {
    /// Only play in these rooms (names or ids, comma separated). Commands anywhere else get a short "not here" answer.
    #[arg(long, value_delimiter = ',', default_value = "robots")]
    rooms: Vec<String>,
    /// Room the bot sits in while idle.
    #[arg(long, default_value = "robots")]
    home: String,
    /// Display name the bot account is given on start (empty: leave it).
    #[arg(long, default_value = "John Kordus")]
    name: String,
    /// Forget the bot's account and scan a new QR code.
    #[arg(long)]
    relogin: bool,
    /// Minimum time between the bot's messages, in milliseconds (at least 1000).
    #[arg(long, default_value_t = 1500)]
    min_interval: u64,
    /// Kordus server (default: kordusclient.com, or the one chosen in the desktop app).
    #[arg(long)]
    server: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct BotConfig {
    account: Option<UserId>,
}

fn config_path() -> PathBuf {
    paths().1.join("kordusbot.json")
}

fn data_path() -> PathBuf {
    paths().1.join("kordusbot-games.json")
}

fn load<T: for<'de> Deserialize<'de> + Default>(p: &PathBuf) -> T {
    std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save<T: Serialize>(p: &PathBuf, v: &T) {
    let tmp = p.with_extension("tmp");
    if let Ok(s) = serde_json::to_string_pretty(v) {
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, p);
        }
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Replaces `%user%` / `%mention%` with names and returns the pinged users.
fn expand(m: &Message) -> (String, Vec<(UserId, String)>) {
    let users = m.extra.as_ref().and_then(|e| e.users.clone()).unwrap_or_default();
    let mut q = users.into_iter();
    let mut out = String::new();
    let mut mentions = Vec::new();
    let mut rest = m.text.as_str();
    loop {
        let u = rest.find("%user%").map(|i| (i, 6, false));
        let mm = rest.find("%mention%").map(|i| (i, 9, true));
        let next = match (u, mm) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (a, b) => a.or(b),
        };
        let Some((i, len, is_mention)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..i]);
        match q.next() {
            Some(user) => {
                let name = user.name.clone().unwrap_or_default();
                if is_mention {
                    out.push('@');
                    if let Some(id) = user.id {
                        mentions.push((id, name.clone()));
                    }
                }
                out.push_str(&name);
            }
            None => out.push_str(&rest[i..i + len]),
        }
        rest = &rest[i + len..];
    }
    (out, mentions)
}

fn clip(s: String) -> String {
    if s.chars().count() <= MESSAGE_MAX {
        s
    } else {
        let mut t: String = s.chars().take(MESSAGE_MAX - 1).collect();
        t.push('…');
        t
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_env("KORDUS_LOG").unwrap_or_else(|_| "warn".into())).with_writer(std::io::stderr).init();
    let args = Args::parse();
    if let Err(e) = choose_server(args.server.as_deref()) {
        eprintln!("{e}");
        return;
    }
    println!("John Kordus {} · prefix kb! · {}", env!("CARGO_PKG_VERSION"), kordus_api::server().host);
    loop {
        match run(&args).await {
            Ok(()) => break,
            Err(e) => {
                eprintln!("{e}");
                eprintln!("Trying again in 30 seconds (Ctrl+C to quit)…");
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }
    }
}

async fn ensure_account(args: &Args) -> Result<UserId, String> {
    let mut cfg: BotConfig = load(&config_path());
    if args.relogin {
        cfg.account = None;
    }
    if let Some(id) = cfg.account {
        match session(Some(&id.to_string())).await {
            Ok(_) => return Ok(id),
            Err(e) if e.contains("expired") || e.contains("no saved session") || e.contains("no account") => {
                println!("{e}");
            }
            Err(e) => return Err(e),
        }
    }
    println!("\nSign in the bot: open the Steam app on your phone, signed in to the bot's Steam account,");
    println!("go to Steam Guard and scan this QR code.\n");
    let (id, name) = login_as(false).await?;
    cfg.account = Some(id);
    save(&config_path(), &cfg);
    println!("The bot will play as {name}. (kordusbot --relogin to change it.)");
    Ok(id)
}

async fn run(args: &Args) -> Result<(), String> {
    let account = ensure_account(args).await?;
    let (mut c, _early) = connect(Some(&account.to_string())).await?;
    let allowed: Option<Vec<RoomId>> = if args.rooms.is_empty() { None } else { Some(args.rooms.iter().map(|r| find_room(&c.rooms, r)).collect::<Result<_, _>>()?) };
    let home = find_room(&c.rooms, &args.home).ok().or_else(|| allowed.as_ref().and_then(|a| a.first().copied())).or_else(|| c.rooms.iter().find(|r| r.minrole == Role::User).map(|r| r.id));
    let wanted = args.name.trim();
    if !wanted.is_empty() {
        let current_name = store().ok().and_then(|st| pick_account(&st, Some(&account.to_string())).ok()).map(|a| a.name).unwrap_or_default();
        if current_name != wanted {
            if wanted.chars().count() > kordus_api::NAME_MAX {
                return Err(format!("--name is limited to {} characters", kordus_api::NAME_MAX));
            }
            println!("Renaming the bot account from {current_name} to {wanted}.");
            c.handle.send(Command::Update(kordus_api::socket::ProfileField::Name, wanted.to_owned()));
            if let Ok(st) = store() {
                if let Ok(mut rec) = pick_account(&st, Some(&account.to_string())) {
                    rec.name = wanted.to_owned();
                    let _ = st.upsert_account(&rec);
                }
            }
        }
    }
    let mut current = home;
    if let Some(h) = home {
        c.handle.send(Command::RoomChange(h));
    }
    c.handle.send(Command::Status(Presence::Online));
    let home_name = home.map(|h| room_name(&c, h)).unwrap_or_else(|| args.home.clone());
    let names: Vec<String> = c.rooms.iter().filter(|r| allowed.as_ref().is_none_or(|a| a.contains(&r.id))).map(|r| r.name.clone()).collect();
    println!("Connected. Playing in: {}. Ctrl+C to stop.", names.join(", "));

    let started = now();
    let seed = (started * 1000.0) as u64 ^ (account as u64).rotate_left(17);
    let mut games = Games::new(load::<Saved>(&data_path()), seed);
    // (room, text, key for a line that may be deleted later)
    let mut outbox: std::collections::VecDeque<(RoomId, String, Option<String>)> = Default::default();
    let mut sent_keys: std::collections::HashMap<String, kordus_api::MessageId> = Default::default();
    let mut pending_keys: std::collections::HashMap<String, String> = Default::default();
    let mut delete_later: std::collections::HashSet<String> = Default::default();
    let mut warned: std::collections::HashMap<RoomId, Instant> = Default::default();
    let mut serial: u64 = 0;
    let gap = Duration::from_millis(args.min_interval.max(1000));
    let mut last_send = Instant::now() - gap;
    let mut last_save = Instant::now();
    let mut cooldown: std::collections::HashMap<UserId, Instant> = Default::default();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    let result = loop {
        tokio::select! {
            _ = &mut ctrl_c => break Ok(()),
            ev = c.events.recv() => {
                let Some(ev) = ev else { break Err("connection closed".to_string()) };
                match ev {
                    Event::Rooms(r) => c.rooms = r,
                    Event::Message(m) => {
                        // Our own keyed lines come back with their id.
                        if let (Some(p), Some(id)) = (m.resolve.as_deref(), m.id) {
                            if let Some(key) = pending_keys.remove(p) {
                                if delete_later.remove(&key) {
                                    c.handle.send(Command::Delete(id));
                                } else {
                                    sent_keys.insert(key, id);
                                }
                            }
                        }
                        let Some(u) = m.user.as_ref() else { continue };
                        let (Some(uid), Some(name)) = (u.id, u.name.clone()) else { continue };
                        if m.kind != MessageType::User || uid == c.me || m.created.is_some_and(|t| t < started - 5.0) {
                            continue;
                        }
                        let (text, mentions) = expand(&m);
                        let is_cmd = text.trim_start().get(..3).is_some_and(|p| p.eq_ignore_ascii_case(games::PREFIX));
                        if allowed.as_ref().is_some_and(|a| !a.contains(&m.room)) {
                            // Once per room every 20 s, so the warning can't be used to spam.
                            if is_cmd && warned.get(&m.room).is_none_or(|t| t.elapsed() > Duration::from_secs(20)) && outbox.len() < 12 {
                                warned.insert(m.room, Instant::now());
                                outbox.push_back((m.room, not_here(&home_name), None));
                            }
                            continue;
                        }
                        if is_cmd {
                            // One command per user every 2 s.
                            if cooldown.get(&uid).is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                                continue;
                            }
                            cooldown.insert(uid, Instant::now());
                            println!("[{}] {name}: {}", room_name(&c, m.room), text.trim());
                        }
                        let ctx = Ctx { room: m.room, user: uid, name, now: now() };
                        for (room, line) in games.on_message(&ctx, &text, &mentions) {
                            if outbox.len() < 12 && !line.is_empty() {
                                outbox.push_back((room, line, None));
                            }
                        }
                        apply_effects(&mut games, &mut outbox, &mut sent_keys, &mut delete_later, &c);
                    }
                    Event::Rejected(r) => break Err(format!("the server refused the bot: {r}")),
                    Event::Stopped => break Err("connection stopped".into()),
                    Event::Disconnected { reason, .. } => eprintln!("disconnected: {reason}"),
                    Event::Connected => {
                        if let Some(r) = current { c.handle.send(Command::RoomChange(r)); }
                    }
                    _ => {}
                }
            }
            _ = tick.tick() => {
                for (room, line) in games.tick(now()) {
                    if !line.is_empty() {
                        outbox.push_back((room, line, None));
                    }
                }
                apply_effects(&mut games, &mut outbox, &mut sent_keys, &mut delete_later, &c);
                if last_send.elapsed() >= gap {
                    if let Some((room, text, key)) = outbox.pop_front() {
                        if current != Some(room) {
                            c.handle.send(Command::RoomChange(room));
                            current = Some(room);
                        }
                        println!("[{}] John Kordus: {text}", room_name(&c, room));
                        let pending = key.map(|k| {
                            serial += 1;
                            let p = format!("jk{serial}");
                            pending_keys.insert(p.clone(), k);
                            p
                        });
                        c.handle.send(Command::Chat { room, message: clip(text), pending });
                        last_send = Instant::now();
                        // Go back home after answering somewhere else.
                        if home.is_some() && current != home && outbox.front().is_none_or(|n| Some(n.0) != current) {
                            c.handle.send(Command::RoomChange(home.unwrap()));
                            current = home;
                        }
                    }
                }
                if games.dirty && last_save.elapsed() > Duration::from_secs(20) {
                    save(&data_path(), &games.saved);
                    games.dirty = false;
                    last_save = Instant::now();
                }
            }
        }
    };
    save(&data_path(), &games.saved);
    c.handle.send(Command::Shutdown);
    println!("Saved. Bye!");
    result
}

fn not_here(room: &str) -> String {
    format!("For the sake of keeping chats clear please refrain from using the bot anywhere else than {room}. Keep the chats clean. I will not work here.")
}

/// Keyed lines go to the front of the queue (a memory code must show at once);
/// deletes go out as soon as the line's id is known.
fn apply_effects(
    games: &mut Games,
    outbox: &mut std::collections::VecDeque<(RoomId, String, Option<String>)>,
    sent_keys: &mut std::collections::HashMap<String, kordus_api::MessageId>,
    delete_later: &mut std::collections::HashSet<String>,
    c: &Conn,
) {
    for e in games.effects.drain(..) {
        match e {
            games::Effect::SayKeyed { room, text, key } => outbox.push_front((room, text, Some(key))),
            games::Effect::Delete(key) => {
                if let Some(id) = sent_keys.remove(&key) {
                    c.handle.send(Command::Delete(id));
                } else if let Some(pos) = outbox.iter().position(|o| o.2.as_deref() == Some(key.as_str())) {
                    // Never sent: just drop it.
                    outbox.remove(pos);
                } else {
                    delete_later.insert(key);
                }
            }
        }
    }
}

fn room_name(c: &Conn, id: RoomId) -> String {
    c.rooms.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kordus_api::{MessageExtra, User};

    #[test]
    fn expands_mentions_in_order() {
        let u = |id, n: &str| User { id: Some(id), name: Some(n.into()), ..Default::default() };
        let m = Message {
            text: "kb!duel %mention% vs %user% %mention%".into(),
            extra: Some(MessageExtra { users: Some(vec![u(2, "bob"), u(3, "eve"), u(4, "zed")]), ..Default::default() }),
            id: None,
            created: None,
            kind: MessageType::User,
            room: 30,
            user: None,
            resolve: None,
        };
        let (t, men) = expand(&m);
        assert_eq!(t, "kb!duel @bob vs eve @zed");
        assert_eq!(men, vec![(2, "bob".to_owned()), (4, "zed".to_owned())]);
    }
}
