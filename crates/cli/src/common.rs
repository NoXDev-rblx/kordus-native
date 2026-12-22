//! Shared by kordus, kordus-cli and kordusbot: accounts, Steam QR sign-in, connecting.
//! Each program uses only part of it.
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kordus_api::http::KordusHttp;
use kordus_api::socket::{self, Event, SocketConfig};
use kordus_api::{Room, RoomId, UserId};
use kordus_auth::{CredentialStore, KeyringStore, PollStatus, Secret, SteamQrLogin};
use kordus_storage::{AccountRecord, Store};

pub type Res<T> = Result<T, String>;

fn root() -> PathBuf {
    let dirs = directories::ProjectDirs::from("", "", "Kordus Native");
    dirs.map(|d| d.data_local_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("kordus-native-data"))
}

/// Picks the server: `--server` if given, else the one chosen in the desktop app's Settings.
pub fn choose_server(arg: Option<&str>) -> Res<()> {
    let s = match arg {
        Some(a) => Some(kordus_api::Server::parse(a)?),
        None => std::fs::read_to_string(root().join("server.txt")).ok().and_then(|t| t.lines().next().and_then(|l| kordus_api::Server::parse(l).ok())),
    };
    if let Some(s) = s {
        kordus_api::set_server(s);
    }
    Ok(())
}

pub fn paths() -> (PathBuf, PathBuf) {
    let s = kordus_api::server();
    let data = if s.is_official() {
        root()
    } else {
        root().join("servers").join(s.host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect::<String>())
    };
    let _ = std::fs::create_dir_all(&data);
    (data.join("kordus.sqlite3"), data)
}

pub fn store() -> Res<Store> {
    Store::open(&paths().0).map_err(|e| format!("could not open the account database: {e}"))
}

pub fn pick_account(store: &Store, want: Option<&str>) -> Res<AccountRecord> {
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
pub async fn session(want: Option<&str>) -> Res<(AccountRecord, Secret)> {
    session_me(want).await.map(|(a, s, _)| (a, s))
}

/// Like [`session`], also returning who the server says we are.
pub async fn session_me(want: Option<&str>) -> Res<(AccountRecord, Secret, kordus_api::Me)> {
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
                return Ok((acc, s, check.me));
            }
            Ok((acc, cookie, check.me))
        }
        Err(kordus_api::ApiError::SessionExpired) => {
            let _ = st.set_session_valid(acc.id, false);
            Err(format!("the session for {} has expired; run `kordus-cli login`", acc.name))
        }
        Err(e) => Err(format!("could not reach {}: {e}", kordus_api::server().host)),
    }
}

pub fn print_qr(url: &str) {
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

#[allow(dead_code)]
pub async fn login() -> Res<()> {
    login_as(true).await.map(|_| ())
}

/// Shows the QR code and waits. `make_default`: also make it the desktop app's account.
pub async fn login_as(make_default: bool) -> Res<(UserId, String)> {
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
    if make_default {
        let _ = st.set_active_account(Some(l.me.id));
    }
    println!("Signed in as {} (#{}).", l.me.name, l.me.id);
    Ok((l.me.id, l.me.name))
}

/// A live connection that has received the room list.
pub struct Conn {
    pub handle: socket::SocketHandle,
    pub events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    pub rooms: Vec<Room>,
    pub me: UserId,
}

pub async fn connect(want: Option<&str>) -> Res<(Conn, Vec<Event>)> {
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

pub fn find_room(rooms: &[Room], want: &str) -> Res<RoomId> {
    let w = want.trim_start_matches('#').to_lowercase();
    rooms
        .iter()
        .find(|r| r.id.to_string() == w || r.name.to_lowercase() == w)
        .or_else(|| rooms.iter().find(|r| r.name.to_lowercase().contains(&w)))
        .map(|r| r.id)
        .ok_or_else(|| format!("no room called {want}"))
}

