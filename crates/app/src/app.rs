//! Application state machine (Elm architecture): state, messages, update.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::widget::{image, svg, text_editor};
use iced::{event, keyboard, mouse, time, window, Event, Subscription, Task};
use kordus_api::http::{KordusHttp, SessionCheck};
use kordus_api::socket::{self, Command, Event as SockEvent, ProfileField, SocketConfig, SocketHandle};
use kordus_api::*;
#[allow(unused_imports)]
use std::result::Result;
use kordus_auth::steam::KordusLogin;
use kordus_auth::{CredentialStore, KeyringStore, PollStatus, QrChallenge, Secret, SteamQrLogin, VaultError};
use kordus_storage::{AccountRecord, Preferences, Snapshot, Store};
use tracing::{error, info, warn};

use crate::assets::{self, AssetBytes, Paths};
use crate::chat::{ChatModel, PAGE_SIZE};
use crate::imgur;
use crate::sound::{self, Sfx};
use crate::tray::{self, TrayAction};

/// Commands handled by this app (not sent to the server). IRC-style.
pub const LOCAL_COMMANDS: [(&str, &str, &str); 10] = [
    ("join", "(room)", "Switch to a room by name"),
    ("whois", "(user)", "Show someone's profile"),
    ("nick", "(name)", "Change your name"),
    ("clear", "", "Clear this room's messages on your screen"),
    ("ignore", "(user)", "Hide someone's messages on this device"),
    ("unignore", "(user)", "Show someone's messages again"),
    ("highlight", "[word]", "Add or remove a highlight word, or list them"),
    ("dnd", "", "Do not disturb"),
    ("online", "", "Turn Do not disturb off"),
    ("ignored", "", "List ignored users"),
];

/// Away after 15 minutes without input (web client: `getActivity`).
const AWAY_AFTER: Duration = Duration::from_secs(15 * 60);
/// An unfocused window counts as 10 extra idle minutes (web: `document.hidden`).
const HIDDEN_PENALTY: Duration = Duration::from_secs(10 * 60);

pub struct App {
    pub store: Arc<Mutex<Store>>,
    pub vault: Arc<dyn CredentialStore>,
    pub http: reqwest::Client,
    pub paths: Paths,
    pub accounts: Vec<AccountRecord>,
    pub screen: Screen,
    pub assets: Assets,
    pub app_prefs: Preferences,
    pub focused: bool,
    pub last_activity: Instant,
    pub shift: bool,
    pub avatars: HashMap<String, Option<image::Handle>>,
    pub toast: Option<String>,
    pub sound: sound::Player,
    /// imgur previews by direct image URL.
    pub embeds: HashMap<String, imgur::State>,
    /// A tray icon exists, so closing the window hides it instead of quitting.
    pub tray: bool,
    pub hidden: bool,
    /// The main window, once the boot screen is done.
    pub main_window: Option<window::Id>,
    /// Boot screen window and when it opened.
    pub splash: Option<(window::Id, Instant)>,
    /// Pop-up notification windows, oldest first.
    pub popups: Vec<Popup>,
    pub maximized: bool,
    /// What the boot screen says it is doing.
    pub boot_status: String,
    img_http: reqwest::Client,
    next_gen: u64,
}

#[derive(Default)]
pub struct Assets {
    pub bank: Option<&'static str>,
    pub logo: Option<svg::Handle>,
    pub banner: Option<image::Handle>,
    pub steam_button: Option<image::Handle>,
    pub games: HashMap<i64, image::Handle>,
    /// The app logo (tray icon art), for the title bar, boot screen and pop-ups.
    pub app_icon: Option<image::Handle>,
}

pub enum Screen {
    Loading,
    Accounts,
    Login(LoginState),
    Chat(Box<Session>),
    Declined,
}

pub struct LoginState {
    pub gen: u64,
    pub flow: Option<Arc<SteamQrLogin>>,
    pub challenge: Option<QrChallenge>,
    pub qr: Option<iced::widget::qr_code::Data>,
    pub phase: LoginPhase,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoginPhase {
    Idle,
    Starting,
    Scanning,
    Finishing(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Conn {
    Checking,
    Connecting(u32),
    Connected,
    Retrying { reason: String, at: Instant, retry_in: Duration },
    Failed(String),
}

pub struct Session {
    pub gen: u64,
    pub account: UserId,
    pub cookie: Secret,
    pub model: ChatModel,
    pub socket: Option<SocketHandle>,
    pub conn: Conn,
    pub composer: text_editor::Content,
    pub dialog: Option<Dialog>,
    pub hovered: Option<usize>,
    pub sent_status: Option<Presence>,
    pub prefs: Preferences,
    pub online_since: Instant,
    pub dirty: bool,
    pub requested_profiles: HashSet<UserId>,
    pub picker: Option<Picker>,
    /// Messages sent this session, for Up/Down recall (newest last).
    pub sent: Vec<String>,
    pub history_pos: Option<usize>,
    pub highlight_input: String,
}

/// A pop-up notification window.
#[derive(Debug, Clone)]
pub struct Popup {
    pub id: window::Id,
    /// Sender's name (bold first line).
    pub title: String,
    /// Small text after the name, e.g. "pinged you in hall".
    pub context: String,
    pub color: Option<String>,
    pub avatar: Option<String>,
    #[allow(dead_code)]
    pub ping: bool,
    pub body: String,
    pub room: Option<RoomId>,
    pub born: Instant,
    pub slot: usize,
}

/// Who a pop-up is about.
pub struct PopupFrom {
    pub name: String,
    pub context: String,
    pub color: Option<String>,
    pub avatar: Option<String>,
    #[allow(dead_code)]
    pub ping: bool,
}

/// Emoji picker state: selected group, or a search.
#[derive(Debug, Clone, Default)]
pub struct Picker {
    pub group: usize,
    pub query: String,
}

pub enum Dialog {
    Settings,
    Profile { name: String, bio: text_editor::Content, original_bio: String, confirm_name: Option<String> },
    Color { choices: Vec<(f32, f32, f32)>, hovered: Option<usize> },
    Popup(UserId),
    Report { msg: Message, reason: text_editor::Content, error: bool },
    ConfirmDelete(MessageId),
    DeleteAccount { phase: DeletePhase },
    Rules,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeletePhase {
    Ask,
    Deleting { gamble: bool },
}

#[derive(Debug, Clone)]
pub enum Msg {
    // startup / assets
    AssetsLoaded(Arc<AssetBytes>),
    FontLoaded(Option<&'static str>),
    Avatar(String, Option<Arc<Vec<u8>>>),
    // accounts
    OpenAccount(UserId),
    RemoveAccount(UserId),
    ShowAccounts,
    Restored(u64, UserId, Result<(Secret, Arc<Snapshot>), String>),
    SessionChecked(u64, Result<SessionCheck, String>, bool),
    // login
    StartLogin,
    StartLoginNew,
    CancelLogin,
    QrReady(u64, Result<QrChallenge, String>),
    Polled(u64, Result<PollStatus, String>),
    LoginDone(u64, Result<KordusLogin, String>),
    Saved(u64, Result<KordusLogin, String>),
    // socket
    Socket(u64, SockEvent),
    Reconnect,
    // chat
    SwitchRoom(RoomId),
    Hover(Option<usize>),
    LoadOlder,
    Scrolled(iced::widget::scrollable::Viewport),
    Compose(text_editor::Action),
    Send,
    CompleteCommand(String),
    TabComplete,
    FormatSelection(&'static str),
    ShowProfile(UserId),
    AskDelete(MessageId),
    ConfirmDelete(MessageId),
    AskReport(Message),
    ReportReason(text_editor::Action),
    SendReport,
    // dialogs
    CloseDialog,
    OpenSettings,
    OpenProfile,
    Toggle4by3(bool),
    Takeout,
    TakeoutDone(Result<String, String>),
    AskDeleteAccount,
    DeleteAccount(bool),
    DeleteAccountNow(u64, bool),
    ProfileName(String),
    SubmitName,
    ConfirmName(bool),
    ProfileBio(text_editor::Action),
    OpenColors,
    HoverColor(Option<usize>),
    PickColor(usize),
    AcceptRules(bool),
    OpenUrl(String),
    Logout,
    LoggedOut,
    // environment
    Activity,
    Focus(window::Id, bool),
    Shift(bool),
    Tick,
    PresenceTick,
    SaveTick,
    CloseRequested(window::Id),
    Saved_,
    DismissToast,
    // round 3: windows
    SplashTick,
    CloseMain,
    MainOpened,
    PopupClicked(window::Id),
    PopupClose(window::Id),
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowResize(window::Direction),
    ToggleTitlebar(bool),
    ToggleNotifyPings(bool),
    ToggleNotifyAll(bool),
    ToggleTimestamps(bool),
    HighlightInput(String),
    AddHighlight,
    RemoveHighlight(String),
    Unignore(UserId),
    HistoryPrev,
    HistoryNext,
    // round 2: status, sounds, tray, embeds, emoji
    Tray(TrayAction),
    SetDnd(bool),
    ToggleSfx(bool),
    ToggleSfxInc(bool),
    SfxVolume(u8),
    SfxVolumeDone,
    ToggleEmbeds(bool),
    Embed(String, imgur::State),
    ToggleEmojiPicker,
    EmojiGroup(usize),
    EmojiQuery(String),
    InsertEmoji(&'static str),
    Noop,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl App {
    pub fn boot() -> (Self, Task<Msg>) {
        let paths = Paths::discover();
        let store = match Store::open(&paths.database()) {
            Ok(s) => s,
            Err(e) => {
                error!(error = %e, "database unavailable, using memory");
                Store::in_memory().expect("in-memory sqlite")
            }
        };
        let accounts = store.accounts().unwrap_or_default();
        let active = store.active_account().ok().flatten();
        let app_prefs = store.preferences(0).unwrap_or_default();
        let http = kordus_api::http::client();
        let (player, load_sounds) = sound::Player::start(http.clone(), paths.cache.join("audio"));
        let tray = tray::install(app_prefs.dnd);
        let mut app = App {
            store: Arc::new(Mutex::new(store)),
            vault: Arc::new(KeyringStore),
            http: http.clone(),
            paths: paths.clone(),
            accounts,
            screen: Screen::Loading,
            assets: Assets::default(),
            app_prefs,
            focused: true,
            last_activity: Instant::now(),
            shift: false,
            avatars: HashMap::new(),
            toast: None,
            sound: player,
            embeds: HashMap::new(),
            tray,
            hidden: false,
            main_window: None,
            splash: None,
            popups: Vec::new(),
            maximized: false,
            boot_status: "Starting…".into(),
            img_http: reqwest::Client::builder()
                .user_agent(kordus_api::USER_AGENT)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            next_gen: 1,
        };
        let load_assets = Task::perform(assets::load_static(http, paths), |a| Msg::AssetsLoaded(Arc::new(a)));
        let next = match active.and_then(|id| app.accounts.iter().find(|a| a.id == id && a.session_valid)).map(|a| a.id) {
            Some(id) => app.open_account(id),
            None if app.accounts.is_empty() => {
                app.screen = Screen::Login(app.new_login(None));
                Task::none()
            }
            None => {
                app.screen = Screen::Accounts;
                Task::none()
            }
        };
        #[cfg(feature = "preview")]
        if std::env::var_os("KORDUS_PREVIEW").is_some() {
            app.screen = Screen::Chat(Box::new(crate::preview::session()));
            app.embeds.extend(crate::preview::embeds());
            if std::env::var_os("KORDUS_PREVIEW_DIALOG").is_some() {
                if let Screen::Chat(s) = &mut app.screen {
                    s.dialog = Some(Dialog::Popup(1));
                }
            }
        }
        let avatar_tasks = app.fetch_account_avatars();
        app.assets.app_icon = tray::logo_rgba(128).map(|px| image::Handle::from_rgba(128, 128, px));
        let first_window = if cfg!(feature = "preview") && std::env::var_os("KORDUS_PREVIEW").is_some() && std::env::var_os("KORDUS_PREVIEW_SPLASH").is_none() {
            app.open_main()
        } else {
            let (id, open) = window::open(crate::windows::splash());
            app.splash = Some((id, Instant::now()));
            open.map(|_| Msg::Noop)
        };
        #[cfg(feature = "preview")]
        let first_window = if std::env::var_os("KORDUS_PREVIEW_POPUP").is_some() {
            let from = PopupFrom { name: "bravo".into(), context: "pinged you in hall".into(), color: Some("#38fa97".into()), avatar: None, ping: true };
            let p = app.popup(from, "@native_tester look at this 🔥 it's the new tower record".into(), Some(30));
            Task::batch([first_window, p])
        } else {
            first_window
        };
        (app, Task::batch([first_window, load_assets, next, avatar_tasks, Task::perform(load_sounds, |_| Msg::Noop)]))
    }

    fn gen(&mut self) -> u64 {
        self.next_gen += 1;
        self.next_gen
    }

    fn new_login(&mut self, reason: Option<String>) -> LoginState {
        LoginState { gen: self.gen(), flow: None, challenge: None, qr: None, phase: LoginPhase::Idle, reason }
    }

    pub fn title(&self, id: window::Id) -> String {
        if self.splash.is_some_and(|(w, _)| w == id) {
            return "Kordus".into();
        }
        if let Some(p) = self.popups.iter().find(|p| p.id == id) {
            return p.title.clone();
        }
        if let Screen::Chat(s) = &self.screen {
            let unread = s.model.total_unread();
            if !self.focused && unread > 0 {
                return format!("({}{}) Kordus Client", unread, if s.model.any_mentions() { "!" } else { "" });
            }
        }
        "Kordus Client".into()
    }

    fn refresh_accounts(&mut self) {
        if let Ok(store) = self.store.lock() {
            self.accounts = store.accounts().unwrap_or_default();
        }
    }

    fn with_store<T>(&self, f: impl FnOnce(&mut Store) -> kordus_storage::Result<T>) -> Option<T> {
        let mut guard = self.store.lock().ok()?;
        match f(&mut guard) {
            Ok(v) => Some(v),
            Err(e) => {
                warn!(error = %e, "storage error");
                None
            }
        }
    }

    // ---- account lifecycle ----------------------------------------------

    fn open_account(&mut self, id: UserId) -> Task<Msg> {
        let save = self.save_snapshot_task();
        self.stop_session();
        let gen = self.gen();
        self.screen = Screen::Loading;
        let vault = self.vault.clone();
        let store = self.store.clone();
        let restore = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let cookie = vault.load(id).map_err(|e| match e {
                        VaultError::NotFound => "no saved session".to_owned(),
                        other => other.to_string(),
                    })?;
                    let snap = store.lock().map_err(err)?.load_snapshot(id).unwrap_or_default();
                    Ok((cookie, Arc::new(snap)))
                })
                .await
                .map_err(err)?
            },
            move |r| Msg::Restored(gen, id, r),
        );
        Task::batch([save, restore])
    }

    fn stop_session(&mut self) {
        if let Screen::Chat(s) = &self.screen {
            if let Some(sock) = &s.socket {
                sock.send(Command::Shutdown);
            }
        }
    }

    fn start_session(&mut self, gen: u64, account: UserId, cookie: Secret, me: Me, snapshot: Option<Arc<Snapshot>>) -> Task<Msg> {
        let mut model = ChatModel::new(me);
        if let Some(snap) = snapshot {
            model.load_cache((*snap).clone());
        }
        let prefs = self.with_store(|s| s.preferences(account)).unwrap_or_default();
        if let Some(room) = model.apply_rooms(model.rooms.values().map(|r| r.room.clone()).collect(), prefs.last_room) {
            model.switch_room(room);
        }
        self.with_store(|s| {
            s.set_active_account(Some(account))?;
            s.touch_account(account)
        });
        let check_cookie = cookie.expose().to_owned();
        self.screen = Screen::Chat(Box::new(Session {
            gen,
            account,
            cookie,
            model,
            socket: None,
            conn: Conn::Checking,
            composer: text_editor::Content::new(),
            dialog: None,
            hovered: None,
            sent_status: None,
            prefs,
            online_since: Instant::now(),
            dirty: false,
            requested_profiles: HashSet::new(),
            picker: None,
            sent: Vec::new(),
            history_pos: None,
            highlight_input: String::new(),
        }));
        let client = self.http.clone();
        Task::perform(
            async move {
                let mut http = KordusHttp::new(client, check_cookie);
                match http.check_session().await {
                    Ok(c) => (Ok(c), false),
                    Err(ApiError::SessionExpired) => (Err("expired".to_owned()), true),
                    Err(e) => (Err(e.to_string()), false),
                }
            },
            move |(r, expired)| Msg::SessionChecked(gen, r, expired),
        )
    }

    fn connect_socket(&mut self) -> Task<Msg> {
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        if let Some(old) = s.socket.take() {
            old.send(Command::Shutdown);
        }
        let gen = s.gen;
        let (handle, rx, worker) = socket::connect(SocketConfig::kordus(s.cookie.expose().to_owned()));
        s.socket = Some(handle);
        s.conn = Conn::Connecting(1);
        if let Some(room) = s.model.current {
            s.socket.as_ref().unwrap().send(Command::RoomChange(room));
        }
        let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) });
        Task::batch([Task::perform(worker, |_| Msg::Noop), Task::run(stream, move |e| Msg::Socket(gen, e))])
    }

    fn session_expired(&mut self, account: UserId) -> Task<Msg> {
        warn!(account, "session expired");
        let vault = self.vault.clone();
        let _ = vault.delete(account);
        self.with_store(|s| s.set_session_valid(account, false));
        self.refresh_accounts();
        let name = self.accounts.iter().find(|a| a.id == account).map(|a| a.name.clone()).unwrap_or_default();
        self.stop_session();
        let login = self.new_login(Some(format!("The session for {name} has expired. Sign in again to continue.")));
        self.screen = Screen::Login(login);
        Task::none()
    }

    fn save_snapshot_task(&mut self) -> Task<Msg> {
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        if !s.model.history_received || !s.dirty {
            return Task::none();
        }
        s.dirty = false;
        let account = s.account;
        let rooms: Vec<Room> = s.model.rooms.values().map(|r| r.room.clone()).collect();
        let messages = s.model.server_messages();
        let profiles = s.model.cacheable_profiles();
        let store = self.store.clone();
        Task::perform(
            async move {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(mut st) = store.lock() {
                        if let Err(e) = st.save_snapshot(account, &rooms, &messages, &profiles) {
                            warn!(error = %e, "could not save cache");
                        }
                    }
                })
                .await;
            },
            |_| Msg::Saved_,
        )
    }

    fn fetch_account_avatars(&mut self) -> Task<Msg> {
        let hashes: Vec<String> = self.accounts.iter().filter_map(|a| a.pfphash.clone()).collect();
        Task::batch(hashes.into_iter().map(|h| self.fetch_avatar(h)))
    }

    fn fetch_avatar(&mut self, hash: String) -> Task<Msg> {
        if self.avatars.contains_key(&hash) {
            return Task::none();
        }
        self.avatars.insert(hash.clone(), None);
        let (client, paths) = (reqwest::Client::new(), self.paths.clone());
        Task::perform(assets::avatar(client, paths, hash.clone()), move |b| Msg::Avatar(hash.clone(), b.map(Arc::new)))
    }

    /// Avatars and full profiles needed for what is on screen.
    fn fetch_visible(&mut self) -> Task<Msg> {
        let Screen::Chat(s) = &self.screen else { return Task::none() };
        let mut hashes: Vec<String> = Vec::new();
        if let Some(room) = s.model.current {
            hashes.extend(s.model.users_in(room).iter().filter_map(|p| p.user.pfphash.clone()));
        }
        if let Some(Dialog::Popup(id)) = &s.dialog {
            hashes.extend(s.model.profiles.get(id).and_then(|p| p.user.pfphash.clone()));
        }
        if let Some(Dialog::Profile { .. }) = &s.dialog {
            hashes.extend(s.model.profiles.get(&s.account).and_then(|p| p.user.pfphash.clone()));
        }
        let mut images: Vec<String> = Vec::new();
        if self.app_prefs.embeds {
            for cm in s.model.visible().0 {
                for e in imgur::find(&cm.msg.text) {
                    if !self.embeds.contains_key(&e.image) && !images.contains(&e.image) {
                        images.push(e.image);
                    }
                }
            }
        }
        let mut tasks: Vec<Task<Msg>> = hashes.into_iter().map(|h| self.fetch_avatar(h)).collect();
        for url in images {
            self.embeds.insert(url.clone(), imgur::State::Loading);
            let client = self.img_http.clone();
            tasks.push(Task::perform(imgur::fetch(client, url.clone()), move |st| Msg::Embed(url.clone(), st)));
        }
        Task::batch(tasks)
    }

    /// Plays a sound effect, honouring the sound settings and Do not disturb
    /// (web `playSound`: incoming sounds can be muted separately).
    fn play(&self, sfx: Sfx) {
        let p = &self.app_prefs;
        if !p.sfx || (sfx.incoming() && (!p.sfxinc || p.dnd)) {
            return;
        }
        self.sound.play(sfx, p.sfxvol);
    }

    fn set_dnd(&mut self, dnd: bool) {
        self.app_prefs.dnd = dnd;
        tray::set_dnd(dnd);
        tray::set_tooltip(if dnd { "Kordus (Do not disturb)" } else { "Kordus" });
        let p = self.app_prefs.clone();
        self.with_store(|st| st.set_preferences(0, &p));
    }

    fn save_app_prefs(&mut self) {
        let p = self.app_prefs.clone();
        self.with_store(|st| st.set_preferences(0, &p));
    }

    fn show_window(&mut self) -> Task<Msg> {
        self.hidden = false;
        match self.main_window {
            Some(id) => Task::batch([window::set_mode(id, window::Mode::Windowed), window::minimize(id, false), window::gain_focus(id)]),
            None if self.splash.is_some() => Task::none(),
            None => self.open_main(),
        }
    }

    fn open_main(&mut self) -> Task<Msg> {
        let (id, open) = window::open(crate::windows::main(self.app_prefs.custom_titlebar));
        self.main_window = Some(id);
        self.focused = true;
        open.map(|_| Msg::MainOpened)
    }

    /// The boot screen stays until the chat is ready (history received),
    /// sign-in is needed, the connection failed, or 12 s passed.
    fn boot_ready(&mut self) -> bool {
        let Some((_, since)) = self.splash else { return false };
        let elapsed = since.elapsed();
        if elapsed < Duration::from_millis(1200) {
            return false;
        }
        #[cfg(feature = "preview")]
        if std::env::var_os("KORDUS_PREVIEW_SPLASH").is_some() && elapsed < Duration::from_secs(10) {
            self.boot_status = "Connecting…".into();
            return false;
        }
        let (ready, status) = match &self.screen {
            Screen::Loading => (false, "Starting…".to_owned()),
            Screen::Chat(s) => match &s.conn {
                _ if s.model.history_received => (true, "Ready".into()),
                Conn::Checking => (false, "Checking your session…".into()),
                Conn::Connecting(n) if *n > 1 => (false, format!("Connecting… (attempt {n})")),
                Conn::Connecting(_) | Conn::Connected => (false, "Connecting…".into()),
                Conn::Retrying { .. } | Conn::Failed(_) => (true, "Could not connect".into()),
            },
            _ => (true, "Ready".into()),
        };
        self.boot_status = status;
        ready || elapsed > Duration::from_secs(12)
    }

    /// Shows a pop-up notification (never steals focus).
    fn popup(&mut self, from: PopupFrom, body: String, room: Option<RoomId>) -> Task<Msg> {
        let mut tasks = Vec::new();
        if let Some(h) = from.avatar.clone() {
            tasks.push(self.fetch_avatar(h));
        }
        if self.popups.len() >= crate::windows::MAX_POPUPS {
            let old = self.popups.remove(0);
            tasks.push(window::close(old.id));
        }
        let used: Vec<usize> = self.popups.iter().map(|p| p.slot).collect();
        let slot = (0..crate::windows::MAX_POPUPS).find(|i| !used.contains(i)).unwrap_or(0);
        let (id, open) = window::open(crate::windows::popup(slot));
        let body: String = body.chars().take(160).collect();
        self.popups.push(Popup {
            id,
            title: from.name,
            context: from.context,
            color: from.color,
            avatar: from.avatar,
            ping: from.ping,
            body,
            room,
            born: Instant::now(),
            slot,
        });
        tasks.push(open.then(move |id| crate::windows::show_without_focus(id, Msg::Noop)));
        Task::batch(tasks)
    }

    fn quit(&mut self) -> Task<Msg> {
        let save = self.save_snapshot_task();
        self.stop_session();
        save.chain(iced::exit())
    }

    /// Started with `--hidden` (e.g. from Windows startup): stay in the tray.
    fn hidden_start(&self) -> bool {
        self.tray && std::env::args().any(|a| a == "--hidden")
    }

    fn main_id(&self) -> Task<window::Id> {
        match self.main_window {
            Some(id) => Task::done(id),
            None => Task::none(),
        }
    }

    fn send(&self, cmd: Command) {
        if let Screen::Chat(s) = &self.screen {
            if let Some(sock) = &s.socket {
                sock.send(cmd);
            }
        }
    }

    fn presence(&self) -> Presence {
        let idle = self.last_activity.elapsed() + if self.focused { Duration::ZERO } else { HIDDEN_PENALTY };
        if idle > AWAY_AFTER {
            Presence::Away
        } else {
            Presence::Online
        }
    }

    fn update_presence(&mut self) {
        let p = self.presence();
        if let Screen::Chat(s) = &mut self.screen {
            if s.conn == Conn::Connected && s.sent_status != Some(p) {
                s.sent_status = Some(p);
                if let Some(sock) = &s.socket {
                    sock.send(Command::Status(p));
                }
            }
        }
    }

    fn switch_room(&mut self, room: RoomId) -> Task<Msg> {
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        s.model.switch_room(room);
        s.hovered = None;
        s.prefs.last_room = Some(room);
        let (account, prefs) = (s.account, s.prefs.clone());
        if let Some(sock) = &s.socket {
            sock.send(Command::RoomChange(room));
        }
        self.with_store(|st| st.set_preferences(account, &prefs));
        Task::batch([self.fetch_visible(), scroll_to_bottom()])
    }

    // ---- update ------------------------------------------------------

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Noop | Msg::Saved_ => Task::none(),
            Msg::DismissToast => {
                self.toast = None;
                Task::none()
            }
            Msg::AssetsLoaded(a) => {
                self.assets.logo = a.logo_svg.clone().map(svg::Handle::from_memory);
                self.assets.banner = a.banner.clone().map(image::Handle::from_bytes);
                self.assets.steam_button = a.steam_button.clone().map(image::Handle::from_bytes);
                self.assets.games = a.game_icons.iter().map(|(id, b)| (*id, image::Handle::from_bytes(b.clone()))).collect();
                match a.bank_font.clone() {
                    Some(bytes) => {
                        let family: Option<&'static str> = assets::font_family(&bytes).map(|n| &*Box::leak(n.into_boxed_str()));
                        iced::font::load(bytes).map(move |r| Msg::FontLoaded(r.ok().and(family)))
                    }
                    None => Task::none(),
                }
            }
            Msg::FontLoaded(name) => {
                self.assets.bank = name;
                Task::none()
            }
            Msg::Avatar(hash, bytes) => {
                match bytes {
                    Some(b) => {
                        self.avatars.insert(hash, Some(image::Handle::from_bytes((*b).clone())));
                    }
                    None => {
                        self.avatars.remove(&hash);
                    }
                }
                Task::none()
            }

            // ---- accounts
            Msg::ShowAccounts => {
                let save = self.save_snapshot_task();
                self.stop_session();
                self.refresh_accounts();
                self.screen = if self.accounts.is_empty() { Screen::Login(self.new_login(None)) } else { Screen::Accounts };
                Task::batch([save, self.fetch_account_avatars()])
            }
            Msg::OpenAccount(id) => {
                let valid = self.accounts.iter().find(|a| a.id == id).is_some_and(|a| a.session_valid);
                if valid {
                    self.open_account(id)
                } else {
                    let name = self.accounts.iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or_default();
                    let mut l = self.new_login(Some(format!("Sign in again as {name}.")));
                    l.phase = LoginPhase::Idle;
                    self.screen = Screen::Login(l);
                    Task::none()
                }
            }
            Msg::RemoveAccount(id) => {
                // Local removal: forget the session and cached data, and end it on the server.
                let cookie = self.vault.load(id).ok();
                let _ = self.vault.delete(id);
                self.with_store(|s| s.remove_account(id));
                if self.with_store(|s| s.active_account()).flatten() == Some(id) {
                    self.with_store(|s| s.set_active_account(None));
                }
                self.refresh_accounts();
                if self.accounts.is_empty() {
                    self.screen = Screen::Login(self.new_login(None));
                }
                match cookie {
                    Some(c) => {
                        let http = KordusHttp::new(self.http.clone(), c.expose().to_owned());
                        Task::perform(async move { http.logout().await }, |_| Msg::Noop)
                    }
                    None => Task::none(),
                }
            }
            Msg::Restored(gen, id, result) => {
                if !matches!(self.screen, Screen::Loading) || gen != self.next_gen {
                    return Task::none(); // a newer navigation happened
                }
                match result {
                    Ok((cookie, snap)) => {
                        let rec = self.accounts.iter().find(|a| a.id == id).cloned();
                        let me = Me {
                            id,
                            name: rec.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
                            role: Role::User,
                            banned: None,
                        };
                        let task = self.start_session(gen, id, cookie, me, Some(snap));
                        if let Screen::Chat(s) = &mut self.screen {
                            s.model.my_color = rec.and_then(|a| a.color);
                        }
                        Task::batch([task, self.fetch_visible()])
                    }
                    Err(e) => {
                        info!(error = %e, "could not restore session");
                        self.session_expired(id)
                    }
                }
            }
            Msg::SessionChecked(gen, result, expired) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if s.gen != gen {
                    return Task::none();
                }
                match result {
                    Ok(check) => {
                        if let Some(c) = check.updated_cookie {
                            s.cookie = Secret::new(c);
                            let _ = self.vault.save(s.account, &s.cookie);
                        }
                        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                        s.model.me.role = check.me.role;
                        s.model.me.banned = check.me.banned;
                        s.model.me.name = check.me.name.clone();
                        let rec = AccountRecord {
                            id: s.account,
                            name: check.me.name,
                            color: s.model.my_color.clone(),
                            pfphash: None,
                            last_used: kordus_storage::now(),
                            session_valid: true,
                        };
                        self.with_store(|st| st.upsert_account(&rec));
                        self.connect_socket()
                    }
                    Err(_) if expired => {
                        let acc = s.account;
                        self.session_expired(acc)
                    }
                    Err(e) => {
                        // Offline or server trouble: keep showing the cache and let the socket retry.
                        warn!(error = %e, "session check failed, trying the socket anyway");
                        self.connect_socket()
                    }
                }
            }

            // ---- login
            Msg::StartLogin => {
                let Screen::Login(l) = &mut self.screen else { return Task::none() };
                let flow = Arc::new(SteamQrLogin::new());
                l.flow = Some(flow.clone());
                l.phase = LoginPhase::Starting;
                l.qr = None;
                let gen = l.gen;
                Task::perform(async move { flow.begin().await.map_err(err) }, move |r| Msg::QrReady(gen, r))
            }
            Msg::StartLoginNew => {
                let save = self.save_snapshot_task();
                self.stop_session();
                self.screen = Screen::Login(self.new_login(None));
                save
            }
            Msg::TabComplete => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let input = s.composer.text();
                let input = input.trim_end_matches('\n').to_owned();
                let last_word = input.rsplit(char::is_whitespace).next().unwrap_or("");
                if let Some(prefix) = last_word.strip_prefix('@') {
                    // IRC-style nick completion: people in this room first, then everyone known.
                    let prefix = prefix.to_lowercase();
                    let room = s.model.current.unwrap_or(-2);
                    let mut names: Vec<String> = s.model.users_in(room).iter().map(|p| p.user.display_name().to_owned()).collect();
                    names.extend(s.model.profiles.values().map(|p| p.user.display_name().to_owned()));
                    if let Some(name) = names.into_iter().find(|n| !n.is_empty() && n.to_lowercase().starts_with(&prefix)) {
                        let text = format!("{}@{name} ", &input[..input.len() - last_word.len()]);
                        s.composer = text_editor::Content::with_text(&text);
                        s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    }
                    return Task::none();
                }
                let last = COMMANDS
                    .iter()
                    .chain(LOCAL_COMMANDS.iter())
                    .filter(|(name, _, _)| {
                        let full = format!("/{name}");
                        input.starts_with(&full) || full.starts_with(input.as_str())
                    })
                    .last()
                    .map(|(n, _, _)| (*n).to_owned());
                match last {
                    Some(n) => self.update(Msg::CompleteCommand(n)),
                    None => Task::none(),
                }
            }
            Msg::CancelLogin => {
                self.refresh_accounts();
                if self.accounts.is_empty() {
                    self.screen = Screen::Login(self.new_login(None));
                } else {
                    self.screen = Screen::Accounts;
                }
                Task::none()
            }
            Msg::QrReady(gen, result) => {
                let Screen::Login(l) = &mut self.screen else { return Task::none() };
                if l.gen != gen {
                    return Task::none();
                }
                match result {
                    Ok(ch) => {
                        l.qr = iced::widget::qr_code::Data::new(&ch.challenge_url).ok();
                        l.phase = LoginPhase::Scanning;
                        let interval = ch.interval;
                        l.challenge = Some(ch);
                        poll_task(l, gen, interval)
                    }
                    Err(e) => {
                        l.phase = LoginPhase::Failed(e);
                        Task::none()
                    }
                }
            }
            Msg::Polled(gen, result) => {
                let Screen::Login(l) = &mut self.screen else { return Task::none() };
                if l.gen != gen {
                    return Task::none();
                }
                let interval = l.challenge.as_ref().map(|c| c.interval).unwrap_or(Duration::from_secs(5));
                match result {
                    Ok(PollStatus::Waiting) => poll_task(l, gen, interval),
                    Ok(PollStatus::NewChallenge(url)) => {
                        l.qr = iced::widget::qr_code::Data::new(&url).ok();
                        poll_task(l, gen, interval)
                    }
                    Ok(PollStatus::Approved { refresh_token, account_name }) => {
                        l.phase = LoginPhase::Finishing(account_name);
                        l.qr = None;
                        let flow = l.flow.clone().expect("flow exists while polling");
                        Task::perform(async move { flow.complete(refresh_token).await.map_err(err) }, move |r| Msg::LoginDone(gen, r))
                    }
                    Err(e) if e.contains("expired") => {
                        // QR session timed out: start a fresh one automatically.
                        self.update(Msg::StartLogin)
                    }
                    Err(e) => {
                        l.phase = LoginPhase::Failed(e);
                        Task::none()
                    }
                }
            }
            Msg::LoginDone(gen, result) => {
                let Screen::Login(l) = &mut self.screen else { return Task::none() };
                if l.gen != gen {
                    return Task::none();
                }
                l.flow = None; // drop Steam client + cookies
                match result {
                    Ok(login) => {
                        let vault = self.vault.clone();
                        Task::perform(
                            async move {
                                let l2 = login.clone();
                                tokio::task::spawn_blocking(move || vault.save(l2.me.id, &l2.cookie).map_err(err))
                                    .await
                                    .map_err(err)
                                    .and_then(|r| r)
                                    .map(|_| login)
                            },
                            move |r| Msg::Saved(gen, r),
                        )
                    }
                    Err(e) => {
                        l.phase = LoginPhase::Failed(e);
                        Task::none()
                    }
                }
            }
            Msg::Saved(gen, result) => {
                let login = match result {
                    Ok(l) => l,
                    Err(e) => {
                        if let Screen::Login(l) = &mut self.screen {
                            l.phase = LoginPhase::Failed(format!("Signed in, but the session could not be saved in the system credential store: {e}"));
                        }
                        return Task::none();
                    }
                };
                let rec = AccountRecord {
                    id: login.me.id,
                    name: login.me.name.clone(),
                    color: None,
                    pfphash: None,
                    last_used: kordus_storage::now(),
                    session_valid: true,
                };
                self.with_store(|s| s.upsert_account(&rec));
                self.refresh_accounts();
                let snap = self.with_store(|s| s.load_snapshot(login.me.id)).map(Arc::new);
                let id = login.me.id;
                let start = self.start_session(gen, id, login.cookie, login.me, snap);
                start
            }

            // ---- socket
            Msg::Socket(gen, ev) => self.on_socket(gen, ev),
            Msg::Reconnect => self.connect_socket(),

            // ---- chat
            Msg::SwitchRoom(room) => {
                if let Screen::Chat(s) = &self.screen {
                    if s.model.current != Some(room) {
                        self.play(Sfx::Switch);
                    }
                }
                self.switch_room(room)
            }
            Msg::Hover(i) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.hovered = i;
                }
                Task::none()
            }
            Msg::LoadOlder => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.model.visible_limit += PAGE_SIZE;
                }
                Task::none()
            }
            Msg::Scrolled(vp) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let (_, _, more) = s.model.visible();
                    if more && vp.absolute_offset_reversed().y < 200.0 && vp.content_bounds().height > vp.bounds().height {
                        s.model.visible_limit += PAGE_SIZE;
                    }
                }
                Task::none()
            }
            Msg::Compose(action) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let is_edit = action.is_edit();
                    let before = s.composer.text();
                    s.composer.perform(action);
                    if is_edit && s.composer.text().trim_end_matches('\n').chars().count() > MESSAGE_MAX {
                        s.composer = text_editor::Content::with_text(&before);
                        s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    }
                }
                Task::none()
            }
            Msg::Send => self.send_message(),
            Msg::CompleteCommand(name) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let completed = format!("/{name} ");
                    if !s.composer.text().replace(char::is_whitespace, " ").starts_with(&completed) {
                        s.composer = text_editor::Content::with_text(&completed);
                        s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    }
                }
                iced::widget::operation::focus(crate::view::COMPOSER_ID)
            }
            Msg::FormatSelection(marker) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let sel = s.composer.selection().unwrap_or_default();
                    let wrapped = format!("{marker}{sel}{marker}");
                    if wrapped.chars().count() + s.composer.text().chars().count() - sel.chars().count() <= MESSAGE_MAX {
                        s.composer.perform(text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(wrapped))));
                    }
                }
                iced::widget::operation::focus(crate::view::COMPOSER_ID)
            }
            Msg::ShowProfile(id) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let full = s.model.profiles.get(&id).is_some_and(|p| p.full);
                    if !full && s.requested_profiles.insert(id) {
                        if let Some(sock) = &s.socket {
                            sock.send(Command::Profile(id));
                        }
                    }
                    s.dialog = Some(Dialog::Popup(id));
                }
                self.fetch_visible()
            }
            Msg::AskDelete(id) => {
                if self.shift {
                    self.send(Command::Delete(id));
                } else if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::ConfirmDelete(id));
                }
                Task::none()
            }
            Msg::ConfirmDelete(id) => {
                self.send(Command::Delete(id));
                self.close_dialog()
            }
            Msg::AskReport(m) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::Report { msg: m, reason: text_editor::Content::new(), error: false });
                }
                Task::none()
            }
            Msg::ReportReason(a) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(Dialog::Report { reason, .. }) = &mut s.dialog {
                        let before = reason.text();
                        let is_edit = a.is_edit();
                        reason.perform(a);
                        if is_edit && reason.text().chars().count() > 400 {
                            *reason = text_editor::Content::with_text(&before);
                        }
                    }
                }
                Task::none()
            }
            Msg::SendReport => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if let Some(Dialog::Report { msg, reason, error }) = &mut s.dialog {
                    let text = reason.text().trim_end_matches('\n').to_owned();
                    if text.is_empty() {
                        *error = true;
                        return Task::none();
                    }
                    if let (Some(id), Some(sock)) = (msg.id, &s.socket) {
                        sock.send(Command::Report(id, text));
                    }
                    s.dialog = None;
                    self.toast = Some("Report sent.".into());
                }
                Task::none()
            }

            // ---- dialogs
            Msg::CloseDialog => self.close_dialog(),
            Msg::OpenSettings => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::Settings);
                }
                self.fetch_account_avatars()
            }
            Msg::OpenProfile => {
                if let Screen::Chat(s) = &mut self.screen {
                    let me = s.model.profiles.get(&s.account).cloned().unwrap_or_default();
                    let bio = me.user.bio.clone().unwrap_or_default();
                    s.dialog = Some(Dialog::Profile {
                        name: s.model.me.name.clone(),
                        bio: text_editor::Content::with_text(&bio),
                        original_bio: bio,
                        confirm_name: None,
                    });
                    if !me.full {
                        if let Some(sock) = &s.socket {
                            sock.send(Command::Profile(s.account));
                        }
                    }
                }
                self.fetch_visible()
            }
            Msg::Toggle4by3(v) => {
                self.app_prefs.is_4by3 = v;
                let p = self.app_prefs.clone();
                self.with_store(|s| s.set_preferences(0, &p));
                Task::none()
            }
            Msg::Takeout => {
                let Screen::Chat(s) = &self.screen else { return Task::none() };
                let http = KordusHttp::new(self.http.clone(), s.cookie.expose().to_owned());
                self.toast = Some("Downloading your data…".into());
                Task::perform(
                    async move {
                        let (name, bytes) = http.takeout().await.map_err(err)?;
                        let dir = directories::UserDirs::new()
                            .and_then(|u| u.download_dir().map(|d| d.to_path_buf()))
                            .unwrap_or_else(std::env::temp_dir);
                        let path = dir.join(name);
                        tokio::fs::write(&path, bytes).await.map_err(err)?;
                        Ok(path.display().to_string())
                    },
                    Msg::TakeoutDone,
                )
            }
            Msg::TakeoutDone(r) => {
                self.toast = Some(match r {
                    Ok(p) => format!("Your data was saved to {p}"),
                    Err(e) => format!("Download failed: {e}"),
                });
                Task::none()
            }
            Msg::AskDeleteAccount => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::DeleteAccount { phase: DeletePhase::Ask });
                }
                Task::none()
            }
            Msg::DeleteAccount(gamble) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                s.dialog = Some(Dialog::DeleteAccount { phase: DeletePhase::Deleting { gamble } });
                let gen = s.gen;
                // Same suspense delays as the web client (8 s gamble, 5 s normal).
                let wait = if gamble { 8 } else { 5 };
                Task::perform(tokio::time::sleep(Duration::from_secs(wait)), move |_| Msg::DeleteAccountNow(gen, gamble))
            }
            Msg::DeleteAccountNow(gen, gamble) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if s.gen == gen {
                    let room = s.model.current.unwrap_or(0);
                    if let Some(sock) = &s.socket {
                        sock.send(Command::DeleteAccount { gamble, room });
                    }
                }
                Task::none()
            }
            Msg::ProfileName(v) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(Dialog::Profile { name, .. }) = &mut s.dialog {
                        *name = sanitize_name(&v);
                    }
                }
                Task::none()
            }
            Msg::SubmitName => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let current = s.model.me.name.clone();
                if let Some(Dialog::Profile { name, confirm_name, .. }) = &mut s.dialog {
                    if name.is_empty() {
                        *name = current;
                    } else if name.to_lowercase() == current.to_lowercase() {
                        if *name != current {
                            if let Some(sock) = &s.socket {
                                sock.send(Command::Update(ProfileField::Name, name.clone()));
                            }
                        }
                    } else {
                        *confirm_name = Some(name.clone());
                    }
                }
                Task::none()
            }
            Msg::ConfirmName(yes) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let current = s.model.me.name.clone();
                if let Some(Dialog::Profile { name, confirm_name, .. }) = &mut s.dialog {
                    if let Some(n) = confirm_name.take() {
                        if yes {
                            if let Some(sock) = &s.socket {
                                sock.send(Command::Update(ProfileField::Name, n));
                            }
                        } else {
                            *name = current;
                        }
                    }
                }
                Task::none()
            }
            Msg::ProfileBio(a) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(Dialog::Profile { bio, .. }) = &mut s.dialog {
                        let before = bio.text();
                        let is_edit = a.is_edit();
                        bio.perform(a);
                        if is_edit && bio.text().trim_end_matches('\n').chars().count() > BIO_MAX {
                            *bio = text_editor::Content::with_text(&before);
                        }
                    }
                }
                Task::none()
            }
            Msg::OpenColors => {
                // Leaving the profile dialog sends its pending bio change first.
                let t = self.flush_profile();
                if let Screen::Chat(s) = &mut self.screen {
                    // Same generator as the web client: 16 random hues, s 75–100 %, l 60 %.
                    let choices = (0..16)
                        .map(|_| (rand::random::<f32>() * 360.0, rand::random::<f32>() * 25.0 + 75.0, 60.0))
                        .collect();
                    s.dialog = Some(Dialog::Color { choices, hovered: None });
                }
                t
            }
            Msg::HoverColor(i) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(Dialog::Color { hovered, .. }) = &mut s.dialog {
                        *hovered = i;
                    }
                }
                Task::none()
            }
            Msg::PickColor(i) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if let Some(Dialog::Color { choices, .. }) = &s.dialog {
                    let (h, sat, l) = choices[i];
                    let c = crate::theme::hsl(h, sat, l);
                    s.model.my_color = Some(format!("#{:02x}{:02x}{:02x}", (c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8));
                    if let Some(sock) = &s.socket {
                        sock.send(Command::Update(ProfileField::Color, format!("{h},{sat},{l}")));
                    }
                }
                s.dialog = None;
                Task::none()
            }
            Msg::AcceptRules(yes) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if yes {
                    s.prefs.rules_accepted = true;
                    s.dialog = None;
                    let (account, prefs) = (s.account, s.prefs.clone());
                    self.with_store(|st| st.set_preferences(account, &prefs));
                } else {
                    self.stop_session();
                    self.screen = Screen::Declined;
                }
                Task::none()
            }
            Msg::OpenUrl(url) => {
                if let Err(e) = open::that_detached(&url) {
                    self.toast = Some(format!("Could not open the browser: {e}"));
                }
                Task::none()
            }
            Msg::Logout => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let account = s.account;
                let http = KordusHttp::new(self.http.clone(), s.cookie.expose().to_owned());
                self.stop_session();
                let _ = self.vault.delete(account);
                self.with_store(|st| {
                    st.remove_account(account)?;
                    st.set_active_account(None)
                });
                self.refresh_accounts();
                self.screen = Screen::Loading;
                Task::perform(async move { http.logout().await }, |_| Msg::LoggedOut)
            }
            Msg::LoggedOut => {
                self.screen = if self.accounts.is_empty() { Screen::Login(self.new_login(None)) } else { Screen::Accounts };
                Task::none()
            }

            // ---- environment
            Msg::Activity => {
                let gap = self.last_activity.elapsed();
                self.last_activity = Instant::now();
                if gap > Duration::from_secs(1) {
                    self.update_presence();
                }
                Task::none()
            }
            Msg::Focus(id, f) => {
                if self.main_window != Some(id) {
                    return Task::none();
                }
                self.focused = f;
                if let Screen::Chat(s) = &mut self.screen {
                    if f {
                        s.model.mark_focus();
                    } else {
                        s.model.mark_blur();
                    }
                }
                if f {
                    self.last_activity = Instant::now();
                }
                self.update_presence();
                Task::none()
            }
            Msg::Shift(v) => {
                self.shift = v;
                Task::none()
            }
            Msg::Tick => {
                // Pop-ups close after 7 s.
                let (old, keep): (Vec<Popup>, Vec<Popup>) = std::mem::take(&mut self.popups).into_iter().partition(|p| p.born.elapsed() > Duration::from_secs(7));
                self.popups = keep;
                Task::batch(old.into_iter().map(|p| window::close(p.id)))
            }
            Msg::PresenceTick => {
                self.update_presence();
                Task::none()
            }
            Msg::SaveTick => self.save_snapshot_task(),
            Msg::CloseRequested(id) if self.popups.iter().any(|p| p.id == id) => {
                self.popups.retain(|p| p.id != id);
                window::close(id)
            }
            Msg::CloseRequested(id) if self.splash.is_some_and(|(w, _)| w == id) => self.quit(),
            Msg::CloseRequested(id) => {
                if self.tray {
                    // Keep running in the notification area.
                    self.hidden = true;
                    self.focused = false;
                    if let Screen::Chat(s) = &mut self.screen {
                        s.model.mark_blur();
                    }
                    return self.save_snapshot_task().chain(window::set_mode(id, window::Mode::Hidden));
                }
                let _ = id;
                self.quit()
            }
            Msg::SplashTick => {
                if !self.boot_ready() {
                    return Task::none();
                }
                let Some((splash, _)) = self.splash.take() else { return Task::none() };
                let open = if self.hidden_start() { Task::none() } else { self.open_main() };
                Task::batch([open, window::close(splash)])
            }
            Msg::MainOpened => scroll_to_bottom(),
            Msg::CloseMain => match self.main_window {
                Some(id) => self.update(Msg::CloseRequested(id)),
                None => Task::none(),
            },
            Msg::PopupClicked(id) => {
                let room = self.popups.iter().find(|p| p.id == id).and_then(|p| p.room);
                self.popups.retain(|p| p.id != id);
                let mut t = vec![window::close(id), self.show_window()];
                if let Some(r) = room {
                    t.push(Task::done(Msg::SwitchRoom(r)));
                }
                Task::batch(t)
            }
            Msg::PopupClose(id) => {
                self.popups.retain(|p| p.id != id);
                window::close(id)
            }
            Msg::WindowDrag => self.main_id().then(window::drag),
            Msg::WindowMinimize => self.main_id().then(|id| window::minimize(id, true)),
            Msg::WindowToggleMaximize => {
                self.maximized = !self.maximized;
                let m = self.maximized;
                self.main_id().then(move |id| window::maximize(id, m))
            }
            Msg::WindowResize(dir) => self.main_id().then(move |id| window::drag_resize(id, dir)),
            Msg::ToggleTitlebar(v) => {
                self.app_prefs.custom_titlebar = v;
                self.save_app_prefs();
                self.main_id().then(window::toggle_decorations)
            }
            Msg::ToggleNotifyPings(v) => {
                self.app_prefs.notify_pings = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleNotifyAll(v) => {
                self.app_prefs.notify_all = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleTimestamps(v) => {
                self.app_prefs.timestamps = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::HighlightInput(v) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.highlight_input = v;
                }
                Task::none()
            }
            Msg::AddHighlight => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let w = std::mem::take(&mut s.highlight_input).trim().to_lowercase();
                if !w.is_empty() && !self.app_prefs.highlights.contains(&w) {
                    self.app_prefs.highlights.push(w);
                    self.save_app_prefs();
                }
                Task::none()
            }
            Msg::RemoveHighlight(w) => {
                self.app_prefs.highlights.retain(|x| *x != w);
                self.save_app_prefs();
                Task::none()
            }
            Msg::Unignore(id) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                s.prefs.ignored.retain(|u| *u != id);
                let (account, prefs) = (s.account, s.prefs.clone());
                self.with_store(|st| st.set_preferences(account, &prefs));
                Task::none()
            }
            Msg::HistoryPrev | Msg::HistoryNext => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if s.sent.is_empty() {
                    return Task::none();
                }
                let next = match (msg_is_prev(&msg), s.history_pos) {
                    (true, None) => Some(s.sent.len() - 1),
                    (true, Some(0)) => Some(0),
                    (true, Some(i)) => Some(i - 1),
                    (false, Some(i)) if i + 1 < s.sent.len() => Some(i + 1),
                    (false, _) => None,
                };
                s.history_pos = next;
                s.composer = match next {
                    Some(i) => text_editor::Content::with_text(&s.sent[i]),
                    None => text_editor::Content::new(),
                };
                s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                Task::none()
            }
            Msg::Tray(a) => match a {
                TrayAction::Show => self.show_window(),
                TrayAction::Online => {
                    self.set_dnd(false);
                    Task::none()
                }
                TrayAction::Dnd => {
                    self.set_dnd(true);
                    Task::none()
                }
                TrayAction::Quit => self.quit(),
            },
            Msg::SetDnd(v) => {
                self.set_dnd(v);
                Task::none()
            }
            Msg::ToggleSfx(v) => {
                self.app_prefs.sfx = v;
                self.save_app_prefs();
                self.play(Sfx::Click);
                Task::none()
            }
            Msg::ToggleSfxInc(v) => {
                self.app_prefs.sfxinc = v;
                self.save_app_prefs();
                self.play(Sfx::Click);
                Task::none()
            }
            Msg::SfxVolume(v) => {
                self.app_prefs.sfxvol = v;
                Task::none()
            }
            Msg::SfxVolumeDone => {
                // Web client: plays the ping sound at the new volume, even if incoming sounds are off.
                self.save_app_prefs();
                if self.app_prefs.sfx {
                    self.sound.play(Sfx::Ping, self.app_prefs.sfxvol);
                }
                Task::none()
            }
            Msg::ToggleEmbeds(v) => {
                self.app_prefs.embeds = v;
                self.save_app_prefs();
                self.fetch_visible()
            }
            Msg::Embed(url, st) => {
                self.embeds.insert(url, st);
                Task::none()
            }
            Msg::ToggleEmojiPicker => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.picker = match s.picker.take() {
                        Some(_) => None,
                        None => Some(Picker::default()),
                    };
                }
                Task::none()
            }
            Msg::EmojiGroup(g) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(p) = &mut s.picker {
                        p.group = g;
                        p.query.clear();
                    }
                }
                Task::none()
            }
            Msg::EmojiQuery(q) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if let Some(p) = &mut s.picker {
                        p.query = q;
                    }
                }
                Task::none()
            }
            Msg::InsertEmoji(e) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.composer.perform(text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(e.to_owned()))));
                    if !self.shift {
                        s.picker = None;
                    }
                }
                iced::widget::operation::focus(crate::view::COMPOSER_ID)
            }
        }
    }

    fn close_dialog(&mut self) -> Task<Msg> {
        let t = self.flush_profile();
        if let Screen::Chat(s) = &mut self.screen {
            match s.dialog {
                Some(Dialog::DeleteAccount { phase: DeletePhase::Deleting { .. } }) => return t,
                Some(Dialog::Rules) => return t,
                _ => s.dialog = None,
            }
        }
        t
    }

    /// When the profile dialog closes, send the bio if it changed and re-request the profile.
    fn flush_profile(&mut self) -> Task<Msg> {
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        if let Some(Dialog::Profile { bio, original_bio, .. }) = &s.dialog {
            let new_bio = bio.text().trim_end_matches('\n').to_owned();
            if let Some(sock) = &s.socket {
                if new_bio != *original_bio {
                    sock.send(Command::Update(ProfileField::Bio, new_bio));
                }
                sock.send(Command::Profile(s.account));
            }
        }
        Task::none()
    }

    /// Shows a local-only info line in the current room.
    fn info(&mut self, room: RoomId, text: String) {
        if let Screen::Chat(s) = &mut self.screen {
            s.model.push_local(Message { id: None, created: None, kind: MessageType::Activity, room, text, user: None, extra: None, resolve: None }, None);
        }
    }

    fn find_user(&self, name: &str) -> Option<UserId> {
        let Screen::Chat(s) = &self.screen else { return None };
        let n = name.trim_start_matches('@').to_lowercase();
        s.model.profiles.values().find(|p| p.user.display_name().to_lowercase() == n).map(|p| p.id)
    }

    fn local_command(&mut self, name: &str, arg: &str, room: RoomId) -> Task<Msg> {
        match name {
            "join" => {
                let Screen::Chat(s) = &self.screen else { return Task::none() };
                let want = arg.trim_start_matches('#').to_lowercase();
                let found = s.model.rooms.values().find(|r| r.room.name.to_lowercase() == want).or_else(|| s.model.rooms.values().find(|r| r.room.name.to_lowercase().contains(&want)));
                match found.map(|r| r.room.id) {
                    Some(id) if !want.is_empty() => Task::done(Msg::SwitchRoom(id)),
                    _ => {
                        self.info(room, format!("No room called \"{arg}\"."));
                        Task::none()
                    }
                }
            }
            "whois" => match self.find_user(arg) {
                Some(id) => Task::done(Msg::ShowProfile(id)),
                None => {
                    self.info(room, format!("No user called \"{arg}\" is known yet."));
                    Task::none()
                }
            },
            "nick" => {
                let n = sanitize_name(arg);
                if n.is_empty() {
                    self.info(room, format!("Usage: /nick name (letters, digits, . ~ _ -, up to {NAME_MAX})"));
                    return Task::none();
                }
                Task::done(Msg::OpenProfile).chain(Task::done(Msg::ProfileName(n))).chain(Task::done(Msg::SubmitName))
            }
            "clear" => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.model.clear_room(room);
                }
                Task::none()
            }
            "ignore" | "unignore" => {
                let Some(id) = self.find_user(arg) else {
                    self.info(room, format!("No user called \"{arg}\" is known yet."));
                    return Task::none();
                };
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                if id == s.account {
                    return Task::none();
                }
                let on = name == "ignore";
                s.prefs.ignored.retain(|u| *u != id);
                if on {
                    s.prefs.ignored.push(id);
                }
                let (account, prefs) = (s.account, s.prefs.clone());
                self.with_store(|st| st.set_preferences(account, &prefs));
                self.info(room, if on { format!("Ignoring {arg}. Their messages are hidden on this device. /unignore {arg} to undo.") } else { format!("No longer ignoring {arg}.") });
                Task::none()
            }
            "ignored" => {
                let Screen::Chat(s) = &self.screen else { return Task::none() };
                let names: Vec<String> = s.prefs.ignored.iter().map(|id| s.model.profiles.get(id).map(|p| p.user.display_name().to_owned()).unwrap_or_else(|| format!("#{id}"))).collect();
                let line = if names.is_empty() { "You are not ignoring anyone.".into() } else { format!("Ignored: {}", names.join(", ")) };
                self.info(room, line);
                Task::none()
            }
            "highlight" => {
                let w = arg.trim().to_lowercase();
                if w.is_empty() {
                    let line = if self.app_prefs.highlights.is_empty() { "No highlight words. /highlight word adds one.".into() } else { format!("Highlight words: {}", self.app_prefs.highlights.join(", ")) };
                    self.info(room, line);
                } else if self.app_prefs.highlights.contains(&w) {
                    self.app_prefs.highlights.retain(|x| *x != w);
                    self.save_app_prefs();
                    self.info(room, format!("Removed highlight \"{w}\"."));
                } else {
                    self.app_prefs.highlights.push(w.clone());
                    self.save_app_prefs();
                    self.info(room, format!("Messages with \"{w}\" now ping you."));
                }
                Task::none()
            }
            "dnd" => {
                self.set_dnd(true);
                self.info(room, "Do not disturb is on.".into());
                Task::none()
            }
            "online" => {
                self.set_dnd(false);
                self.info(room, "You are Online.".into());
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn send_message(&mut self) -> Task<Msg> {
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        let text = s.composer.text().trim_end_matches('\n').to_owned();
        s.model.unread_index = None;
        if text.is_empty() || !s.model.can_write_current() {
            return Task::none();
        }
        let Some(room) = s.model.current else { return Task::none() };
        if s.sent.last() != Some(&text) {
            s.sent.push(text.clone());
            if s.sent.len() > 100 {
                s.sent.remove(0);
            }
        }
        s.history_pos = None;
        let first = text.split('\n').next().unwrap_or("").split(' ').next().unwrap_or("");
        if let Some((name, _, _)) = LOCAL_COMMANDS.iter().find(|(name, _, _)| format!("/{name}") == first) {
            let arg = text[first.len()..].trim().to_owned();
            s.composer = text_editor::Content::new();
            return self.local_command(name, &arg, room);
        }
        let command = COMMANDS.iter().find(|(name, _, _)| format!("/{name}") == first);
        let sfx = if command.is_some() { Sfx::Command } else { Sfx::Send };
        let p = &self.app_prefs;
        if p.sfx {
            self.sound.play(sfx, p.sfxvol);
        }
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        match command {
            Some(("help", _, _)) => {
                let mut list = String::from("Here's a list of the available commands:");
                for (name, args, help) in COMMANDS {
                    list.push_str(&format!("\n/{name}{} - {help}", if args.is_empty() { String::new() } else { format!(" {args}") }));
                }
                list.push_str("\nKordus Native commands (only on your device):");
                for (name, args, help) in LOCAL_COMMANDS {
                    list.push_str(&format!("\n/{name}{} - {help}", if args.is_empty() { String::new() } else { format!(" {args}") }));
                }
                s.model.push_local(
                    Message { id: None, created: None, kind: MessageType::Activity, room, text: list, user: None, extra: None, resolve: None },
                    None,
                );
            }
            Some(_) => {
                if let Some(sock) = &s.socket {
                    sock.send(Command::Chat { room, message: text, pending: None });
                }
            }
            None => {
                let pending: String = (0..11).map(|_| char::from_digit(rand::random_range(0..36), 36).unwrap()).collect();
                let me = &s.model.me;
                s.model.push_local(
                    Message {
                        id: None,
                        created: None,
                        kind: MessageType::User,
                        room,
                        text: text.clone(),
                        user: Some(User { id: Some(me.id), name: Some(me.name.clone()), role: Some(me.role), color: s.model.my_color.clone(), ..Default::default() }),
                        extra: None,
                        resolve: None,
                    },
                    Some(pending.clone()),
                );
                if let Some(sock) = &s.socket {
                    sock.send(Command::Chat { room, message: text, pending: Some(pending) });
                }
            }
        }
        s.composer = text_editor::Content::new();
        scroll_to_bottom()
    }

    fn on_socket(&mut self, gen: u64, ev: SockEvent) -> Task<Msg> {
        let focused = self.focused;
        let Screen::Chat(s) = &mut self.screen else { return Task::none() };
        if s.gen != gen {
            return Task::none();
        }
        match ev {
            SockEvent::Connecting { attempt } => {
                s.conn = Conn::Connecting(attempt);
                Task::none()
            }
            SockEvent::Connected => {
                s.conn = Conn::Connected;
                s.sent_status = None;
                self.update_presence();
                Task::none()
            }
            SockEvent::Disconnected { reason, retry_in } => {
                s.conn = Conn::Retrying { reason, at: Instant::now(), retry_in };
                Task::none()
            }
            SockEvent::Rejected(reason) => {
                // Find out whether the session itself is gone.
                s.conn = Conn::Failed(reason);
                s.socket = None;
                let cookie = s.cookie.expose().to_owned();
                let client = self.http.clone();
                Task::perform(
                    async move {
                        let mut http = KordusHttp::new(client, cookie);
                        match http.check_session().await {
                            Ok(c) => (Ok(c), false),
                            Err(ApiError::SessionExpired) => (Err("expired".to_owned()), true),
                            Err(e) => (Err(e.to_string()), false),
                        }
                    },
                    move |(r, expired)| match (r, expired) {
                        (_, true) => Msg::SessionChecked(gen, Err("expired".into()), true),
                        // Session fine: the refusal was something else; surface it with a retry button.
                        _ => Msg::Noop,
                    },
                )
            }
            SockEvent::Rooms(rooms) => {
                let target = s.model.apply_rooms(rooms, s.prefs.last_room);
                s.dirty = true;
                match target {
                    Some(r) => self.switch_room(r),
                    None => Task::none(),
                }
            }
            SockEvent::History(msgs) => {
                s.model.apply_history(msgs);
                s.dirty = true;
                if !s.prefs.rules_accepted && s.model.rules_room().is_some() && s.dialog.is_none() {
                    s.dialog = Some(Dialog::Rules);
                }
                Task::batch([self.save_snapshot_task(), scroll_to_bottom()])
            }
            SockEvent::Message(m) => {
                let history = s.model.history_received;
                let me = s.model.me.id;
                let room = m.room;
                let sender = m.user.as_ref().and_then(|u| u.id);
                let ignored = sender.is_some_and(|id| s.prefs.ignored.contains(&id));
                let sfx = incoming_sound(&m, me);
                let plain: String = crate::format::format(&m.text, m.extra.as_ref().and_then(|e| e.users.as_deref()), me).into_iter().map(|p| p.text).collect();
                let highlighted = history && sender.is_some() && sender != Some(me) && matches_highlight(&plain, &self.app_prefs.highlights);
                let who = m.user.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_else(|| "Kordus".into());
                let room_name = s.model.rooms.get(&room).map(|r| r.room.name.clone()).unwrap_or_else(|| "Kordus".into());
                let kind = m.kind;
                let color = m.user.as_ref().and_then(|u| u.color.clone());
                let avatar = sender
                    .and_then(|id| s.model.profiles.get(&id))
                    .and_then(|p| p.user.pfphash.clone())
                    .or_else(|| m.user.as_ref().and_then(|u| u.pfphash.clone()));
                let r = s.model.ingest(m, focused);
                s.dirty = true;
                let dnd = self.app_prefs.dnd;
                let mut tasks = Vec::new();
                if ignored {
                    // Hidden on this device: no sound, no notification.
                } else if r.mentioned_me || highlighted {
                    self.play(Sfx::Ping);
                    if !focused && !dnd {
                        let context = if r.mentioned_me { format!("pinged you in {room_name}") } else { format!("in {room_name}") };
                        if self.app_prefs.notify_pings {
                            let from = PopupFrom { name: who, context, color, avatar, ping: true };
                            tasks.push(self.popup(from, plain, Some(room)));
                        }
                        tasks.push(self.main_id().then(|id| window::request_user_attention(id, Some(window::UserAttention::Informational))));
                    }
                } else if history && r.shown_in_current {
                    if let Some(sfx) = sfx {
                        self.play(sfx);
                    }
                    if !focused && !dnd && self.app_prefs.notify_all && sender != Some(me) && kind != MessageType::Activity {
                        let from = PopupFrom { name: who, context: format!("in {room_name}"), color, avatar, ping: false };
                        tasks.push(self.popup(from, plain, Some(room)));
                    }
                }
                tasks.push(self.fetch_visible());
                Task::batch(tasks)
            }
            SockEvent::Deleted(ids) => {
                s.model.delete(&ids);
                s.dirty = true;
                Task::none()
            }
            SockEvent::Profiles(updates) => {
                let me_changed = updates.iter().any(|u| u.id == s.account && u.user.is_some());
                s.model.apply_profiles(updates);
                if me_changed {
                    let p = s.model.profiles.get(&s.account).cloned().unwrap_or_default();
                    let rec = AccountRecord {
                        id: s.account,
                        name: s.model.me.name.clone(),
                        color: s.model.my_color.clone(),
                        pfphash: p.user.pfphash.clone(),
                        last_used: kordus_storage::now(),
                        session_valid: true,
                    };
                    self.with_store(|st| st.upsert_account(&rec));
                }
                if let Screen::Chat(s) = &mut self.screen {
                    s.dirty = true;
                }
                // Web client: if our own status is behind actual activity, update it.
                self.update_presence();
                self.fetch_visible()
            }
            SockEvent::Ego(ego) => {
                if ego.banned.is_some() {
                    s.model.me.banned = ego.banned;
                }
                Task::none()
            }
            SockEvent::AccountDeleteResult { blank } => {
                if blank {
                    s.dialog = None;
                    Task::none()
                } else {
                    // The account no longer exists on the server: forget it locally.
                    let account = s.account;
                    self.stop_session();
                    let _ = self.vault.delete(account);
                    self.with_store(|st| {
                        st.remove_account(account)?;
                        st.set_active_account(None)
                    });
                    self.refresh_accounts();
                    self.screen = Screen::Login(self.new_login(Some("Your account was deleted.".into())));
                    Task::none()
                }
            }
            SockEvent::Stopped => Task::none(),
        }
    }

    // ---- subscriptions ----------------------------------------------

    pub fn subscription(&self) -> Subscription<Msg> {
        let mut subs = vec![event::listen_with(env_event), tray::subscription().map(Msg::Tray)];
        if let Screen::Chat(_) = &self.screen {
            subs.push(time::every(Duration::from_secs(1)).map(|_| Msg::Tick));
            subs.push(time::every(Duration::from_secs(60)).map(|_| Msg::PresenceTick));
            subs.push(time::every(Duration::from_secs(120)).map(|_| Msg::SaveTick));
        }
        if self.splash.is_some() {
            subs.push(time::every(Duration::from_millis(250)).map(|_| Msg::SplashTick));
        }
        if !self.popups.is_empty() {
            subs.push(time::every(Duration::from_secs(1)).map(|_| Msg::Tick));
        }
        if self.toast.is_some() {
            subs.push(time::every(Duration::from_secs(6)).map(|_| Msg::DismissToast));
        }
        Subscription::batch(subs)
    }
}

fn msg_is_prev(m: &Msg) -> bool {
    matches!(m, Msg::HistoryPrev)
}

/// Whether `text` contains one of the highlight words (case-insensitive, whole word).
pub fn matches_highlight(text: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').collect();
    words.iter().any(|w| {
        let w = w.to_lowercase();
        if w.contains(' ') { lower.contains(&w) } else { tokens.iter().any(|t| *t == w) }
    })
}

/// Web client's choice of sound for a message from someone else in the open room.
fn incoming_sound(m: &Message, me: UserId) -> Option<Sfx> {
    let extra = m.extra.as_ref();
    if extra.and_then(|e| e.tower.as_deref()) == Some("fall") {
        return Some(Sfx::TowerFall);
    }
    if m.kind == MessageType::Announcement {
        return Some(Sfx::Announce);
    }
    if m.user.as_ref().and_then(|u| u.id) == Some(me) {
        return None;
    }
    match m.kind {
        MessageType::Activity => Some(Sfx::Command),
        MessageType::Error => {
            let e = extra?;
            let gamble = e.gamble.as_deref()?;
            let first = e.users.as_ref().and_then(|u| u.first()).and_then(|u| u.id);
            if first == Some(me) {
                return None;
            }
            Some(if gamble == "blank" { Sfx::GambleSuccess } else { Sfx::GambleFail })
        }
        _ => Some(Sfx::Receive),
    }
}

/// The message list is anchored to the bottom (new messages stick), so its
/// offsets are measured from the bottom: offset 0 = newest message.
fn scroll_to_bottom() -> Task<Msg> {
    iced::widget::operation::snap_to(crate::view::MESSAGES_ID, iced::widget::scrollable::RelativeOffset::START)
}

fn poll_task(l: &LoginState, gen: u64, interval: Duration) -> Task<Msg> {
    let flow = l.flow.clone().expect("flow exists while polling");
    let mut ch = l.challenge.clone().expect("challenge exists while polling");
    Task::perform(
        async move {
            tokio::time::sleep(interval).await;
            let r = flow.poll(&mut ch).await.map_err(err);
            r
        },
        move |r| Msg::Polled(gen, r),
    )
}

static LAST_ACTIVITY_MS: AtomicI64 = AtomicI64::new(0);

/// Maps window/input events. Mouse movement is throttled to one `Activity`
/// message every 5 s so idle tracking does not cause re-renders.
fn env_event(ev: Event, _status: event::Status, id: window::Id) -> Option<Msg> {
    match ev {
        Event::Window(window::Event::Focused) => Some(Msg::Focus(id, true)),
        Event::Window(window::Event::Unfocused) => Some(Msg::Focus(id, false)),
        Event::Window(window::Event::CloseRequested) => Some(Msg::CloseRequested(id)),
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Msg::Shift(m.shift())),
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. }) => {
            Some(Msg::CloseDialog)
        }
        Event::Mouse(mouse::Event::CursorMoved { .. }) | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
            let now = chrono::Utc::now().timestamp_millis();
            let last = LAST_ACTIVITY_MS.load(Ordering::Relaxed);
            if now - last > 5_000 {
                LAST_ACTIVITY_MS.store(now, Ordering::Relaxed);
                Some(Msg::Activity)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::matches_highlight;

    #[test]
    fn highlight_words_match_whole_words() {
        let w = vec!["kuba".to_string(), "new tower".to_string()];
        assert!(matches_highlight("hey Kuba!", &w));
        assert!(matches_highlight("a NEW TOWER record", &w));
        assert!(!matches_highlight("kubas", &w));
        assert!(!matches_highlight("anything", &[]));
    }
}
