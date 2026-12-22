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
    /// Settings > Server: the address being typed, and the last check's result.
    pub server_input: String,
    pub server_status: Option<Result<String, String>>,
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
    /// macOS: the menu bar icon still has to be made.
    tray_pending: bool,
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
    /// Replying to (name, short quote).
    pub replying: Option<(String, String)>,
    /// Ctrl+F filter for the open room.
    pub search: Option<String>,
    /// Ctrl+K quick room switcher query.
    pub switcher: Option<String>,
    /// Unsent text per room.
    pub drafts: HashMap<RoomId, String>,
    /// Scrolled up away from the newest messages.
    pub away_from_bottom: bool,
    pub presence: PresenceState,
}

/// Bio status updater state.
#[derive(Debug, Default)]
pub struct PresenceState {
    pub last_sent: Option<Instant>,
    pub last_bio: Option<String>,
    pub step: usize,
    /// Latest detected status (app / song / custom), before scrolling.
    pub status: Option<String>,
    /// The bio is being managed (status lines on top of `base_bio`).
    pub managing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Customize,
    Chat,
    Notifications,
    Presence,
    Accounts,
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
    Settings(SettingsTab),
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
    // round 4
    SettingsTab(SettingsTab),
    ServerInput(String),
    ServerApply,
    ServerChecked(kordus_api::Server, Result<(), String>),
    ServerReset,
    SetTheme(usize),
    SetScale(f32),
    SetLook(kordus_storage::Look),
    ResetLook,
    PreviewPopup,
    ToggleClock24(bool),
    ToggleHideActivity(bool),
    ToggleQuietHours(bool),
    QuietFrom(u8),
    QuietTo(u8),
    ToggleAutostart(bool),
    ToggleStartMinimized(bool),
    PresenceMode(u8),
    PresenceCustom(String),
    TogglePresenceScroll(bool),
    PresenceInterval(u32),
    ToggleBioClock(bool),
    PresencePoll,
    PresenceDetected(Option<String>),
    ReplyTo(String, String),
    CancelReply,
    Mention(String),
    CopyText(String),
    ToggleSearch,
    SearchInput(String),
    ToggleSwitcher,
    SwitcherInput(String),
    SwitcherPick(Option<RoomId>),
    RoomStep(i32),
    JumpToLatest,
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
        crate::theme::set_tweaks(crate::theme::Tweaks::from_look(&app_prefs.look));
        crate::theme::set_theme(app_prefs.theme);
        crate::windows::set_popup_corner(app_prefs.look.popup_corner);
        if !app_prefs.look.show_dock {
            crate::windows::set_dock_visible(false);
        }
        let http = kordus_api::http::client();
        let (player, load_sounds) = sound::Player::start(http.clone(), paths.cache.join("audio"));
        // macOS: the menu bar icon can only be made once the app is running,
        // so it is added on the first tick (see `ensure_tray`).
        let tray = app_prefs.look.tray_icon && !cfg!(target_os = "macos") && tray::install(app_prefs.dnd);
        let tray_pending = cfg!(target_os = "macos") && app_prefs.look.tray_icon;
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
            server_input: if kordus_api::server().is_official() { String::new() } else { kordus_api::base_url().to_owned() },
            server_status: None,
            sound: player,
            embeds: HashMap::new(),
            tray,
            tray_pending,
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
            if let Some(t) = std::env::var("KORDUS_PREVIEW_THEME").ok().and_then(|t| t.parse().ok()) {
                app.app_prefs.theme = t;
                crate::theme::set_theme(t);
            }
            if let Some(l) = std::env::var("KORDUS_PREVIEW_LOOK").ok().and_then(|j| serde_json::from_str::<kordus_storage::Look>(&j).ok()) {
                crate::theme::set_tweaks(crate::theme::Tweaks::from_look(&l));
                crate::theme::set_theme(app.app_prefs.theme);
                app.app_prefs.look = l;
            }
            if let Ok(t) = std::env::var("KORDUS_PREVIEW_SETTINGS") {
                let tab = match t.as_str() {
                    "appearance" => SettingsTab::Appearance,
                    "customize" => SettingsTab::Customize,
                    "chat" => SettingsTab::Chat,
                    "notifications" => SettingsTab::Notifications,
                    "presence" => SettingsTab::Presence,
                    "accounts" => SettingsTab::Accounts,
                    _ => SettingsTab::General,
                };
                if let Screen::Chat(s) = &mut app.screen {
                    s.dialog = Some(Dialog::Settings(tab));
                }
            }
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
            replying: None,
            search: None,
            switcher: None,
            drafts: HashMap::new(),
            away_from_bottom: false,
            presence: PresenceState::default(),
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
        if crate::theme::pal().layout == crate::theme::Layout::Cozy {
            for cm in s.model.visible().0 {
                if let Some(id) = cm.msg.user.as_ref().and_then(|u| u.id) {
                    hashes.extend(s.model.profiles.get(&id).and_then(|p| p.user.pfphash.clone()));
                }
            }
        }
        hashes.sort();
        hashes.dedup();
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
        if !p.sfx || (sfx.incoming() && (!p.sfxinc || self.dnd_active())) {
            return;
        }
        self.sound.play(sfx, p.sfxvol);
    }

    /// Do not disturb, set by hand or by quiet hours.
    pub fn dnd_active(&self) -> bool {
        self.app_prefs.dnd || self.in_quiet_hours()
    }

    pub fn in_quiet_hours(&self) -> bool {
        let p = &self.app_prefs;
        if !p.quiet_hours || p.quiet_from == p.quiet_to {
            return false;
        }
        use chrono::Timelike;
        let h = chrono::Local::now().hour() as u8;
        if p.quiet_from < p.quiet_to {
            h >= p.quiet_from && h < p.quiet_to
        } else {
            h >= p.quiet_from || h < p.quiet_to
        }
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

    fn ensure_tray(&mut self) {
        if self.tray_pending {
            self.tray_pending = false;
            self.tray = tray::install(self.app_prefs.dnd);
        }
    }

    fn quit(&mut self) -> Task<Msg> {
        self.restore_bio();
        let save = self.save_snapshot_task();
        self.stop_session();
        let wait = Task::perform(tokio::time::sleep(Duration::from_millis(400)), |_| Msg::Noop);
        save.chain(wait).chain(iced::exit())
    }

    /// Saves the server choice and starts a fresh copy of the app on it.
    fn switch_server(&mut self, srv: Option<kordus_api::Server>) -> Task<Msg> {
        if let Err(e) = crate::assets::save_server(srv.as_ref()) {
            self.server_status = Some(Err(format!("could not save the setting: {e}")));
            return Task::none();
        }
        let exe = std::env::current_exe();
        let args: Vec<String> = {
            let all: Vec<String> = std::env::args().skip(1).collect();
            let mut out = Vec::new();
            let mut skip = false;
            for a in all {
                if skip {
                    skip = false;
                } else if a == "--server" {
                    skip = true;
                } else if a != "--hidden" {
                    out.push(a);
                }
            }
            out
        };
        let quit = self.quit();
        let restart = Task::perform(
            async move {
                // Start the new copy once this one has let go of the tray and database.
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Ok(exe) = exe {
                    let _ = std::process::Command::new(exe).args(args).spawn();
                }
            },
            |_| Msg::Noop,
        );
        restart.chain(quit)
    }

    /// Puts your own bio back (without the status lines).
    fn restore_bio(&mut self) {
        if let Screen::Chat(s) = &mut self.screen {
            if s.presence.managing {
                if let (Some(sock), Some(base)) = (&s.socket, s.prefs.base_bio.clone()) {
                    sock.send(Command::Update(ProfileField::Bio, base));
                }
                s.presence = PresenceState::default();
            }
        }
    }

    pub fn presence_enabled(&self) -> bool {
        self.app_prefs.presence_mode != 0 || self.app_prefs.bio_clock
    }

    /// Sends the bio with status lines when it changed and the interval allows.
    fn presence_update(&mut self, detected: Option<String>) {
        let enabled = self.presence_enabled();
        let p = self.app_prefs.clone();
        let store = self.store.clone();
        let Screen::Chat(s) = &mut self.screen else { return };
        if s.conn != Conn::Connected || !s.model.history_received {
            return;
        }
        if !enabled {
            if s.presence.managing {
                if let (Some(sock), Some(base)) = (&s.socket, s.prefs.base_bio.clone()) {
                    sock.send(Command::Update(ProfileField::Bio, base));
                }
                s.presence = PresenceState::default();
            }
            return;
        }
        if !s.presence.managing {
            // First time: remember the bio as written (needs the full profile).
            let server_bio = s.model.profiles.get(&s.account).filter(|pr| pr.full).map(|pr| pr.user.bio.clone().unwrap_or_default());
            let Some(server_bio) = server_bio else {
                if let Some(sock) = &s.socket {
                    sock.send(Command::Profile(s.account));
                }
                return;
            };
            s.prefs.base_bio = Some(crate::presence::strip_header(&server_bio).to_owned());
            s.presence.managing = true;
            if let Ok(st) = store.lock() {
                let _ = st.set_preferences(s.account, &s.prefs);
            }
        }
        let interval = Duration::from_secs(p.presence_interval.max(crate::presence::MIN_INTERVAL) as u64);
        let status_changed = s.presence.status != detected;
        s.presence.status = detected.clone();
        if s.presence.last_sent.is_some_and(|t| t.elapsed() < interval) {
            return;
        }
        if status_changed {
            s.presence.step = 0;
        }
        let line = detected.map(|d| if p.presence_scroll && p.presence_mode == 3 { crate::presence::marquee(&d, s.presence.step) } else { crate::presence::ellipsize(&d, crate::presence::SCROLL_WIDTH + 12) });
        let clock = p.bio_clock.then(|| crate::presence::clock_line(s.online_since.elapsed(), p.clock_24h));
        let base = s.prefs.base_bio.clone().unwrap_or_default();
        let bio = crate::presence::compose(line.as_deref(), clock.as_deref(), &base, BIO_MAX);
        if s.presence.last_bio.as_deref() == Some(bio.as_str()) {
            return;
        }
        if let Some(sock) = &s.socket {
            sock.send(Command::Update(ProfileField::Bio, bio.clone()));
        }
        s.presence.last_bio = Some(bio);
        s.presence.last_sent = Some(Instant::now());
        if p.presence_scroll && p.presence_mode == 3 {
            // A few characters per update, so a song name gets through in a few minutes.
            s.presence.step += 3;
        }
    }

    /// UI scale: only the main window; pop-ups and the boot screen keep their size.
    pub fn scale(&self, id: window::Id) -> f32 {
        if self.main_window == Some(id) {
            self.app_prefs.ui_scale.clamp(0.8, 1.5)
        } else {
            1.0
        }
    }

    /// What the top of the bio looks like with the current settings.
    pub fn presence_preview(&self, s: &Session) -> String {
        let p = &self.app_prefs;
        let status = match p.presence_mode {
            1 => Some(custom_status(&p.presence_custom)).filter(|c| !c.is_empty()),
            2 | 3 => s.presence.status.clone(),
            _ => None,
        };
        let line = status.map(|d| if p.presence_scroll && p.presence_mode == 3 { crate::presence::marquee(&d, s.presence.step) } else { crate::presence::ellipsize(&d, crate::presence::SCROLL_WIDTH + 12) });
        let clock = p.bio_clock.then(|| crate::presence::clock_line(s.online_since.elapsed(), p.clock_24h));
        let base = s.prefs.base_bio.clone().or_else(|| s.model.profiles.get(&s.account).and_then(|pr| pr.user.bio.clone()).map(|b| crate::presence::strip_header(&b).to_owned())).unwrap_or_default();
        if line.is_none() && clock.is_none() {
            return String::new();
        }
        crate::presence::compose(line.as_deref(), clock.as_deref(), &base, BIO_MAX)
    }

    /// Started with `--hidden` (e.g. from Windows startup): stay in the tray.
    fn hidden_start(&self) -> bool {
        (self.tray || self.tray_pending) && std::env::args().any(|a| a == "--hidden")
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
        if let Some(old) = s.model.current {
            if old != room {
                let text = s.composer.text().trim_end_matches('\n').to_owned();
                if text.is_empty() {
                    s.drafts.remove(&old);
                } else {
                    s.drafts.insert(old, text);
                }
                s.composer = match s.drafts.get(&room) {
                    Some(d) => text_editor::Content::with_text(d),
                    None => text_editor::Content::new(),
                };
                s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                s.replying = None;
                s.search = None;
            }
        }
        s.away_from_bottom = false;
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
                    // Offsets are measured from the bottom (anchored list).
                    s.away_from_bottom = vp.absolute_offset().y > 400.0;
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
            Msg::CloseDialog if matches!(&self.screen, Screen::Chat(s) if s.dialog.is_none() && (s.switcher.is_some() || s.search.is_some() || s.replying.is_some() || s.picker.is_some())) => {
                if let Screen::Chat(s) = &mut self.screen {
                    if s.switcher.take().is_none() && s.picker.take().is_none() && s.search.take().is_none() {
                        s.replying = None;
                    }
                }
                Task::none()
            }
            Msg::CloseDialog => self.close_dialog(),
            Msg::OpenSettings => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::Settings(SettingsTab::General));
                }
                self.fetch_account_avatars()
            }
            Msg::OpenProfile => {
                if let Screen::Chat(s) = &mut self.screen {
                    let me = s.model.profiles.get(&s.account).cloned().unwrap_or_default();
                    let server_bio = me.user.bio.clone().unwrap_or_default();
                    // With the status lines on, edit only your own part of the bio.
                    let bio = if s.presence.managing {
                        s.prefs.base_bio.clone().unwrap_or_else(|| crate::presence::strip_header(&server_bio).to_owned())
                    } else {
                        server_bio
                    };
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
                self.ensure_tray();
                // Pop-ups close after the time set in Settings (7 s by default).
                let secs = u64::from(self.app_prefs.look.popup_seconds.clamp(3, 30));
                let (old, keep): (Vec<Popup>, Vec<Popup>) = std::mem::take(&mut self.popups).into_iter().partition(|p| p.born.elapsed() > Duration::from_secs(secs));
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
            Msg::ServerInput(t) => {
                self.server_input = t;
                self.server_status = None;
                Task::none()
            }
            Msg::ServerApply => match kordus_api::Server::parse(&self.server_input) {
                Err(e) => {
                    self.server_status = Some(Err(e));
                    Task::none()
                }
                Ok(srv) if srv == *kordus_api::server() => {
                    self.server_status = Some(Ok("You're already on this server.".into()));
                    Task::none()
                }
                Ok(srv) => {
                    self.server_status = Some(Ok(format!("Checking {}…", srv.host)));
                    let client = self.http.clone();
                    let s2 = srv.clone();
                    Task::perform(probe_server(client, s2), move |r| Msg::ServerChecked(srv.clone(), r))
                }
            },
            Msg::ServerChecked(srv, r) => match r {
                Err(e) => {
                    self.server_status = Some(Err(e));
                    Task::none()
                }
                Ok(()) => self.switch_server(Some(srv)),
            },
            Msg::ServerReset => self.switch_server(None),
            Msg::SettingsTab(t) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.dialog = Some(Dialog::Settings(t));
                }
                Task::none()
            }
            Msg::SetTheme(i) => {
                self.app_prefs.theme = i;
                crate::theme::set_theme(i);
                self.save_app_prefs();
                Task::none()
            }
            Msg::SetLook(look) => {
                let old = std::mem::replace(&mut self.app_prefs.look, look);
                let new = self.app_prefs.look.clone();
                crate::theme::set_tweaks(crate::theme::Tweaks::from_look(&new));
                crate::windows::set_popup_corner(new.popup_corner);
                if new.show_dock != old.show_dock {
                    crate::windows::set_dock_visible(new.show_dock);
                }
                if new.tray_icon != old.tray_icon {
                    if new.tray_icon {
                        self.tray = tray::install(self.app_prefs.dnd);
                    } else {
                        tray::remove();
                        self.tray = false;
                    }
                }
                self.save_app_prefs();
                Task::none()
            }
            Msg::ResetLook => self.update(Msg::SetLook(kordus_storage::Look::default())),
            Msg::PreviewPopup => {
                let from = PopupFrom {
                    name: "Kordus".into(),
                    context: "preview".into(),
                    color: None,
                    avatar: None,
                    ping: true,
                };
                self.popup(from, "This is how pop-ups look and where they show up.".into(), None)
            }
            Msg::SetScale(v) => {
                self.app_prefs.ui_scale = ((v * 20.0).round() / 20.0).clamp(0.8, 1.5);
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleClock24(v) => {
                self.app_prefs.clock_24h = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleHideActivity(v) => {
                self.app_prefs.hide_activity = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleQuietHours(v) => {
                self.app_prefs.quiet_hours = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::QuietFrom(h) => {
                self.app_prefs.quiet_from = h % 24;
                self.save_app_prefs();
                Task::none()
            }
            Msg::QuietTo(h) => {
                self.app_prefs.quiet_to = h % 24;
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleAutostart(v) => {
                match crate::windows::set_autostart(v, self.app_prefs.start_minimized) {
                    Ok(()) => self.app_prefs.autostart = v,
                    Err(e) => self.toast = Some(format!("Could not change startup: {e}")),
                }
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleStartMinimized(v) => {
                self.app_prefs.start_minimized = v;
                if self.app_prefs.autostart {
                    let _ = crate::windows::set_autostart(true, v);
                }
                self.save_app_prefs();
                Task::none()
            }
            Msg::PresenceMode(m) => {
                self.app_prefs.presence_mode = m;
                self.save_app_prefs();
                if let Screen::Chat(s) = &mut self.screen {
                    s.presence.last_sent = None;
                }
                Task::done(Msg::PresencePoll)
            }
            Msg::PresenceCustom(t) => {
                self.app_prefs.presence_custom = t.chars().take(80).collect();
                self.save_app_prefs();
                Task::none()
            }
            Msg::TogglePresenceScroll(v) => {
                self.app_prefs.presence_scroll = v;
                self.save_app_prefs();
                Task::none()
            }
            Msg::PresenceInterval(v) => {
                self.app_prefs.presence_interval = v.max(crate::presence::MIN_INTERVAL);
                self.save_app_prefs();
                Task::none()
            }
            Msg::ToggleBioClock(v) => {
                self.app_prefs.bio_clock = v;
                self.save_app_prefs();
                if let Screen::Chat(s) = &mut self.screen {
                    s.presence.last_sent = None;
                }
                Task::done(Msg::PresencePoll)
            }
            Msg::PresencePoll => {
                let mode = self.app_prefs.presence_mode;
                let custom = custom_status(&self.app_prefs.presence_custom);
                if !self.presence_enabled() {
                    self.presence_update(None);
                    return Task::none();
                }
                match mode {
                    1 => Task::done(Msg::PresenceDetected((!custom.is_empty()).then_some(custom))),
                    2 | 3 => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let list = crate::presence::windows_list();
                                if mode == 3 {
                                    crate::presence::spotify(&list)
                                } else {
                                    crate::presence::pick_app(&list)
                                }
                            })
                            .await
                            .ok()
                            .flatten()
                        },
                        Msg::PresenceDetected,
                    ),
                    _ => Task::done(Msg::PresenceDetected(None)),
                }
            }
            Msg::PresenceDetected(d) => {
                self.presence_update(d);
                Task::none()
            }
            Msg::ReplyTo(name, text) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.replying = Some((name, reply_quote(&text)));
                }
                iced::widget::operation::focus(crate::view::COMPOSER_ID)
            }
            Msg::CancelReply => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.replying = None;
                }
                Task::none()
            }
            Msg::CopyText(t) => {
                self.toast = Some("Copied".into());
                iced::clipboard::write(t)
            }
            Msg::ToggleSearch => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.search = if s.search.is_some() { None } else { Some(String::new()) };
                    if s.search.is_some() {
                        return iced::widget::operation::focus(crate::view::SEARCH_ID);
                    }
                }
                Task::none()
            }
            Msg::SearchInput(q) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.search = Some(q);
                }
                Task::none()
            }
            Msg::ToggleSwitcher => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.switcher = if s.switcher.is_some() { None } else { Some(String::new()) };
                    if s.switcher.is_some() {
                        return iced::widget::operation::focus(crate::view::SWITCHER_ID);
                    }
                }
                Task::none()
            }
            Msg::SwitcherInput(q) => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.switcher = Some(q);
                }
                Task::none()
            }
            Msg::SwitcherPick(room) => {
                let Screen::Chat(s) = &mut self.screen else { return Task::none() };
                let q = s.switcher.take().unwrap_or_default().to_lowercase();
                let pick = room.or_else(|| s.model.sorted_rooms().into_iter().find(|r| r.room.name.to_lowercase().contains(&q)).map(|r| r.room.id));
                match pick {
                    Some(r) => self.update(Msg::SwitchRoom(r)),
                    None => Task::none(),
                }
            }
            Msg::RoomStep(d) => {
                let Screen::Chat(s) = &self.screen else { return Task::none() };
                let ids: Vec<RoomId> = s.model.sorted_rooms().into_iter().map(|r| r.room.id).collect();
                let Some(cur) = s.model.current.and_then(|c| ids.iter().position(|i| *i == c)) else { return Task::none() };
                let next = (cur as i32 + d).rem_euclid(ids.len() as i32) as usize;
                self.update(Msg::SwitchRoom(ids[next]))
            }
            Msg::JumpToLatest => {
                if let Screen::Chat(s) = &mut self.screen {
                    s.away_from_bottom = false;
                    s.model.unread_index = None;
                }
                scroll_to_bottom()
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
            Msg::Mention(name) => {
                if let Screen::Chat(s) = &mut self.screen {
                    let cur = s.composer.text();
                    let sep = if cur.trim_end_matches('\n').is_empty() || cur.ends_with(' ') || cur.ends_with('\n') { "" } else { " " };
                    s.composer.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    s.composer.perform(text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(format!("{sep}@{name} ")))));
                }
                iced::widget::operation::focus(crate::view::COMPOSER_ID)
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
            let changed = new_bio != *original_bio;
            if s.presence.managing {
                if changed {
                    // Keep the status lines; the next update re-sends the bio with them.
                    s.prefs.base_bio = Some(new_bio);
                    s.presence.last_sent = None;
                    s.presence.last_bio = None;
                    let (account, prefs) = (s.account, s.prefs.clone());
                    self.with_store(|st| st.set_preferences(account, &prefs));
                    return Task::done(Msg::PresencePoll);
                }
            } else if let Some(sock) = &s.socket {
                if changed {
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
        let mut text = s.composer.text().trim_end_matches('\n').to_owned();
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
        if let Some(r) = s.model.current {
            s.drafts.remove(&r);
        }
        if !text.starts_with('/') {
            if let Some((name, quote)) = s.replying.take() {
                text = reply_text(&name, &quote, &text);
            }
        }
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
                let dnd = self.dnd_active();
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
            if self.presence_enabled() {
                subs.push(time::every(Duration::from_secs(5)).map(|_| Msg::PresencePoll));
            }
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

/// Short quote of a message for a reply: its text without an earlier reply
/// line, at most 40 characters.
/// Checks that an address runs a Socket.IO server like Kordus's (and is reachable).
async fn probe_server(client: reqwest::Client, s: kordus_api::Server) -> Result<(), String> {
    let url = format!("{}/socket.io/?EIO=4&transport=polling", s.base_url);
    let resp = client.get(&url).timeout(Duration::from_secs(10)).send().await.map_err(|e| format!("could not reach {}: {}", s.host, e.without_url()))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if status.is_success() && body.starts_with('0') && body.contains("\"sid\"") {
        Ok(())
    } else {
        Err(format!("{} doesn't look like a Kordus server (HTTP {})", s.host, status.as_u16()))
    }
}

/// Custom status text without a typed "Playing:" prefix.
pub fn custom_status(t: &str) -> String {
    let t = t.trim();
    t.strip_prefix("Playing:").map(str::trim).unwrap_or(t).to_owned()
}

pub fn reply_quote(text: &str) -> String {
    let body = match crate::format::split_reply(text) {
        Some((_, _, rest)) => rest,
        None => text,
    };
    let one_line: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut q: String = one_line.chars().take(40).collect();
    if one_line.chars().count() > 40 {
        q.push_str("...");
    }
    q
}

/// `*Reply to @name "quote"*` + newline + the message, kept under the length limit.
pub fn reply_text(name: &str, quote: &str, text: &str) -> String {
    let mut q: String = quote
        .chars()
        .map(|c| match c {
            '*' | '_' | '\\' => ' ',
            '"' => '\'',
            c => c,
        })
        .collect();
    loop {
        let full = format!("*Reply to @{name} \"{q}\"*\n{text}");
        if full.chars().count() <= MESSAGE_MAX {
            return full;
        }
        if q.is_empty() {
            // No room for the reply line: send the message as it is.
            return text.to_owned();
        }
        let n = q.chars().count().saturating_sub(8);
        q = q.chars().take(n).collect::<String>();
        if n > 0 {
            q.push_str("...");
        }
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
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, .. })
            if modifiers.command() && (c.as_str() == "f" || c.as_str() == "k") =>
        {
            Some(if c.as_str() == "f" { Msg::ToggleSearch } else { Msg::ToggleSwitcher })
        }
        // macOS has no app menu here, so the usual Cmd shortcuts are mapped by hand.
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, .. })
            if cfg!(target_os = "macos") && modifiers.logo() && matches!(c.as_str(), "q" | "w" | "," | "m") =>
        {
            Some(match c.as_str() {
                "q" => Msg::Tray(TrayAction::Quit),
                "w" => Msg::CloseMain,
                "m" => Msg::WindowMinimize,
                _ => Msg::OpenSettings,
            })
        }
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(n), modifiers, .. })
            if modifiers.alt() && matches!(n, keyboard::key::Named::ArrowUp | keyboard::key::Named::ArrowDown) =>
        {
            Some(Msg::RoomStep(if n == keyboard::key::Named::ArrowUp { -1 } else { 1 }))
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
