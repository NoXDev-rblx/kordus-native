//! YapClient2: a small chat app that uses a Discord server as its backend.
//! Proof of concept.
//!
//! People sign in with Steam (QR code, no password), and everything else
//! goes through one Discord bot: chat messages, a registry of Steam IDs and
//! names, and statuses. See `proto.rs` for the formats and channels.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod discord;
mod proto;
mod token;

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use iced::widget::{button, column, container, pick_list, qr_code, row, scrollable, space, text, text_input, Id};
use iced::{border, window, Background, Border, Color, Element, Font, Length, Subscription, Task, Theme};
use kordus_auth::steam::{self, PollStatus, QrChallenge, SteamQrLogin};
use proto::{Record, Status};
use serde::{Deserialize, Serialize};

const MAX_LEN: usize = 1800;
const INPUT: &str = "composer";
const LOG: &str = "log";

// Colors: deep ink background, coral and violet from the icon.
const INK: Color = Color::from_rgb(0.071, 0.067, 0.114);
const PANEL: Color = Color::from_rgb(0.102, 0.094, 0.157);
const RAISED: Color = Color::from_rgb(0.145, 0.133, 0.216);
const CORAL: Color = Color::from_rgb(1.0, 0.478, 0.349);
const VIOLET: Color = Color::from_rgb(0.486, 0.302, 1.0);
const TEXT: Color = Color::from_rgb(0.93, 0.92, 0.97);
const MUTED: Color = Color::from_rgb(0.58, 0.56, 0.68);
const BOLD: Font = Font { weight: iced::font::Weight::Bold, ..Font::DEFAULT };

fn main() -> iced::Result {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_env("YC2_LOG").unwrap_or_else(|_| "warn".into())).init();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--bake") {
        let file = args.iter().position(|a| a == "--bake").and_then(|i| args.get(i + 1)).map(String::as_str);
        match token::bake(file) {
            Ok(p) => println!("Made {} with the bot token inside. token.txt was deleted.", p.display()),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let icon = window::icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok();
    iced::application(App::boot, App::update, App::view)
        .title(|_: &App| "YapClient2".to_owned())
        .theme(|_: &App| {
            Theme::custom(
                "YapClient2",
                iced::theme::Palette {
                    background: INK,
                    text: TEXT,
                    primary: CORAL,
                    success: Color::from_rgb(0.22, 0.85, 0.55),
                    warning: Color::from_rgb(0.95, 0.7, 0.2),
                    danger: Color::from_rgb(0.9, 0.3, 0.35),
                },
            )
        })
        .subscription(App::subscription)
        .window(window::Settings { size: iced::Size::new(1000.0, 680.0), min_size: Some(iced::Size::new(640.0, 420.0)), icon, ..Default::default() })
        .exit_on_close_request(false)
        .run()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    steam_id: String,
    name: String,
    status: Status,
    last_channel: Option<String>,
}

fn prefs_path() -> Option<std::path::PathBuf> {
    directories::ProjectDirs::from("", "", "YapClient2").map(|d| d.config_dir().join("prefs.json"))
}

fn load_prefs() -> Prefs {
    prefs_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_prefs(p: &Prefs) {
    if let Some(path) = prefs_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(p) {
            let _ = std::fs::write(path, s);
        }
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Gateway subscription key. The token is hashed in so a new token
/// restarts the connection; it is never printed.
#[derive(Clone)]
struct Conn {
    token: String,
    generation: u64,
}

impl Hash for Conn {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.generation.hash(h);
        self.token.hash(h);
    }
}

#[derive(Debug, Clone)]
struct Line {
    id: String,
    /// Steam ID for YapClient2 messages; None for ones written in Discord.
    steam_id: Option<String>,
    name: String,
    text: String,
    time: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Link {
    Connecting,
    Online,
    Lost(String),
    Failed(String),
}

#[derive(Debug, Clone)]
enum Qr {
    Starting,
    Showing(QrChallenge, Arc<qr_code::Data>),
    Finishing,
    Failed(String),
}

struct App {
    prefs: Prefs,
    token: Option<String>,
    baked: bool,
    token_input: String,
    qr: Option<Qr>,
    steam: Arc<SteamQrLogin>,
    conn: Option<Conn>,
    rest: Option<discord::Rest>,
    link: Link,
    me_bot: Option<String>,
    guilds: BTreeMap<String, discord::Guild>,
    channel: Option<String>,
    lines: HashMap<String, Vec<Line>>,
    loaded: HashMap<String, bool>,
    unread: HashMap<String, u32>,
    /// Steam ID → (name, registry message id).
    names: HashMap<String, (String, String)>,
    /// Steam ID → (status, time, status message id).
    statuses: HashMap<String, (Status, i64, String)>,
    statuses_loaded: bool,
    draft: String,
    sending: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
enum Msg {
    QrStart,
    QrBegun(Result<QrChallenge, String>),
    QrTick,
    QrPolled(QrChallenge, Result<PollStatus, String>),
    SignedIn(Result<(String, String), String>),
    TokenInput(String),
    TokenSave,
    Gateway(discord::Event),
    Records(&'static str, Result<Vec<discord::Message>, String>),
    RecordSaved(Result<discord::Message, String>),
    Open(String),
    History(String, Result<Vec<discord::Message>, String>),
    Draft(String),
    Send,
    Sent(Result<discord::Message, String>),
    SetStatus(Status),
    Heartbeat,
    SignOut,
    CloseRequested(window::Id),
    DismissError,
    Noop,
}

impl App {
    fn boot() -> (Self, Task<Msg>) {
        let prefs = load_prefs();
        let found = token::find();
        let mut app = App {
            prefs,
            baked: found.as_ref().is_some_and(|f| f.1),
            token: found.map(|f| f.0),
            token_input: String::new(),
            qr: None,
            steam: Arc::new(SteamQrLogin::new()),
            conn: None,
            rest: None,
            link: Link::Connecting,
            me_bot: None,
            guilds: BTreeMap::new(),
            channel: None,
            lines: HashMap::new(),
            loaded: HashMap::new(),
            unread: HashMap::new(),
            names: HashMap::new(),
            statuses: HashMap::new(),
            statuses_loaded: false,
            draft: String::new(),
            sending: false,
            error: None,
        };
        #[cfg(debug_assertions)]
        if std::env::var_os("YC2_PREVIEW").is_some() {
            app.preview();
            return (app, Task::none());
        }
        let task = app.next_step();
        (app, task)
    }

    /// Debug builds: fake data for checking the layout without a server.
    #[cfg(debug_assertions)]
    fn preview(&mut self) {
        let ids = ["76561198000000001", "76561198000000002", "76561198000000003", "76561198000000004"];
        let names = ["you", "mike", "lyra", "bravo"];
        self.prefs = Prefs { steam_id: ids[0].into(), name: names[0].into(), status: Status::Online, last_channel: None };
        self.token = Some("preview".into());
        self.link = Link::Online;
        for (i, (id, n)) in ids.iter().zip(names).enumerate() {
            self.names.insert((*id).into(), (n.into(), i.to_string()));
            let s = [Status::Online, Status::Away, Status::Dnd, Status::Online][i];
            self.statuses.insert((*id).into(), (s, if i == 3 { 0 } else { now() }, i.to_string()));
        }
        let ch = |id: &str, name: &str, pos| discord::Channel { id: id.into(), kind: 0, name: Some(name.into()), position: pos, parent_id: Some(proto::CHAT_CATEGORY.into()) };
        self.guilds.insert("g".into(), discord::Guild { id: "g".into(), channels: vec![ch("c1", "general", 0), ch("c2", "memes", 1), ch("c3", "games", 2)], unavailable: false });
        self.unread.insert("c2".into(), 3);
        self.channel = Some("c1".into());
        let l = |i: usize, who: Option<usize>, name: &str, text: &str, t: &str| Line { id: i.to_string(), steam_id: who.map(|w| ids[w].to_owned()), name: name.into(), text: text.into(), time: t.into() };
        self.lines.insert(
            "c1".into(),
            vec![
                l(1, Some(1), "mike", "yo, the server works", "01:40"),
                l(2, Some(2), "lyra", "this runs on discord?? no host at all?", "01:41"),
                l(3, Some(0), "you", "yep, all of it goes through the bot. statuses and names too", "01:42"),
                l(4, None, "SomeDiscordUser", "hi from the discord side", "01:43"),
                l(5, Some(1), "mike", "nice", "01:44"),
            ],
        );
        self.draft = "this is pretty cool".into();
    }

    fn signed_in(&self) -> bool {
        proto::is_steam_id(&self.prefs.steam_id) && !self.prefs.name.is_empty()
    }

    /// Steam first, then the token, then connect.
    fn next_step(&mut self) -> Task<Msg> {
        if !self.signed_in() {
            if self.qr.is_none() {
                return self.update(Msg::QrStart);
            }
            return Task::none();
        }
        if let (Some(t), None) = (self.token.clone(), &self.conn) {
            self.rest = Some(discord::Rest::new(&t));
            self.conn = Some(Conn { token: t, generation: 0 });
            self.link = Link::Connecting;
        }
        Task::none()
    }

    fn display_name(&self, steam_id: &str, fallback: &str) -> String {
        self.names.get(steam_id).map(|n| n.0.clone()).unwrap_or_else(|| fallback.to_owned())
    }

    fn line_from(&self, m: &discord::Message) -> Line {
        let time = chrono::DateTime::parse_from_rfc3339(&m.timestamp).map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default();
        let ours = self.me_bot.as_deref() == Some(m.author.id.as_str());
        match proto::parse_chat(&m.content).filter(|_| ours) {
            Some((name, id, body)) => Line { id: m.id.clone(), steam_id: Some(id.to_owned()), name: name.to_owned(), text: body.to_owned(), time },
            None => Line { id: m.id.clone(), steam_id: None, name: m.author.display().to_owned(), text: m.content.clone(), time },
        }
    }

    /// Text channels people can chat in: the ones in the chat category.
    fn chat_channels(&self) -> Vec<&discord::Channel> {
        let mut out: Vec<&discord::Channel> = self
            .guilds
            .values()
            .flat_map(|g| g.channels.iter())
            .filter(|c| (c.kind == 0 || c.kind == 5) && c.parent_id.as_deref() == Some(proto::CHAT_CATEGORY))
            .filter(|c| c.id != proto::STATUS_CHANNEL && c.id != proto::REGISTRY_CHANNEL)
            .collect();
        out.sort_by_key(|c| c.position);
        out
    }

    fn open(&mut self, id: String) -> Task<Msg> {
        self.channel = Some(id.clone());
        self.unread.remove(&id);
        self.prefs.last_channel = Some(id.clone());
        save_prefs(&self.prefs);
        let mut tasks = vec![iced::widget::operation::focus(Id::new(INPUT))];
        if !self.loaded.get(&id).copied().unwrap_or(false) {
            if let Some(rest) = self.rest.clone() {
                let ch = id.clone();
                tasks.push(Task::perform(async move { rest.history(&ch, 60).await }, move |r| Msg::History(id.clone(), r)));
            }
        }
        tasks.push(iced::widget::operation::snap_to_end(Id::new(LOG)));
        Task::batch(tasks)
    }

    /// Loads the registry or the status board (up to 300 entries).
    fn load_records(&self, channel: &'static str) -> Task<Msg> {
        let Some(rest) = self.rest.clone() else { return Task::none() };
        Task::perform(
            async move {
                let mut all = Vec::new();
                let mut before: Option<String> = None;
                for _ in 0..3 {
                    let page = rest.history_before(channel, before.as_deref(), 100).await?;
                    let full = page.len() == 100;
                    before = page.first().map(|m| m.id.clone());
                    all.splice(0..0, page);
                    if !full {
                        break;
                    }
                }
                Ok(all)
            },
            move |r| Msg::Records(channel, r),
        )
    }

    fn apply_record(&mut self, m: &discord::Message) {
        if self.me_bot.as_deref().is_some_and(|b| b != m.author.id) {
            return;
        }
        match Record::parse(&m.content) {
            Some(Record::Register { steam_id, name }) => {
                self.names.insert(steam_id, (proto::clean_name(&name), m.id.clone()));
            }
            Some(Record::Status { steam_id, status, t }) => {
                if self.statuses.get(&steam_id).is_none_or(|s| t >= s.1) {
                    self.statuses.insert(steam_id, (status, t, m.id.clone()));
                }
            }
            None => {}
        }
    }

    /// Creates or edits this user's message in a records channel.
    fn save_record(&self, channel: &'static str, existing: Option<String>, record: Record) -> Task<Msg> {
        let Some(rest) = self.rest.clone() else { return Task::none() };
        let content = record.to_content();
        Task::perform(
            async move {
                match existing {
                    Some(id) => match rest.edit(channel, &id, &content).await {
                        Ok(m) => Ok(m),
                        // The old message is gone: write a new one.
                        Err(_) => rest.send(channel, &content).await,
                    },
                    None => rest.send(channel, &content).await,
                }
            },
            Msg::RecordSaved,
        )
    }

    fn register(&self) -> Task<Msg> {
        let mine = self.names.get(&self.prefs.steam_id);
        if mine.is_some_and(|m| m.0 == proto::clean_name(&self.prefs.name)) {
            return Task::none();
        }
        let rec = Record::Register { steam_id: self.prefs.steam_id.clone(), name: self.prefs.name.clone() };
        self.save_record(proto::REGISTRY_CHANNEL, mine.map(|m| m.1.clone()), rec)
    }

    fn publish_status(&self, status: Status) -> Task<Msg> {
        if !self.statuses_loaded {
            return Task::none();
        }
        let existing = self.statuses.get(&self.prefs.steam_id).map(|s| s.2.clone());
        let rec = Record::Status { steam_id: self.prefs.steam_id.clone(), status, t: now() };
        self.save_record(proto::STATUS_CHANNEL, existing, rec)
    }

    fn status_of(&self, steam_id: &str) -> Status {
        match self.statuses.get(steam_id) {
            Some((s, t, _)) if now() - t <= proto::STALE_SECS => *s,
            _ => Status::Offline,
        }
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::QrStart => {
                self.qr = Some(Qr::Starting);
                let s = self.steam.clone();
                return Task::perform(async move { s.begin_as("YapClient2").await.map_err(|e| e.to_string()) }, Msg::QrBegun);
            }
            Msg::QrBegun(r) => {
                self.qr = Some(match r {
                    Ok(c) => match qr_code::Data::new(&c.challenge_url) {
                        Ok(d) => Qr::Showing(c, Arc::new(d)),
                        Err(e) => Qr::Failed(e.to_string()),
                    },
                    Err(e) => Qr::Failed(e),
                });
            }
            Msg::QrTick => {
                if let Some(Qr::Showing(c, _)) = &self.qr {
                    let (s, mut c) = (self.steam.clone(), c.clone());
                    return Task::perform(
                        async move {
                            let r = s.poll(&mut c).await.map_err(|e| e.to_string());
                            (c, r)
                        },
                        |(c, r)| Msg::QrPolled(c, r),
                    );
                }
            }
            Msg::QrPolled(c, r) => match r {
                Ok(PollStatus::Waiting) => {
                    if let Some(Qr::Showing(old, _)) = &mut self.qr {
                        *old = c;
                    }
                }
                Ok(PollStatus::NewChallenge(url)) => {
                    if let Ok(d) = qr_code::Data::new(&url) {
                        self.qr = Some(Qr::Showing(c, Arc::new(d)));
                    }
                }
                Ok(PollStatus::Approved { refresh_token, .. }) => {
                    self.qr = Some(Qr::Finishing);
                    // Only the Steam ID is read from the token; it is not kept.
                    let id = steam::steam_id_from_refresh_token(&refresh_token);
                    drop(refresh_token);
                    return Task::perform(
                        async move {
                            let id = id.ok_or("Steam didn't say which account signed in")?;
                            let name = steam::persona_name(&id).await.map_err(|e| e.to_string())?;
                            Ok((id, name))
                        },
                        Msg::SignedIn,
                    );
                }
                Err(e) => self.qr = Some(Qr::Failed(e)),
            },
            Msg::SignedIn(r) => match r {
                Ok((id, name)) => {
                    self.prefs.steam_id = id;
                    self.prefs.name = proto::clean_name(&name);
                    save_prefs(&self.prefs);
                    self.qr = None;
                    return self.next_step();
                }
                Err(e) => self.qr = Some(Qr::Failed(e)),
            },
            Msg::TokenInput(t) => self.token_input = t,
            Msg::TokenSave => {
                let t = token::clean(&self.token_input);
                if !token::looks_like_token(&t) {
                    self.error = Some("That doesn't look like a bot token. Copy it from the Developer Portal: Bot > Reset Token.".into());
                    return Task::none();
                }
                if let Err(e) = token::save_to_keychain(&t) {
                    self.error = Some(format!("Couldn't save the token in the keychain ({e}). It works for this run only."));
                }
                self.token_input.clear();
                self.token = Some(t);
                return self.next_step();
            }
            Msg::Gateway(ev) => return self.gateway(ev),
            Msg::Records(ch, r) => match r {
                Ok(ms) => {
                    for m in &ms {
                        self.apply_record(m);
                    }
                    if ch == proto::REGISTRY_CHANNEL {
                        return self.register();
                    }
                    self.statuses_loaded = true;
                    return self.publish_status(self.prefs.status);
                }
                Err(e) => {
                    let which = if ch == proto::REGISTRY_CHANNEL { "registry" } else { "status" };
                    self.error = Some(format!("Couldn't read the {which} channel: {e}"));
                }
            },
            Msg::RecordSaved(r) => match r {
                Ok(m) => self.apply_record(&m),
                Err(e) => self.error = Some(e),
            },
            Msg::Open(id) => return self.open(id),
            Msg::History(ch, r) => match r {
                Ok(ms) => {
                    let mut lines: Vec<Line> = ms.iter().map(|m| self.line_from(m)).collect();
                    for l in self.lines.remove(&ch).unwrap_or_default() {
                        if !lines.iter().any(|x| x.id == l.id) {
                            lines.push(l);
                        }
                    }
                    self.lines.insert(ch.clone(), lines);
                    self.loaded.insert(ch, true);
                    return iced::widget::operation::snap_to_end(Id::new(LOG));
                }
                Err(e) => self.error = Some(e),
            },
            Msg::Draft(d) => self.draft = d,
            Msg::Send => {
                let text = self.draft.trim().to_owned();
                let (Some(ch), Some(rest)) = (self.channel.clone(), self.rest.clone()) else { return Task::none() };
                if text.is_empty() || self.sending {
                    return Task::none();
                }
                if text.chars().count() > MAX_LEN {
                    self.error = Some(format!("Messages are limited to {MAX_LEN} characters."));
                    return Task::none();
                }
                self.sending = true;
                let content = proto::chat_content(&self.prefs.name, &self.prefs.steam_id, &text);
                return Task::perform(async move { rest.send(&ch, &content).await }, Msg::Sent);
            }
            Msg::Sent(r) => {
                self.sending = false;
                match r {
                    Ok(_) => self.draft.clear(),
                    Err(e) => self.error = Some(e),
                }
            }
            Msg::SetStatus(s) => {
                self.prefs.status = s;
                save_prefs(&self.prefs);
                return self.publish_status(s);
            }
            Msg::Heartbeat => return self.publish_status(self.prefs.status),
            Msg::SignOut => {
                // Forget the Steam identity and any saved (not baked) token.
                let off = self.publish_status(Status::Offline);
                self.prefs = Prefs::default();
                save_prefs(&self.prefs);
                if !self.baked {
                    token::forget();
                    self.token = None;
                }
                self.conn = None;
                self.rest = None;
                self.guilds.clear();
                self.lines.clear();
                self.loaded.clear();
                self.channel = None;
                self.statuses_loaded = false;
                self.qr = None;
                return Task::batch([off, self.next_step()]);
            }
            Msg::CloseRequested(id) => {
                // Mark yourself offline on the status board, then quit.
                let off = self.publish_status(Status::Offline).map(|_| Msg::Noop);
                let pause = Task::perform(tokio::time::sleep(Duration::from_millis(800)), |_| Msg::Noop);
                return Task::batch([off, pause]).chain(window::close(id)).chain(iced::exit());
            }
            Msg::DismissError => self.error = None,
            Msg::Noop => {}
        }
        Task::none()
    }

    fn gateway(&mut self, ev: discord::Event) -> Task<Msg> {
        match ev {
            discord::Event::Connecting => {
                if self.link != Link::Online {
                    self.link = Link::Connecting;
                }
            }
            discord::Event::Ready { me } => {
                self.me_bot = Some(me.id);
                self.link = Link::Online;
                return Task::batch([self.load_records(proto::REGISTRY_CHANNEL), self.load_records(proto::STATUS_CHANNEL)]);
            }
            discord::Event::Guild(g) => {
                self.guilds.insert(g.id.clone(), g);
                if self.channel.is_none() {
                    let chans = self.chat_channels();
                    let pick = self.prefs.last_channel.clone().filter(|c| chans.iter().any(|ch| &ch.id == c)).or_else(|| chans.first().map(|c| c.id.clone()));
                    if let Some(id) = pick {
                        return self.open(id);
                    }
                }
            }
            discord::Event::Message(m) => {
                if m.channel_id == proto::REGISTRY_CHANNEL || m.channel_id == proto::STATUS_CHANNEL {
                    self.apply_record(&m);
                    return Task::none();
                }
                let line = self.line_from(&m);
                let at_open = self.channel.as_deref() == Some(m.channel_id.as_str());
                let list = self.lines.entry(m.channel_id.clone()).or_default();
                if !list.iter().any(|l| l.id == line.id) {
                    list.push(line);
                    if list.len() > 500 {
                        list.drain(..list.len() - 500);
                    }
                }
                if at_open {
                    return iced::widget::operation::snap_to_end(Id::new(LOG));
                }
                *self.unread.entry(m.channel_id).or_default() += 1;
            }
            discord::Event::Edited { channel_id, id, content } => {
                if channel_id == proto::REGISTRY_CHANNEL || channel_id == proto::STATUS_CHANNEL {
                    // Edits only carry the author when the content changed: these are
                    // always the bot's own records, so treat them as such.
                    let author = discord::User { id: self.me_bot.clone().unwrap_or_default(), username: String::new(), global_name: None };
                    self.apply_record(&discord::Message { id, channel_id, author, content, timestamp: String::new() });
                } else if let Some(l) = self.lines.get_mut(&channel_id).and_then(|v| v.iter_mut().find(|l| l.id == id)) {
                    l.text = proto::parse_chat(&content).map(|(_, _, t)| t.to_owned()).unwrap_or(content);
                }
            }
            discord::Event::Deleted { channel_id, id } => {
                if let Some(list) = self.lines.get_mut(&channel_id) {
                    list.retain(|l| l.id != id);
                }
            }
            discord::Event::Lost(e) => self.link = Link::Lost(e),
            discord::Event::Fatal(e) => self.link = Link::Failed(e),
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        let mut subs = vec![window::close_requests().map(Msg::CloseRequested)];
        if let Some(Qr::Showing(c, _)) = &self.qr {
            subs.push(iced::time::every(c.interval).map(|_| Msg::QrTick));
        }
        if let Some(c) = &self.conn {
            subs.push(
                Subscription::run_with(c.clone(), |c: &Conn| {
                    let token = c.token.clone();
                    iced::stream::channel(100, async move |out| discord::run(token, out).await)
                })
                .map(Msg::Gateway),
            );
            subs.push(iced::time::every(Duration::from_secs(proto::HEARTBEAT_SECS)).map(|_| Msg::Heartbeat));
        }
        Subscription::batch(subs)
    }

    // ---- view -------------------------------------------------------

    fn view(&self) -> Element<'_, Msg> {
        let body = if !self.signed_in() {
            self.steam_view()
        } else if self.token.is_none() {
            self.token_view()
        } else {
            self.chat_view()
        };
        let mut col = column![];
        if let Some(e) = &self.error {
            col = col.push(
                container(
                    row![text(e.as_str()).color(Color::WHITE).width(Length::Fill), button(text("OK")).style(pill(RAISED)).on_press(Msg::DismissError)]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                )
                .padding([8, 14])
                .style(|_| container::Style { background: Some(Color::from_rgb(0.42, 0.13, 0.2).into()), ..Default::default() }),
            );
        }
        container(col.push(body))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(INK.into()), text_color: Some(TEXT), ..Default::default() })
            .into()
    }

    fn card<'a>(content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
        container(container(content).padding(28).max_width(420).style(|_| container::Style {
            background: Some(PANEL.into()),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        }))
        .center(Length::Fill)
        .into()
    }

    fn steam_view(&self) -> Element<'_, Msg> {
        let mut c = column![
            logo(44.0),
            text("Sign in with Steam").size(24).font(BOLD),
            text("Open the Steam app on your phone, tap the Steam Guard shield, then \"Scan a QR code\".").color(MUTED),
        ]
        .spacing(12)
        .align_x(iced::Alignment::Center);
        c = match &self.qr {
            Some(Qr::Showing(_, data)) => c.push(container(qr_code(data).cell_size(5)).padding(12).style(|_| container::Style {
                background: Some(Color::WHITE.into()),
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            })),
            Some(Qr::Finishing) => c.push(text("Approved, getting your Steam name…").color(CORAL)),
            Some(Qr::Failed(e)) => c
                .push(text(format!("Sign-in failed: {e}")).color(CORAL))
                .push(button(text("Try again").color(INK)).style(pill(CORAL)).padding([8, 18]).on_press(Msg::QrStart)),
            _ => c.push(text("Getting a code from Steam…").color(MUTED)),
        };
        c = c.push(text("Only your Steam ID and public name are used. No password, and nothing from Steam is kept.").size(12).color(MUTED));
        Self::card(c)
    }

    fn token_view(&self) -> Element<'_, Msg> {
        Self::card(
            column![
                logo(44.0),
                text(format!("Hi {}!", self.prefs.name)).size(24).font(BOLD),
                text("This copy of YapClient2 has no bot token yet. Paste it once and it's kept in this computer's keychain.").color(MUTED),
                text_input("bot token", &self.token_input).secure(true).on_input(Msg::TokenInput).on_submit(Msg::TokenSave).padding(10),
                button(text("Continue").color(INK)).style(pill(CORAL)).padding([8, 18]).on_press(Msg::TokenSave),
            ]
            .spacing(12)
            .align_x(iced::Alignment::Center),
        )
    }

    fn chat_view(&self) -> Element<'_, Msg> {
        // Top bar: logo, channel tabs, your status.
        let mut tabs = row![].spacing(6).align_y(iced::Alignment::Center);
        for c in self.chat_channels() {
            let selected = self.channel.as_deref() == Some(c.id.as_str());
            let unread = self.unread.get(&c.id).copied().unwrap_or(0);
            let name = c.name.as_deref().unwrap_or("?");
            let label = if unread == 0 { format!("# {name}") } else { format!("# {name}  {unread}") };
            tabs = tabs.push(
                button(text(label).color(if selected { INK } else { TEXT }))
                    .padding([6, 14])
                    .style(pill(if selected { CORAL } else { RAISED }))
                    .on_press(Msg::Open(c.id.clone())),
            );
        }
        let link = match &self.link {
            Link::Online => None,
            Link::Connecting => Some("connecting…".to_owned()),
            Link::Lost(e) => Some(format!("reconnecting ({e})")),
            Link::Failed(e) => Some(e.clone()),
        };
        let tabs = scrollable(tabs).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(2).scroller_width(2))).width(Length::Fill);
        let mut top = row![logo(28.0), text("YapClient2").size(18).font(BOLD), space().width(16), tabs].spacing(10).align_y(iced::Alignment::Center);
        if let Some(l) = link {
            top = top.push(text(l).size(12).color(CORAL));
        }
        top = top.push(pick_list(Status::PICKABLE, Some(self.prefs.status), Msg::SetStatus).padding([4, 10]).text_size(13));
        let top = container(top).padding([10, 16]).style(|_| container::Style { background: Some(PANEL.into()), ..Default::default() });

        // Messages, centered and roomy.
        let mut log = column![].spacing(14).padding([16, 24]).max_width(780);
        if let Some(ch) = &self.channel {
            let lines = self.lines.get(ch).map(Vec::as_slice).unwrap_or(&[]);
            if lines.is_empty() {
                log = log.push(text("No messages yet. Say hi!").color(MUTED));
            }
            for l in lines {
                let (name, key) = match &l.steam_id {
                    Some(id) => (self.display_name(id, &l.name), id.clone()),
                    None => (format!("{} (Discord)", l.name), l.name.clone()),
                };
                let color = person_color(&key);
                let head = row![text(name.clone()).font(BOLD).color(color), text(l.time.as_str()).size(11).color(MUTED)].spacing(8).align_y(iced::Alignment::Center);
                log = log.push(row![avatar(&name, color, 34.0), column![head, text(l.text.as_str())].spacing(2).width(Length::Fill)].spacing(12));
            }
        } else {
            log = log.push(text("Waiting for channels…").color(MUTED));
        }
        let log = scrollable(container(log).center_x(Length::Fill)).id(Id::new(LOG)).height(Length::Fill).width(Length::Fill);

        let placeholder = self
            .channel
            .as_ref()
            .and_then(|c| self.chat_channels().into_iter().find(|x| &x.id == c))
            .map(|c| format!("Message #{}", c.name.as_deref().unwrap_or("")))
            .unwrap_or_else(|| "…".into());
        let input = text_input(&placeholder, &self.draft).id(Id::new(INPUT)).on_input(Msg::Draft).on_submit(Msg::Send).padding(12).width(Length::Fill).style(|t, s| {
            let mut st = text_input::default(t, s);
            st.background = RAISED.into();
            st.border = Border { radius: 22.0.into(), width: 0.0, color: Color::TRANSPARENT };
            st
        });
        let send = button(text(if self.sending { "…" } else { "Send" }).color(INK))
            .padding([10, 20])
            .style(pill(CORAL))
            .on_press_maybe((!self.sending && self.channel.is_some()).then_some(Msg::Send));
        let composer = container(container(row![input, send].spacing(10).align_y(iced::Alignment::Center)).max_width(780)).padding([12, 24]).center_x(Length::Fill);

        // Who's around.
        let mut people: Vec<(String, Status)> = self.names.keys().map(|id| (id.clone(), self.status_of(id))).collect();
        if !people.iter().any(|(id, _)| id == &self.prefs.steam_id) {
            people.push((self.prefs.steam_id.clone(), self.prefs.status));
        }
        people.sort_by_key(|(id, s)| (*s as u8, self.display_name(id, "").to_lowercase()));
        let online = people.iter().filter(|(_, s)| *s != Status::Offline).count();
        let mut side = column![text(format!("ONLINE · {online}")).size(11).font(BOLD).color(MUTED)].spacing(8);
        for (id, s) in &people {
            let name = if id == &self.prefs.steam_id { format!("{} (you)", self.prefs.name) } else { self.display_name(id, "someone") };
            side = side.push(row![dot(*s), text(name).color(if *s == Status::Offline { MUTED } else { TEXT })].spacing(8).align_y(iced::Alignment::Center));
        }
        let side = column![scrollable(side).height(Length::Fill), button(text("Sign out").size(12).color(MUTED)).style(button::text).on_press(Msg::SignOut)];
        let side = container(side).width(200).height(Length::Fill).padding(16).style(|_| container::Style { background: Some(PANEL.into()), ..Default::default() });

        column![top, row![column![log, composer].width(Length::Fill), side].height(Length::Fill)].into()
    }
}

fn pill(bg: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, st| {
        let bg = match st {
            button::Status::Hovered => Color { r: (bg.r + 0.06).min(1.0), g: (bg.g + 0.06).min(1.0), b: (bg.b + 0.06).min(1.0), a: 1.0 },
            button::Status::Disabled => Color { a: 0.5, ..bg },
            _ => bg,
        };
        button::Style { background: Some(Background::Color(bg)), text_color: TEXT, border: border::rounded(999), ..Default::default() }
    }
}

/// A stable color per person, from the icon's coral-to-violet range.
fn person_color(key: &str) -> Color {
    let mut h: u32 = 2166136261;
    for b in key.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let t = (h % 1000) as f32 / 1000.0;
    let mix = |a: f32, b: f32| (a * (1.0 - t) + b * t + 0.15).min(1.0);
    Color::from_rgb(mix(CORAL.r, VIOLET.r), mix(CORAL.g, VIOLET.g), mix(CORAL.b, VIOLET.b))
}

fn avatar<'a>(name: &str, color: Color, size: f32) -> Element<'a, Msg> {
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    container(text(initial).font(BOLD).color(INK).size(size * 0.45))
        .width(size)
        .height(size)
        .center_x(size)
        .center_y(size)
        .style(move |_| container::Style { background: Some(color.into()), border: border::rounded(size / 2.0), ..Default::default() })
        .into()
}

fn dot<'a>(s: Status) -> Element<'a, Msg> {
    let c = match s {
        Status::Online => Color::from_rgb(0.22, 0.85, 0.55),
        Status::Away => Color::from_rgb(0.95, 0.7, 0.2),
        Status::Dnd => Color::from_rgb(0.9, 0.3, 0.35),
        Status::Offline => Color::from_rgb(0.35, 0.34, 0.42),
    };
    container(space().width(10).height(10)).style(move |_| container::Style { background: Some(c.into()), border: border::rounded(5), ..Default::default() }).into()
}

fn logo<'a>(size: f32) -> Element<'a, Msg> {
    container(text("y2").font(BOLD).size(size * 0.45).color(Color::WHITE))
        .width(size)
        .height(size)
        .center_x(size)
        .center_y(size)
        .style(move |_| container::Style {
            background: Some(Background::Gradient(iced::gradient::Linear::new(iced::Degrees(180.0)).add_stop(0.0, CORAL).add_stop(1.0, VIOLET).into())),
            border: border::rounded(size * 0.25),
            ..Default::default()
        })
        .into()
}
