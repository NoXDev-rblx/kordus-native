//! YapClient2: a small IRC-style chat app that uses a Discord server as its
//! backend. Proof of concept.
//!
//! People sign in with a username and PIN, and everything goes through one
//! Discord bot: chat messages, a registry of accounts and roles, and statuses. See `proto.rs` for the formats.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod discord;
mod proto;
mod token;

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::time::Duration;

use iced::widget::{button, column, container, pick_list, row, rule, scrollable, space, text, text_input, Id};
use iced::{border, window, Background, Border, Color, Element, Font, Length, Subscription, Task, Theme};
use proto::{DiscordCommand, Record, Role, Status};
use serde::{Deserialize, Serialize};

const MAX_LEN: usize = 1800;
const INPUT: &str = "composer";
const LOG: &str = "log";

// Classic IRC client look: window chrome around a black chat log.
// Light or dark chrome, picked in Settings.
static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn dark() -> bool {
    DARK.load(std::sync::atomic::Ordering::Relaxed)
}

fn pick(light: Color, dark_c: Color) -> Color {
    if dark() { dark_c } else { light }
}

fn chrome() -> Color {
    pick(Color::from_rgb(0.925, 0.925, 0.93), Color::from_rgb(0.118, 0.122, 0.141))
}
fn field() -> Color {
    pick(Color::WHITE, Color::from_rgb(0.165, 0.17, 0.192))
}
fn edge() -> Color {
    pick(Color::from_rgb(0.62, 0.62, 0.66), Color::from_rgb(0.27, 0.275, 0.31))
}
fn ink() -> Color {
    pick(Color::from_rgb(0.08, 0.08, 0.1), Color::from_rgb(0.9, 0.9, 0.92))
}
fn muted() -> Color {
    pick(Color::from_rgb(0.42, 0.42, 0.46), Color::from_rgb(0.6, 0.6, 0.66))
}
fn hot() -> Color {
    pick(Color::from_rgb(0.8, 0.15, 0.15), Color::from_rgb(1.0, 0.42, 0.42))
}
fn hover() -> Color {
    pick(Color::from_rgb(0.88, 0.92, 0.98), Color::from_rgb(0.21, 0.23, 0.29))
}
const LOG_BG: Color = Color::BLACK;
const LOG_TEXT: Color = Color::from_rgb(0.86, 0.86, 0.86);
const LOG_DIM: Color = Color::from_rgb(0.55, 0.55, 0.58);
const SELECT: Color = Color::from_rgb(0.2, 0.45, 0.85);
const CORAL: Color = Color::from_rgb(1.0, 0.478, 0.349);
const VIOLET: Color = Color::from_rgb(0.486, 0.302, 1.0);
const BOLD: Font = Font { weight: iced::font::Weight::Bold, ..Font::DEFAULT };
const MONO: Font = Font::MONOSPACE;
const MONO_BOLD: Font = Font { weight: iced::font::Weight::Bold, ..Font::MONOSPACE };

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
        .title(App::title)
        .theme(|_: &App| {
            Theme::custom(
                if dark() { "YapClient2 dark" } else { "YapClient2" },
                iced::theme::Palette {
                    background: chrome(),
                    text: ink(),
                    primary: SELECT,
                    success: Color::from_rgb(0.12, 0.62, 0.23),
                    warning: Color::from_rgb(0.85, 0.6, 0.1),
                    danger: hot(),
                },
            )
        })
        .subscription(App::subscription)
        .window(window::Settings { size: iced::Size::new(1000.0, 640.0), min_size: Some(iced::Size::new(640.0, 400.0)), icon, ..Default::default() })
        .exit_on_close_request(false)
        .run()
}

/// Which Discord channels make up the "server".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
struct Ids {
    /// Category whose text channels are the server's channels.
    category: String,
    status: String,
    registry: String,
}

impl Default for Ids {
    fn default() -> Self {
        Ids { category: proto::CHAT_CATEGORY.into(), status: proto::STATUS_CHANNEL.into(), registry: proto::REGISTRY_CHANNEL.into() }
    }
}

fn is_snowflake(s: &str) -> bool {
    (15..=21).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

/// Discord ids grow over time, so this orders messages by age.
fn newer(a: &str, b: &str) -> bool {
    (a.len(), a) > (b.len(), b)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    user_id: String,
    name: String,
    status: Status,
    last_channel: Option<String>,
    ids: Ids,
    dark: bool,
}

fn prefs_path() -> Option<std::path::PathBuf> {
    directories::ProjectDirs::from("", "", "YapClient2").map(|d| d.config_dir().join("prefs.json"))
}

fn load_prefs() -> Prefs {
    let mut p: Prefs = prefs_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    // Only the server is picked by the user; status and registry are fixed.
    let d = Ids::default();
    p.ids.status = d.status;
    p.ids.registry = d.registry;
    if !is_snowflake(&p.ids.category) {
        p.ids.category = d.category;
    }
    DARK.store(p.dark, std::sync::atomic::Ordering::Relaxed);
    p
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
    /// User id for YapClient2 messages; None for ones written in Discord.
    user: Option<String>,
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

/// The sign-in / create-account form.
#[derive(Debug, Clone, Default)]
struct LoginForm {
    creating: bool,
    name: String,
    pin: String,
    pin2: String,
    busy: bool,
    error: Option<String>,
}

/// The Settings screen's unsaved fields.
#[derive(Debug, Clone, Default)]
struct SettingsDraft {
    server: String,
    name: String,
}

struct App {
    prefs: Prefs,
    token: Option<String>,
    token_input: String,
    login: LoginForm,
    conn: Option<Conn>,
    rest: Option<discord::Rest>,
    link: Link,
    me_bot: Option<String>,
    guilds: BTreeMap<String, discord::Guild>,
    channel: Option<String>,
    lines: HashMap<String, Vec<Line>>,
    loaded: HashMap<String, bool>,
    unread: HashMap<String, u32>,
    /// Channel → (id of the newest --readonly/--readwrite message, read-only?).
    readonly: HashMap<String, (String, bool)>,
    /// User id → (name, registry message id).
    names: HashMap<String, (String, String)>,
    /// User id → (salt, PIN hash).
    pins: HashMap<String, (String, String)>,
    /// User id → (status, time, status message id).
    statuses: HashMap<String, (Status, i64, String)>,
    /// Role records from the app: target → (role, set by, message id).
    role_records: HashMap<String, (Role, String, String)>,
    /// Roles set in Discord itself: (message id, target, role).
    discord_roles: Vec<(String, String, Role)>,
    roles: HashMap<String, Role>,
    records_loaded: u8,
    settings: Option<SettingsDraft>,
    draft: String,
    sending: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
enum Msg {
    LoginMode(bool),
    LoginName(String),
    LoginPin(String),
    LoginPin2(String),
    LoginSubmit,
    LoginChecked(String, bool),
    Created(String, String, String),
    TokenInput(String),
    TokenSave,
    Gateway(discord::Event),
    Records(String, Result<Vec<discord::Message>, String>),
    RecordSaved(Result<discord::Message, String>),
    Open(String),
    History(String, Result<Vec<discord::Message>, String>),
    Draft(String),
    Send,
    Sent(Result<discord::Message, String>),
    SetStatus(Status),
    Heartbeat,
    OpenSettings,
    CloseSettings,
    EditServer(String),
    EditName(String),
    SaveName,
    DefaultServer,
    SetDark(bool),
    SaveSettings,
    SetRole(String, Role),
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
            token: found.map(|f| f.0),
            token_input: String::new(),
            login: LoginForm::default(),
            conn: None,
            rest: None,
            link: Link::Connecting,
            me_bot: None,
            guilds: BTreeMap::new(),
            channel: None,
            lines: HashMap::new(),
            loaded: HashMap::new(),
            unread: HashMap::new(),
            readonly: HashMap::new(),
            names: HashMap::new(),
            pins: HashMap::new(),
            statuses: HashMap::new(),
            role_records: HashMap::new(),
            discord_roles: Vec::new(),
            roles: HashMap::new(),
            records_loaded: 0,
            settings: None,
            draft: String::new(),
            sending: false,
            error: None,
        };
        #[cfg(debug_assertions)]
        if let Some(v) = std::env::var_os("YC2_PREVIEW") {
            if v.to_string_lossy().contains("dark") {
                DARK.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            app.preview(v.to_string_lossy().contains("settings"));
            if v.to_string_lossy().contains("login") {
                app.prefs.user_id.clear();
                app.login = LoginForm { creating: true, name: "betonex".into(), pin: "123456".into(), pin2: "12345".into(), error: Some("The two PINs don't match.".into()), ..Default::default() };
            }
            return (app, Task::none());
        }
        let task = app.next_step();
        (app, task)
    }

    /// Debug builds: fake data for checking the layout without a server.
    #[cfg(debug_assertions)]
    fn preview(&mut self, settings: bool) {
        let ids = ["00000000000000a1", "00000000000000a2", "00000000000000a3", "00000000000000a4", "00000000000000a5"];
        let names = ["you", "mike", "lyra", "bravo", "kai"];
        self.prefs = Prefs { user_id: ids[0].into(), name: names[0].into(), status: Status::Online, last_channel: None, ids: Ids::default(), dark: dark() };
        self.token = Some("preview".into());
        self.link = Link::Online;
        self.me_bot = Some("bot".into());
        self.records_loaded = 2;
        for (i, (id, n)) in ids.iter().zip(names).enumerate() {
            self.names.insert((*id).into(), (n.into(), i.to_string()));
            let s = [Status::Online, Status::Away, Status::Dnd, Status::Online, Status::Online][i];
            self.statuses.insert((*id).into(), (s, if i == 3 { 0 } else { now() }, i.to_string()));
        }
        self.roles.insert(ids[0].into(), Role::Admin);
        self.roles.insert(ids[1].into(), Role::Moderator);
        self.roles.insert(ids[2].into(), Role::Supporter);
        let ch = |id: &str, name: &str, pos, kind| discord::Channel { id: id.into(), kind, name: Some(name.into()), position: pos, parent_id: if kind == 4 { None } else { Some(proto::CHAT_CATEGORY.into()) } };
        self.guilds.insert(
            "g".into(),
            discord::Guild { id: "g".into(), channels: vec![ch(proto::CHAT_CATEGORY, "Yap Central", 0, 4), ch("c0", "announcements", 0, 0), ch("c1", "general", 1, 0), ch("c2", "memes", 2, 0), ch("c3", "games", 3, 0)], unavailable: false },
        );
        self.readonly.insert("c0".into(), ("9".into(), true));
        self.unread.insert("c2".into(), 3);
        self.channel = Some("c1".into());
        let l = |i: usize, who: Option<usize>, name: &str, text: &str, t: &str| Line { id: i.to_string(), user: who.map(|w| ids[w].to_owned()), name: name.into(), text: text.into(), time: t.into() };
        self.lines.insert(
            "c1".into(),
            vec![
                l(1, Some(1), "mike", "yo, the server works", "01:40"),
                l(2, Some(2), "lyra", "this runs on discord?? no host at all?", "01:41"),
                l(3, Some(0), "you", "yep, all of it goes through the bot. statuses, names and roles too", "01:42"),
                l(4, None, "SomeDiscordUser", "hi from the discord side", "01:43"),
                l(5, Some(4), "kai", "feels like 2008 in here and i love it", "01:44"),
                l(6, Some(1), "mike", "nice", "01:44"),
            ],
        );
        self.draft = "this is pretty cool".into();
        if settings {
            let _ = self.update(Msg::OpenSettings);
        }
    }

    fn title(&self) -> String {
        if !self.signed_in() {
            return "YapClient2".into();
        }
        match self.channel_name() {
            Some(ch) => format!("YapClient2: {} @ {} / #{ch}", self.prefs.name, self.server_name()),
            None => format!("YapClient2: {} @ {}", self.prefs.name, self.server_name()),
        }
    }

    /// Signed in to an account that's in the registry.
    fn signed_in(&self) -> bool {
        proto::is_user_id(&self.prefs.user_id) && self.names.contains_key(&self.prefs.user_id)
    }

    fn registry_ready(&self) -> bool {
        self.records_loaded >= 2
    }

    fn ids(&self) -> &Ids {
        &self.prefs.ids
    }

    /// Token first, then connect; signing in needs the registry.
    fn next_step(&mut self) -> Task<Msg> {
        if let (Some(t), None) = (self.token.clone(), &self.conn) {
            self.rest = Some(discord::Rest::new(&t));
            self.conn = Some(Conn { token: t, generation: 0 });
            self.link = Link::Connecting;
        }
        Task::none()
    }

    fn display_name(&self, id: &str, fallback: &str) -> String {
        self.names.get(id).map(|n| n.0.clone()).unwrap_or_else(|| fallback.to_owned())
    }

    fn role_of(&self, id: &str) -> Role {
        self.roles.get(id).copied().unwrap_or_default()
    }

    fn my_role(&self) -> Role {
        self.role_of(&self.prefs.user_id)
    }

    fn is_bot(&self, user_id: &str) -> bool {
        self.me_bot.as_deref() == Some(user_id)
    }

    fn line_from(&self, m: &discord::Message) -> Line {
        let time = chrono::DateTime::parse_from_rfc3339(&m.timestamp).map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default();
        match proto::parse_chat(&m.content).filter(|_| self.is_bot(&m.author.id)) {
            Some((name, id, body)) => Line { id: m.id.clone(), user: Some(id.to_owned()), name: name.to_owned(), text: body.to_owned(), time },
            None => Line { id: m.id.clone(), user: None, name: m.author.display().to_owned(), text: m.content.clone(), time },
        }
    }

    fn all_channels(&self) -> impl Iterator<Item = &discord::Channel> {
        self.guilds.values().flat_map(|g| g.channels.iter())
    }

    /// The server's channels: text channels in the chosen category.
    fn chat_channels(&self) -> Vec<&discord::Channel> {
        let ids = self.ids();
        let mut out: Vec<&discord::Channel> = self
            .all_channels()
            .filter(|c| (c.kind == 0 || c.kind == 5) && c.parent_id.as_deref() == Some(ids.category.as_str()))
            .filter(|c| c.id != ids.status && c.id != ids.registry)
            .collect();
        out.sort_by_key(|c| c.position);
        out
    }

    fn server_name(&self) -> String {
        self.all_channels().find(|c| c.id == self.ids().category).and_then(|c| c.name.clone()).unwrap_or_else(|| "server".into())
    }

    fn channel_name(&self) -> Option<String> {
        let id = self.channel.as_deref()?;
        self.all_channels().find(|c| c.id == id).and_then(|c| c.name.clone())
    }

    fn is_readonly(&self, channel: &str) -> bool {
        self.readonly.get(channel).is_some_and(|r| r.1)
    }

    fn can_send_here(&self) -> bool {
        self.channel.as_deref().is_some_and(|c| !self.is_readonly(c) || self.my_role().can_write_readonly())
    }

    /// A `--readonly` / `--readwrite` typed in Discord itself. Returns true when
    /// the message was one (it isn't shown in the chat).
    fn note_readonly(&mut self, m: &discord::Message) -> bool {
        if self.is_bot(&m.author.id) {
            return false;
        }
        let Some(DiscordCommand::ReadOnly(on)) = proto::parse_discord_command(&m.content) else { return false };
        if self.readonly.get(&m.channel_id).is_none_or(|r| newer(&m.id, &r.0)) {
            self.readonly.insert(m.channel_id.clone(), (m.id.clone(), on));
        }
        true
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
                tasks.push(Task::perform(async move { rest.history(&ch, 100).await }, move |r| Msg::History(id.clone(), r)));
            }
        }
        tasks.push(iced::widget::operation::snap_to_end(Id::new(LOG)));
        Task::batch(tasks)
    }

    /// Loads the registry or the status board (up to 300 entries).
    fn load_records(&self, channel: String) -> Task<Msg> {
        let Some(rest) = self.rest.clone() else { return Task::none() };
        let ch = channel.clone();
        Task::perform(
            async move {
                let mut all = Vec::new();
                let mut before: Option<String> = None;
                for _ in 0..3 {
                    let page = rest.history_before(&ch, before.as_deref(), 100).await?;
                    let full = page.len() == 100;
                    before = page.first().map(|m| m.id.clone());
                    all.splice(0..0, page);
                    if !full {
                        break;
                    }
                }
                Ok(all)
            },
            move |r| Msg::Records(channel.clone(), r),
        )
    }

    fn recompute_roles(&mut self) {
        let mut d = self.discord_roles.clone();
        d.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        // Discord commands name a user by username or id.
        let discord: Vec<(String, Role)> = d.into_iter().filter_map(|(_, who, r)| self.find_user(&who).map(|id| (id, r))).collect();
        let records: Vec<(String, Role, String)> = self.role_records.iter().map(|(id, (r, by, _))| (id.clone(), *r, by.clone())).collect();
        self.roles = proto::resolve_roles(&discord, &records);
    }

    /// A user id from a username (any case) or an id.
    fn find_user(&self, who: &str) -> Option<String> {
        let who = who.trim_start_matches('@');
        if self.names.contains_key(who) {
            return Some(who.to_owned());
        }
        self.names.iter().find(|(_, (n, _))| n.eq_ignore_ascii_case(who)).map(|(id, _)| id.clone())
    }

    fn apply_record(&mut self, m: &discord::Message) {
        if !self.is_bot(&m.author.id) {
            // Roles typed in Discord itself, in the registry channel.
            if m.channel_id == self.ids().registry {
                if let Some(DiscordCommand::Role(id, role)) = proto::parse_discord_command(&m.content) {
                    self.discord_roles.retain(|r| r.0 != m.id);
                    self.discord_roles.push((m.id.clone(), id, role));
                    self.recompute_roles();
                }
            }
            return;
        }
        match Record::parse(&m.content) {
            Some(Record::Register { id, name, salt, pin }) => {
                // A name belongs to whoever registered it first.
                let name = proto::clean_name(&name);
                let taken = self.names.iter().any(|(other, (n, mid))| other != &id && n.eq_ignore_ascii_case(&name) && newer(&m.id, mid));
                if !taken {
                    self.names.insert(id.clone(), (name, m.id.clone()));
                    self.pins.insert(id, (salt, pin));
                    self.recompute_roles();
                }
            }
            Some(Record::Status { id, status, t }) => {
                if self.statuses.get(&id).is_none_or(|s| t >= s.1) {
                    self.statuses.insert(id, (status, t, m.id.clone()));
                }
            }
            Some(Record::Role { id, role, by }) => {
                self.role_records.insert(id, (role, by, m.id.clone()));
                self.recompute_roles();
            }
            None => {}
        }
    }

    /// Creates or edits one of the bot's messages in a records channel.
    fn save_record(&self, channel: String, existing: Option<String>, record: Record) -> Task<Msg> {
        let Some(rest) = self.rest.clone() else { return Task::none() };
        let content = record.to_content();
        Task::perform(
            async move {
                match existing {
                    Some(id) => match rest.edit(&channel, &id, &content).await {
                        Ok(m) => Ok(m),
                        // The old message is gone: write a new one.
                        Err(_) => rest.send(&channel, &content).await,
                    },
                    None => rest.send(&channel, &content).await,
                }
            },
            Msg::RecordSaved,
        )
    }

    fn register(&self) -> Task<Msg> {
        let mine = self.names.get(&self.prefs.user_id);
        let Some((salt, pin)) = self.pins.get(&self.prefs.user_id).cloned() else { return Task::none() };
        if mine.is_some_and(|m| m.0 == proto::clean_name(&self.prefs.name)) {
            return Task::none();
        }
        let rec = Record::Register { id: self.prefs.user_id.clone(), name: self.prefs.name.clone(), salt, pin };
        self.save_record(self.ids().registry.clone(), mine.map(|m| m.1.clone()), rec)
    }

    fn publish_status(&self, status: Status) -> Task<Msg> {
        if !self.registry_ready() || !self.signed_in() {
            return Task::none();
        }
        let existing = self.statuses.get(&self.prefs.user_id).map(|s| s.2.clone());
        let rec = Record::Status { id: self.prefs.user_id.clone(), status, t: now() };
        self.save_record(self.ids().status.clone(), existing, rec)
    }

    fn status_of(&self, id: &str) -> Status {
        match self.statuses.get(id) {
            Some((s, t, _)) if now() - t <= proto::STALE_SECS => *s,
            _ => Status::Offline,
        }
    }

    /// Forgets everything that came from the current server.
    fn reset_server_state(&mut self) {
        self.channel = None;
        self.lines.clear();
        self.loaded.clear();
        self.unread.clear();
        self.readonly.clear();
        self.names.clear();
        self.pins.clear();
        self.statuses.clear();
        self.role_records.clear();
        self.discord_roles.clear();
        self.roles.clear();
        self.records_loaded = 0;
    }

    /// Loads the records and opens a channel of the current server.
    fn join_server(&mut self) -> Task<Msg> {
        let mut tasks = vec![self.load_records(self.ids().registry.clone()), self.load_records(self.ids().status.clone())];
        if let Some(t) = self.open_first_channel() {
            tasks.push(t);
        }
        Task::batch(tasks)
    }

    fn open_first_channel(&mut self) -> Option<Task<Msg>> {
        if self.channel.is_some() {
            return None;
        }
        let chans = self.chat_channels();
        let pick = self.prefs.last_channel.clone().filter(|c| chans.iter().any(|ch| &ch.id == c)).or_else(|| chans.first().map(|c| c.id.clone()))?;
        Some(self.open(pick))
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::LoginMode(creating) => {
                self.login = LoginForm { creating, name: std::mem::take(&mut self.login.name), ..Default::default() };
            }
            Msg::LoginName(v) => self.login.name = v.chars().take(32).collect(),
            Msg::LoginPin(v) => self.login.pin = v.chars().filter(char::is_ascii_digit).take(12).collect(),
            Msg::LoginPin2(v) => self.login.pin2 = v.chars().filter(char::is_ascii_digit).take(12).collect(),
            Msg::LoginSubmit => {
                if self.login.busy || !self.registry_ready() {
                    return Task::none();
                }
                let name = proto::clean_name(&self.login.name);
                let pin = self.login.pin.clone();
                self.login.error = None;
                if self.login.name.trim().is_empty() {
                    self.login.error = Some("Type a username.".into());
                    return Task::none();
                }
                if !proto::valid_pin(&pin) {
                    self.login.error = Some("The PIN is 4 to 12 digits.".into());
                    return Task::none();
                }
                let existing = self.find_user(&name);
                if self.login.creating {
                    if existing.is_some() {
                        self.login.error = Some("That username is taken.".into());
                        return Task::none();
                    }
                    if pin != self.login.pin2 {
                        self.login.error = Some("The two PINs don't match.".into());
                        return Task::none();
                    }
                    self.login.busy = true;
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let salt = proto::new_hex(16);
                                let hash = proto::hash_pin(&pin, &salt);
                                (name, salt, hash)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(n, s, h)| Msg::Created(n, s, h),
                    );
                }
                let Some(id) = existing else {
                    self.login.error = Some("No account with that username. Create one instead?".into());
                    return Task::none();
                };
                let Some((salt, want)) = self.pins.get(&id).cloned() else { return Task::none() };
                self.login.busy = true;
                return Task::perform(
                    async move {
                        let ok = tokio::task::spawn_blocking(move || proto::same(&proto::hash_pin(&pin, &salt), &want)).await.unwrap_or(false);
                        if !ok {
                            // Slow down guessing a little more.
                            tokio::time::sleep(Duration::from_millis(800)).await;
                        }
                        (id, ok)
                    },
                    |(id, ok)| Msg::LoginChecked(id, ok),
                );
            }
            Msg::LoginChecked(id, ok) => {
                self.login.busy = false;
                if !ok {
                    self.login.error = Some("Wrong PIN.".into());
                    self.login.pin.clear();
                    return Task::none();
                }
                self.prefs.user_id = id.clone();
                self.prefs.name = self.display_name(&id, "someone");
                save_prefs(&self.prefs);
                self.login = LoginForm::default();
                return Task::batch([self.publish_status(self.prefs.status), self.open_first_channel().unwrap_or_else(Task::none)]);
            }
            Msg::Created(name, salt, hash) => {
                self.login.busy = false;
                if salt.is_empty() {
                    self.login.error = Some("Couldn't create the account.".into());
                    return Task::none();
                }
                if self.find_user(&name).is_some() {
                    self.login.error = Some("That username is taken.".into());
                    return Task::none();
                }
                let id = proto::new_hex(8);
                // Signed in once the registry message comes back.
                self.prefs.user_id = id.clone();
                self.prefs.name = name.clone();
                save_prefs(&self.prefs);
                self.login = LoginForm::default();
                let rec = Record::Register { id, name, salt, pin: hash };
                return self.save_record(self.ids().registry.clone(), None, rec);
            }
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
            Msg::Records(ch, r) => {
                // Ignore answers for a server that was switched away from.
                if ch != self.ids().registry && ch != self.ids().status {
                    return Task::none();
                }
                match r {
                    Ok(ms) => {
                        for m in &ms {
                            self.apply_record(m);
                        }
                        self.records_loaded += 1;
                        if self.registry_ready() && !self.prefs.user_id.is_empty() && !self.names.contains_key(&self.prefs.user_id) {
                            // The saved account isn't in this registry (any more).
                            self.prefs.user_id.clear();
                            save_prefs(&self.prefs);
                        }
                        return self.publish_status(self.prefs.status);
                    }
                    Err(e) => {
                        let which = if ch == self.ids().registry { "registry" } else { "status" };
                        self.error = Some(format!("Couldn't read the {which} channel: {e}"));
                    }
                }
            }
            Msg::RecordSaved(r) => match r {
                Ok(m) => self.apply_record(&m),
                Err(e) => self.error = Some(e),
            },
            Msg::Open(id) => {
                self.settings = None;
                return self.open(id);
            }
            Msg::History(ch, r) => match r {
                Ok(ms) => {
                    let mut lines = Vec::new();
                    for m in &ms {
                        if !self.note_readonly(m) {
                            lines.push(self.line_from(m));
                        }
                    }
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
                if text.is_empty() || self.sending || !self.can_send_here() {
                    return Task::none();
                }
                if text.chars().count() > MAX_LEN {
                    self.error = Some(format!("Messages are limited to {MAX_LEN} characters."));
                    return Task::none();
                }
                self.sending = true;
                if !self.signed_in() {
                    return Task::none();
                }
                let content = proto::chat_content(&self.prefs.name, &self.prefs.user_id, &text);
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
            Msg::OpenSettings => {
                self.settings = Some(SettingsDraft { server: self.ids().category.clone(), name: self.prefs.name.clone() });
            }
            Msg::CloseSettings => self.settings = None,
            Msg::EditServer(v) => {
                if let Some(s) = &mut self.settings {
                    s.server = v.trim().to_owned();
                }
            }
            Msg::EditName(v) => {
                if let Some(s) = &mut self.settings {
                    s.name = v.chars().take(32).collect();
                }
            }
            Msg::SaveName => {
                let Some(s) = &self.settings else { return Task::none() };
                let name = proto::clean_name(&s.name);
                if name == self.prefs.name {
                    return Task::none();
                }
                if self.find_user(&name).is_some_and(|id| id != self.prefs.user_id) {
                    self.error = Some("That username is taken.".into());
                    return Task::none();
                }
                self.prefs.name = name.clone();
                save_prefs(&self.prefs);
                if let Some(s) = &mut self.settings {
                    s.name = name;
                }
                return self.register();
            }
            Msg::DefaultServer => {
                if let Some(s) = &mut self.settings {
                    s.server = proto::CHAT_CATEGORY.into();
                }
            }
            Msg::SetDark(on) => {
                DARK.store(on, std::sync::atomic::Ordering::Relaxed);
                self.prefs.dark = on;
                save_prefs(&self.prefs);
            }
            Msg::SaveSettings => {
                let Some(s) = self.settings.clone() else { return Task::none() };
                if !is_snowflake(&s.server) {
                    self.error = Some("The server ID should be a Discord ID: a long number. Right-click the category in Discord > Copy ID.".into());
                    return Task::none();
                }
                self.settings = None;
                if s.server == self.prefs.ids.category {
                    return Task::none();
                }
                // Switching servers changes which channels show; the people,
                // statuses and roles are shared, so only the chat is reset.
                self.prefs.ids.category = s.server;
                self.prefs.last_channel = None;
                save_prefs(&self.prefs);
                self.channel = None;
                if let Some(t) = self.open_first_channel() {
                    return t;
                }
            }
            Msg::SetRole(target, role) => {
                if self.my_role() != Role::Admin || target == self.prefs.user_id {
                    return Task::none();
                }
                let existing = self.role_records.get(&target).map(|r| r.2.clone());
                let rec = Record::Role { id: target, role, by: self.prefs.user_id.clone() };
                return self.save_record(self.ids().registry.clone(), existing, rec);
            }
            Msg::SignOut => {
                let off = self.publish_status(Status::Offline);
                self.prefs.user_id.clear();
                save_prefs(&self.prefs);
                self.settings = None;
                self.channel = None;
                self.login = LoginForm::default();
                return off;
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
                // Guilds arrive right after this and open a channel.
                self.reset_server_state();
                return self.join_server();
            }
            discord::Event::Guild(g) => {
                self.guilds.insert(g.id.clone(), g);
                if let Some(t) = self.open_first_channel() {
                    return t;
                }
            }
            discord::Event::Message(m) => {
                if m.channel_id == self.ids().registry || m.channel_id == self.ids().status {
                    self.apply_record(&m);
                    return Task::none();
                }
                if self.note_readonly(&m) {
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
                if channel_id == self.ids().registry || channel_id == self.ids().status {
                    // Edits don't always say who wrote the message. The app only
                    // edits the bot's own records, so a known Discord-typed role
                    // command is left alone and anything else is read as a record.
                    if !self.discord_roles.iter().any(|r| r.0 == id) {
                        let author = discord::User { id: self.me_bot.clone().unwrap_or_default(), username: String::new(), global_name: None };
                        self.apply_record(&discord::Message { id, channel_id, author, content, timestamp: String::new() });
                    }
                } else if let Some(l) = self.lines.get_mut(&channel_id).and_then(|v| v.iter_mut().find(|l| l.id == id)) {
                    l.text = proto::parse_chat(&content).map(|(_, _, t)| t.to_owned()).unwrap_or(content);
                }
            }
            discord::Event::Deleted { channel_id, id } => {
                if let Some(list) = self.lines.get_mut(&channel_id) {
                    list.retain(|l| l.id != id);
                }
                if self.readonly.get(&channel_id).is_some_and(|r| r.0 == id) {
                    self.readonly.remove(&channel_id);
                }
                let counts = (self.discord_roles.len(), self.role_records.len());
                self.discord_roles.retain(|r| r.0 != id);
                self.role_records.retain(|_, r| r.2 != id);
                if counts != (self.discord_roles.len(), self.role_records.len()) {
                    self.recompute_roles();
                }
            }
            discord::Event::Lost(e) => self.link = Link::Lost(e),
            discord::Event::Fatal(e) => self.link = Link::Failed(e),
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        let mut subs = vec![window::close_requests().map(Msg::CloseRequested)];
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
        let body = if self.token.is_none() {
            self.token_view()
        } else if !self.registry_ready() {
            self.connecting_view()
        } else if !self.signed_in() {
            self.login_view()
        } else {
            self.chat_view()
        };
        let mut col = column![];
        if let Some(e) = &self.error {
            col = col.push(
                container(
                    row![text(e.as_str()).color(Color::WHITE).width(Length::Fill), button(text("OK").size(13)).padding([2, 10]).style(raised()).on_press(Msg::DismissError)]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                )
                .padding([6, 10])
                .style(|_| container::Style { background: Some(Color::from_rgb(0.7, 0.16, 0.16).into()), ..Default::default() }),
            );
        }
        container(col.push(body))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(chrome().into()), text_color: Some(ink()), ..Default::default() })
            .into()
    }

    fn card<'a>(content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
        container(container(content).padding(24).max_width(420).style(|_| container::Style {
            background: Some(field().into()),
            border: Border { radius: 2.0.into(), width: 1.0, color: edge() },
            ..Default::default()
        }))
        .center(Length::Fill)
        .into()
    }

    fn connecting_view(&self) -> Element<'_, Msg> {
        let status = match &self.link {
            Link::Failed(e) => text(e.clone()).color(hot()),
            Link::Lost(e) => text(format!("Reconnecting ({e})…")).color(muted()),
            _ => text("Connecting to the server…").color(muted()),
        };
        Self::card(column![logo(40.0), text("YapClient2").size(22).font(BOLD), status].spacing(12).align_x(iced::Alignment::Center))
    }

    fn login_view(&self) -> Element<'_, Msg> {
        let f = &self.login;
        let pin_box = |placeholder: &str, value: &str, on: fn(String) -> Msg| text_input(placeholder, value).secure(true).on_input(on).on_submit(Msg::LoginSubmit).padding(8).style(input_style);
        let mut c = column![
            logo(40.0),
            text(if f.creating { "Create an account" } else { "Sign in" }).size(22).font(BOLD),
            text_input("username", &f.name).on_input(Msg::LoginName).on_submit(Msg::LoginSubmit).padding(8).style(input_style),
            pin_box("PIN (4 to 12 digits)", &f.pin, Msg::LoginPin),
        ]
        .spacing(10)
        .align_x(iced::Alignment::Center);
        if f.creating {
            c = c.push(pin_box("PIN again", &f.pin2, Msg::LoginPin2));
        }
        if let Some(e) = &f.error {
            c = c.push(text(e.as_str()).color(hot()));
        }
        let go = button(text(if f.busy { "…" } else if f.creating { "Create account" } else { "Sign in" })).style(choice(true)).padding([4, 16]).on_press_maybe((!f.busy).then_some(Msg::LoginSubmit));
        let switch = button(text(if f.creating { "I already have an account" } else { "Create an account" }).size(13)).style(button::text).on_press(Msg::LoginMode(!f.creating));
        c = c.push(go).push(switch);
        c = c.push(
            text("No Steam, no email, no password: just a username and a PIN. Use a PIN you don't use anywhere else, and 6 or more digits is safer.")
                .size(12)
                .color(muted()),
        );
        Self::card(c)
    }

    fn token_view(&self) -> Element<'_, Msg> {
        Self::card(
            column![
                logo(40.0),
                text("Almost there").size(22).font(BOLD),
                text("This copy of YapClient2 has no bot token yet. Paste it once and it's kept in this computer's keychain.").color(muted()),
                text_input("bot token", &self.token_input).style(input_style).secure(true).on_input(Msg::TokenInput).on_submit(Msg::TokenSave).padding(8),
                button(text("Continue")).style(raised()).padding([4, 14]).on_press(Msg::TokenSave),
            ]
            .spacing(12)
            .align_x(iced::Alignment::Center),
        )
    }

    /// Menu-style strip at the top.
    fn toolbar(&self) -> Element<'_, Msg> {
        let link = match &self.link {
            Link::Online => text("connected").size(12).color(pick(Color::from_rgb(0.12, 0.55, 0.2), Color::from_rgb(0.35, 0.8, 0.45))),
            Link::Connecting => text("connecting…").size(12).color(muted()),
            Link::Lost(e) => text(format!("reconnecting ({e})")).size(12).color(hot()),
            Link::Failed(e) => text(e.clone()).size(12).color(hot()),
        };
        let settings_open = self.settings.is_some();
        container(
            row![
                logo(18.0),
                text("YapClient2").font(BOLD).size(13),
                space().width(10),
                button(text("Settings").size(13)).padding([2, 8]).style(menu(settings_open)).on_press(if settings_open { Msg::CloseSettings } else { Msg::OpenSettings }),
                space().width(Length::Fill),
                link,
                text("Status").size(12).color(muted()),
                pick_list(Status::PICKABLE, Some(self.prefs.status), Msg::SetStatus).padding([1, 6]).text_size(12),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        )
        .padding([3, 8])
        .into()
    }

    /// Left: the server and its channels, as a tree.
    fn tree(&self) -> Element<'_, Msg> {
        let mut t = column![text(format!("▾ {}", self.server_name())).font(BOLD).size(13)].spacing(1);
        let chans = self.chat_channels();
        if chans.is_empty() {
            t = t.push(text("   no channels yet").size(12).color(muted()));
        }
        for c in chans {
            let selected = self.channel.as_deref() == Some(c.id.as_str()) && self.settings.is_none();
            let unread = self.unread.get(&c.id).copied().unwrap_or(0);
            let ro = if self.is_readonly(&c.id) { " (ro)" } else { "" };
            let label = format!("#{}{ro}", c.name.as_deref().unwrap_or("?"));
            let (fg, bg) = if selected {
                (Color::WHITE, SELECT)
            } else if unread > 0 {
                (hot(), field())
            } else {
                (ink(), field())
            };
            let mut line = row![text(label).size(13).color(fg).font(if unread > 0 && !selected { BOLD } else { Font::DEFAULT })].spacing(4);
            if unread > 0 && !selected {
                line = line.push(text(format!("({unread})")).size(12).color(hot()));
            }
            t = t.push(row![space().width(14), button(line).padding([1, 4]).width(Length::Fill).style(flat(bg, fg)).on_press(Msg::Open(c.id.clone()))]);
        }
        panel(scrollable(t).height(Length::Fill), 170.0)
    }

    /// Right: who's here, IRC style.
    fn users(&self) -> Element<'_, Msg> {
        let mut people: Vec<(String, Status, Role)> = self.names.keys().map(|id| (id.clone(), self.status_of(id), self.role_of(id))).collect();
        if !people.iter().any(|(id, ..)| id == &self.prefs.user_id) {
            people.push((self.prefs.user_id.clone(), self.prefs.status, self.my_role()));
        }
        for p in &mut people {
            if p.0 == self.prefs.user_id {
                p.1 = self.prefs.status;
            }
        }
        people.sort_by_key(|(id, s, r)| (*s == Status::Offline, std::cmp::Reverse(*r), self.display_name(id, "").to_lowercase()));
        let ops = people.iter().filter(|p| p.2 >= Role::Moderator).count();
        let online = people.iter().filter(|p| p.1 != Status::Offline).count();
        let mut list = column![].spacing(2);
        for (id, s, r) in &people {
            let name = if id == &self.prefs.user_id { self.prefs.name.clone() } else { self.display_name(id, "someone") };
            let color = if *s == Status::Offline { muted() } else { role_color(*r, dark()).unwrap_or(ink()) };
            list = list.push(row![dot(*s), text(format!("{}{name}", r.prefix())).size(13).color(color)].spacing(6).align_y(iced::Alignment::Center));
        }
        let head = container(text(format!("{ops} ops, {online} online")).size(12)).padding([3, 6]).width(Length::Fill).style(|_| container::Style {
            background: Some(chrome().into()),
            border: Border { width: 1.0, color: edge(), radius: 0.0.into() },
            ..Default::default()
        });
        column![head, space().height(4), panel(scrollable(list).height(Length::Fill), 170.0)].width(170).into()
    }

    fn chat_view(&self) -> Element<'_, Msg> {
        let center: Element<'_, Msg> = if self.settings.is_some() { self.settings_view() } else { self.log_view() };
        let main = row![self.tree(), center, self.users()].spacing(4).height(Length::Fill);

        // Bottom: your nick, then the input.
        let readonly = !self.can_send_here();
        let placeholder = if readonly && self.channel.is_some() {
            "This channel is read-only".to_owned()
        } else {
            self.channel_name().map(|c| format!("Message #{c}")).unwrap_or_else(|| "…".into())
        };
        let mut input = text_input(&placeholder, if readonly { "" } else { &self.draft }).id(Id::new(INPUT)).padding([4, 6]).size(13).font(MONO).width(Length::Fill).style(input_style);
        if !readonly && self.settings.is_none() {
            input = input.on_input(Msg::Draft).on_submit(Msg::Send);
        }
        let nick = container(text(self.prefs.name.clone()).size(13).font(MONO_BOLD).color(role_color(self.my_role(), dark()).unwrap_or(ink()))).padding([4, 8]).style(|_| container::Style {
            background: Some(field().into()),
            border: Border { width: 1.0, color: edge(), radius: 0.0.into() },
            ..Default::default()
        });
        let bottom = row![space().width(170), nick, input, space().width(170)].spacing(4).align_y(iced::Alignment::Center);

        column![self.toolbar(), container(column![main, bottom].spacing(4)).padding([0, 4]).height(Length::Fill), space().height(4)].into()
    }

    /// The chat log: black, monospace, `[time]  nick | text`.
    fn log_view(&self) -> Element<'_, Msg> {
        let mut log = column![].spacing(3).padding([6, 8]);
        if let Some(ch) = &self.channel {
            if self.is_readonly(ch) {
                log = log.push(system_line("This channel is read-only. Only Moderators and Administrators can write here."));
            }
            let lines = self.lines.get(ch).map(Vec::as_slice).unwrap_or(&[]);
            if lines.is_empty() && self.loaded.get(ch).copied().unwrap_or(false) {
                log = log.push(system_line("No messages yet."));
            }
            for l in lines {
                let (name, color) = match &l.user {
                    Some(id) => {
                        let r = self.role_of(id);
                        (format!("{}{}", r.prefix(), self.display_name(id, &l.name)), role_color(r, true).unwrap_or_else(|| nick_color(id)))
                    }
                    None => (format!("~{}", l.name), LOG_DIM),
                };
                log = log.push(
                    row![
                        text(format!("[{}]", l.time)).font(MONO).size(13).color(LOG_DIM).width(62),
                        text(name).font(MONO_BOLD).size(13).color(color).width(130).align_x(iced::alignment::Horizontal::Right),
                        container(space().width(1).height(16)).style(|_| container::Style { background: Some(Color::from_rgb(0.3, 0.3, 0.34).into()), ..Default::default() }),
                        text(l.text.as_str()).font(MONO).size(13).color(LOG_TEXT).width(Length::Fill),
                    ]
                    .spacing(8),
                );
            }
        } else {
            log = log.push(system_line(match self.link {
                Link::Online => "Pick a channel on the left.",
                _ => "Connecting to the server…",
            }));
        }
        container(scrollable(log).id(Id::new(LOG)).height(Length::Fill).width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(LOG_BG.into()), border: Border { width: 1.0, color: edge(), radius: 0.0.into() }, ..Default::default() })
            .into()
    }

    fn settings_view(&self) -> Element<'_, Msg> {
        let Some(s) = &self.settings else { return space().into() };
        let server = column![
            text("Server").size(16).font(BOLD),
            text("To join another server, paste its server ID.").size(12).color(muted()),
            text("Server ID").font(BOLD).size(13),
            text_input("", &s.server).on_input(Msg::EditServer).on_submit(Msg::SaveSettings).padding([4, 6]).size(13).font(MONO).style(input_style),
            row![
                button(text("Save and join").size(13)).padding([3, 12]).style(raised()).on_press(Msg::SaveSettings),
                button(text("Reset to default").size(13)).padding([3, 12]).style(raised()).on_press(Msg::DefaultServer),
            ]
            .spacing(6),
        ]
        .spacing(8);

        let profile = column![
            text("Your name").size(16).font(BOLD),
            text("Your username. Others see it next to your messages.").size(12).color(muted()),
            row![
                text_input("", &s.name).on_input(Msg::EditName).on_submit(Msg::SaveName).padding([4, 6]).size(13).style(input_style),
                button(text("Save").size(13)).padding([3, 12]).style(raised()).on_press(Msg::SaveName),
            ]
            .spacing(6),
        ]
        .spacing(8);

        let appearance = column![
            text("Appearance").size(16).font(BOLD),
            row![
                button(text("Light").size(13)).padding([3, 12]).style(choice(!dark())).on_press(Msg::SetDark(false)),
                button(text("Dark").size(13)).padding([3, 12]).style(choice(dark())).on_press(Msg::SetDark(true)),
            ]
            .spacing(6),
        ]
        .spacing(8);

        let admin = self.my_role() == Role::Admin;
        let mut accounts = column![
            text("Accounts").size(16).font(BOLD),
            text(if admin {
                "You're an Administrator, so you can change other people's roles."
            } else {
                "Only Administrators can change roles. The first one is made from Discord itself: post --admin <username> in the registry channel."
            })
            .size(12)
            .color(muted()),
        ]
        .spacing(6);
        let mut people: Vec<(&String, &String)> = self.names.iter().map(|(id, (n, _))| (id, n)).collect();
        people.sort_by_key(|(_, n)| n.to_lowercase());
        for (id, name) in people {
            let role = self.role_of(id);
            let me = id == &self.prefs.user_id;
            let picker: Element<'_, Msg> = if admin && !me {
                let target = id.clone();
                pick_list(Role::ALL, Some(role), move |r| Msg::SetRole(target.clone(), r)).padding([1, 6]).text_size(12).into()
            } else {
                text(role.to_string()).size(12).color(role_color(role, dark()).unwrap_or(muted())).into()
            };
            accounts = accounts.push(
                row![
                    text(if me { format!("{name} (you)") } else { name.clone() }).size(13).font(BOLD).color(role_color(role, dark()).unwrap_or(ink())).width(Length::Fill),
                    text(id.as_str()).size(11).font(MONO).color(muted()),
                    picker,
                ]
                .spacing(10)
                .align_y(iced::Alignment::Center),
            );
        }
        accounts = accounts.push(space().height(10)).push(
            row![
                text(format!("Signed in as {}", self.prefs.name)).size(12).color(muted()).width(Length::Fill),
                button(text("Sign out").size(13)).padding([3, 12]).style(raised()).on_press(Msg::SignOut),
            ]
            .align_y(iced::Alignment::Center),
        );

        container(scrollable(container(column![profile, rule::horizontal(1), server, rule::horizontal(1), appearance, rule::horizontal(1), accounts, button(text("Close").size(13)).padding([3, 12]).style(raised()).on_press(Msg::CloseSettings)].spacing(16)).padding(16).max_width(640)).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(field().into()), border: Border { width: 1.0, color: edge(), radius: 0.0.into() }, ..Default::default() })
            .into()
    }
}

fn panel<'a>(content: impl Into<Element<'a, Msg>>, width: f32) -> Element<'a, Msg> {
    container(content)
        .width(width)
        .height(Length::Fill)
        .padding(4)
        .style(|_| container::Style { background: Some(field().into()), border: Border { width: 1.0, color: edge(), radius: 0.0.into() }, ..Default::default() })
        .into()
}

fn system_line<'a>(s: &'a str) -> Element<'a, Msg> {
    row![text("*").font(MONO_BOLD).size(13).color(LOG_DIM).width(62), text(s).font(MONO).size(13).color(LOG_DIM)].spacing(8).into()
}

/// Supporter blue, Moderator green, Administrator red. `on_dark` for the log.
fn role_color(r: Role, on_dark: bool) -> Option<Color> {
    Some(match (r, on_dark) {
        (Role::Member, _) => return None,
        (Role::Supporter, true) => Color::from_rgb(0.4, 0.6, 1.0),
        (Role::Supporter, false) => Color::from_rgb(0.12, 0.38, 0.85),
        (Role::Moderator, true) => Color::from_rgb(0.3, 0.85, 0.4),
        (Role::Moderator, false) => Color::from_rgb(0.08, 0.55, 0.18),
        (Role::Admin, true) => Color::from_rgb(1.0, 0.35, 0.35),
        (Role::Admin, false) => Color::from_rgb(0.8, 0.12, 0.12),
    })
}

/// Classic IRC nick colors for people without a role (no red, green or blue,
/// so they can't be mistaken for one).
fn nick_color(key: &str) -> Color {
    const P: [Color; 6] = [
        Color::from_rgb(0.85, 0.65, 1.0),
        Color::from_rgb(1.0, 0.82, 0.4),
        Color::from_rgb(0.5, 0.86, 1.0),
        Color::from_rgb(1.0, 0.62, 0.26),
        Color::from_rgb(0.97, 0.56, 0.7),
        Color::from_rgb(0.8, 0.8, 0.8),
    ];
    let mut h: u32 = 2166136261;
    for b in key.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    P[(h % P.len() as u32) as usize]
}

fn input_style(t: &Theme, s: text_input::Status) -> text_input::Style {
    let mut st = text_input::default(t, s);
    st.background = field().into();
    st.value = ink();
    st.placeholder = muted();
    st.border = Border { radius: 0.0.into(), width: 1.0, color: if matches!(s, text_input::Status::Focused { .. }) { SELECT } else { edge() } };
    st
}

/// One of a set of options, like Light / Dark.
fn choice(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, st| {
        if on {
            button::Style { background: Some(Background::Color(SELECT)), text_color: Color::WHITE, border: Border { width: 1.0, color: SELECT, radius: 2.0.into() }, ..Default::default() }
        } else {
            raised()(t, st)
        }
    }
}

/// A plain flat button: list rows and the like.
fn flat(bg: Color, fg: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, st| {
        let bg = match st {
            button::Status::Hovered if bg == field() => hover(),
            _ => bg,
        };
        button::Style { background: Some(Background::Color(bg)), text_color: fg, border: Border::default(), ..Default::default() }
    }
}

/// Menu bar item.
fn menu(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, st| {
        let hot = open || matches!(st, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hot.then_some(Background::Color(SELECT)),
            text_color: if hot { Color::WHITE } else { ink() },
            border: Border::default(),
            ..Default::default()
        }
    }
}

/// An old-school raised push button.
fn raised() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, st| {
        let bg = match (st, dark()) {
            (button::Status::Hovered, false) => Color::from_rgb(0.97, 0.97, 0.98),
            (button::Status::Pressed, false) => Color::from_rgb(0.85, 0.85, 0.87),
            (_, false) => Color::from_rgb(0.93, 0.93, 0.94),
            (button::Status::Hovered, true) => Color::from_rgb(0.26, 0.27, 0.31),
            (button::Status::Pressed, true) => Color::from_rgb(0.16, 0.16, 0.19),
            (_, true) => Color::from_rgb(0.21, 0.215, 0.245),
        };
        button::Style { background: Some(Background::Color(bg)), text_color: ink(), border: Border { width: 1.0, color: edge(), radius: 2.0.into() }, ..Default::default() }
    }
}

fn dot<'a>(s: Status) -> Element<'a, Msg> {
    let c = match s {
        Status::Online => Color::from_rgb(0.15, 0.7, 0.35),
        Status::Away => Color::from_rgb(0.9, 0.65, 0.15),
        Status::Dnd => Color::from_rgb(0.85, 0.2, 0.2),
        Status::Offline => Color::from_rgb(0.65, 0.65, 0.68),
    };
    container(space().width(8).height(8)).style(move |_| container::Style { background: Some(c.into()), border: border::rounded(4), ..Default::default() }).into()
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
