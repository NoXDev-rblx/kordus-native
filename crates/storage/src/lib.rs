//! Local storage. Holds account metadata, a per-account snapshot of rooms,
//! recent messages and profiles, and UI preferences. It never holds
//! credentials: those live in the OS keyring (see `kordus-auth`).
//!
//! Everything read from here is *cached* data and is labelled as such in the UI
//! until the server's `rooms`/`history` events replace it.

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use kordus_api::{Message, Profile, Room, RoomId, UserId};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Messages kept per room in the snapshot.
pub const CACHED_MESSAGES_PER_ROOM: usize = 300;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("corrupt cache entry: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountRecord {
    pub id: UserId,
    pub name: String,
    pub color: Option<String>,
    pub pfphash: Option<String>,
    /// Unix seconds.
    pub last_used: i64,
    /// False when the stored session was rejected and the user must sign in again.
    pub session_valid: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub rooms: Vec<Room>,
    pub messages: Vec<Message>,
    pub profiles: Vec<Profile>,
    /// Unix seconds when the snapshot was written.
    pub saved_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub is_4by3: bool,
    pub rules_accepted: bool,
    pub last_room: Option<RoomId>,
    /// Sound effects on/off (web: `sfx`).
    pub sfx: bool,
    /// Sounds for received messages, announcements and pings (web: `sfxinc`).
    pub sfxinc: bool,
    /// Volume 0–100 (web: `sfxvol`).
    pub sfxvol: u8,
    /// Show imgur links as inline images (native only).
    pub embeds: bool,
    /// Do not disturb: no sounds, notifications or taskbar flashing (native only).
    pub dnd: bool,
    /// Draw our own title bar instead of the system one (native only).
    pub custom_titlebar: bool,
    /// Pop-up notification when someone pings you (native only).
    pub notify_pings: bool,
    /// Pop-up notification for every message in the open room while the window is in the background.
    pub notify_all: bool,
    /// Words that count as a ping: sound, highlight and notification.
    pub highlights: Vec<String>,
    /// Users whose messages are hidden on this device (`/ignore`).
    pub ignored: Vec<UserId>,
    /// Always show message timestamps (not only on hover).
    pub timestamps: bool,
    /// Theme index (0 Kordus, 1 Terminal, 2 IRC Classic, 3 Blurple, 4 Aubergine).
    pub theme: usize,
    /// UI zoom, 0.8–1.5.
    pub ui_scale: f32,
    pub clock_24h: bool,
    /// Hide `/me`, tower and other activity lines.
    pub hide_activity: bool,
    /// Do not disturb automatically between these hours (local time).
    pub quiet_hours: bool,
    pub quiet_from: u8,
    pub quiet_to: u8,
    /// Windows: start with Windows, and start in the tray.
    pub autostart: bool,
    pub start_minimized: bool,
    /// Bio status line: 0 off, 1 custom text, 2 detected app/game, 3 Spotify.
    pub presence_mode: u8,
    pub presence_custom: String,
    /// Scroll long status lines one character per update.
    pub presence_scroll: bool,
    /// Seconds between bio updates (never below 20).
    pub presence_interval: u32,
    /// Add a "local time · uptime" line to the bio.
    pub bio_clock: bool,
    /// Per account: the bio as you wrote it, without the status lines.
    pub base_bio: Option<String>,
    /// Look and feel on top of the chosen theme.
    pub look: Look,
}

/// Customization on top of a theme. Colors are `#rrggbb`; `None` keeps the
/// theme's own color.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub accent: Option<String>,
    pub background: Option<String>,
    pub text: Option<String>,
    /// 0 theme default, 1 square, 2 rounded, 3 round.
    pub corners: u8,
    /// Message text size in points (10–20).
    pub text_size: f32,
    /// 0 compact, 1 normal, 2 roomy.
    pub density: u8,
    /// 0 theme default, 1 sans-serif, 2 monospace.
    pub font: u8,
    /// Window opacity in percent, 60–100 (macOS).
    pub opacity: u8,
    /// Pop-up corner: 0 the system's usual one, 1 top right, 2 bottom right, 3 top left, 4 bottom left.
    pub popup_corner: u8,
    /// Seconds a pop-up stays up (3–30).
    pub popup_seconds: u8,
    /// Tray / menu bar icon (off: closing the window quits).
    pub tray_icon: bool,
    /// macOS: show Kordus in the Dock (off: menu bar only).
    pub show_dock: bool,
    /// Show avatars next to messages in grouped layouts.
    pub avatars: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            accent: None,
            background: None,
            text: None,
            corners: 0,
            text_size: 13.0,
            density: 1,
            font: 0,
            opacity: 100,
            popup_corner: 0,
            popup_seconds: 7,
            tray_icon: true,
            show_dock: true,
            avatars: true,
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        // Same defaults as the web client's `userSettings`.
        Self {
            is_4by3: true,
            rules_accepted: false,
            last_room: None,
            sfx: true,
            sfxinc: true,
            sfxvol: 50,
            embeds: true,
            dnd: false,
            custom_titlebar: true,
            notify_pings: true,
            notify_all: false,
            highlights: Vec::new(),
            ignored: Vec::new(),
            timestamps: false,
            theme: 0,
            ui_scale: 1.0,
            clock_24h: true,
            hide_activity: false,
            quiet_hours: false,
            quiet_from: 23,
            quiet_to: 8,
            autostart: false,
            start_minimized: false,
            presence_mode: 0,
            presence_custom: String::new(),
            presence_scroll: true,
            presence_interval: 30,
            bio_clock: false,
            base_bio: None,
            look: Look::default(),
        }
    }
}

pub struct Store {
    conn: Connection,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS accounts (
                id INTEGER PRIMARY KEY, name TEXT NOT NULL, color TEXT, pfphash TEXT,
                last_used INTEGER NOT NULL, session_valid INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS prefs (account INTEGER PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS rooms (account INTEGER NOT NULL, id INTEGER NOT NULL, json TEXT NOT NULL,
                PRIMARY KEY(account, id));
             CREATE TABLE IF NOT EXISTS messages (account INTEGER NOT NULL, seq INTEGER NOT NULL, room INTEGER NOT NULL,
                json TEXT NOT NULL, PRIMARY KEY(account, seq));
             CREATE TABLE IF NOT EXISTS profiles (account INTEGER NOT NULL, id INTEGER NOT NULL, json TEXT NOT NULL,
                PRIMARY KEY(account, id));
             CREATE TABLE IF NOT EXISTS snapshots (account INTEGER PRIMARY KEY, saved_at INTEGER NOT NULL);",
        )?;
        Ok(Self { conn })
    }

    // ---- accounts -------------------------------------------------------

    pub fn accounts(&self) -> Result<Vec<AccountRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, color, pfphash, last_used, session_valid FROM accounts ORDER BY last_used DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(AccountRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                pfphash: r.get(3)?,
                last_used: r.get(4)?,
                session_valid: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn upsert_account(&self, a: &AccountRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts (id, name, color, pfphash, last_used, session_valid) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name,
                color=COALESCE(excluded.color, accounts.color), pfphash=COALESCE(excluded.pfphash, accounts.pfphash),
                last_used=excluded.last_used, session_valid=excluded.session_valid",
            params![a.id, a.name, a.color, a.pfphash, a.last_used, a.session_valid as i64],
        )?;
        Ok(())
    }

    pub fn set_session_valid(&self, id: UserId, valid: bool) -> Result<()> {
        self.conn.execute("UPDATE accounts SET session_valid=?2 WHERE id=?1", params![id, valid as i64])?;
        Ok(())
    }

    pub fn touch_account(&self, id: UserId) -> Result<()> {
        self.conn.execute("UPDATE accounts SET last_used=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    /// Removes the account and everything cached for it.
    pub fn remove_account(&self, id: UserId) -> Result<()> {
        self.clear_cache(id)?;
        self.conn.execute("DELETE FROM prefs WHERE account=?1", [id])?;
        self.conn.execute("DELETE FROM accounts WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn active_account(&self) -> Result<Option<UserId>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key='active_account'", [], |r| r.get::<_, String>(0))
            .optional()?
            .and_then(|v| v.parse().ok()))
    }

    pub fn set_active_account(&self, id: Option<UserId>) -> Result<()> {
        match id {
            Some(id) => self.conn.execute(
                "INSERT INTO meta (key, value) VALUES ('active_account', ?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [id.to_string()],
            )?,
            None => self.conn.execute("DELETE FROM meta WHERE key='active_account'", [])?,
        };
        Ok(())
    }

    // ---- preferences ----------------------------------------------------

    /// Account 0 holds app-wide preferences.
    pub fn preferences(&self, account: UserId) -> Result<Preferences> {
        let json: Option<String> =
            self.conn.query_row("SELECT json FROM prefs WHERE account=?1", [account], |r| r.get(0)).optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    pub fn set_preferences(&self, account: UserId, p: &Preferences) -> Result<()> {
        self.conn.execute(
            "INSERT INTO prefs (account, json) VALUES (?1, ?2) ON CONFLICT(account) DO UPDATE SET json=excluded.json",
            params![account, serde_json::to_string(p)?],
        )?;
        Ok(())
    }

    // ---- cache ----------------------------------------------------------

    pub fn save_snapshot(&mut self, account: UserId, rooms: &[Room], messages: &[Message], profiles: &[Profile]) -> Result<()> {
        // Keep only the newest N messages per room.
        let mut per_room: HashMap<RoomId, usize> = HashMap::new();
        let mut keep: Vec<&Message> = Vec::new();
        for m in messages.iter().rev() {
            let n = per_room.entry(m.room).or_default();
            if *n < CACHED_MESSAGES_PER_ROOM {
                *n += 1;
                keep.push(m);
            }
        }
        keep.reverse();

        let tx = self.conn.transaction()?;
        for t in ["rooms", "messages", "profiles"] {
            tx.execute(&format!("DELETE FROM {t} WHERE account=?1"), [account])?;
        }
        {
            let mut ins = tx.prepare("INSERT INTO rooms (account, id, json) VALUES (?1, ?2, ?3)")?;
            for r in rooms {
                ins.execute(params![account, r.id, serde_json::to_string(r)?])?;
            }
            let mut ins = tx.prepare("INSERT INTO messages (account, seq, room, json) VALUES (?1, ?2, ?3, ?4)")?;
            for (i, m) in keep.iter().enumerate() {
                ins.execute(params![account, i as i64, m.room, serde_json::to_string(m)?])?;
            }
            let mut ins = tx.prepare("INSERT INTO profiles (account, id, json) VALUES (?1, ?2, ?3)")?;
            for p in profiles {
                ins.execute(params![account, p.id, serde_json::to_string(p)?])?;
            }
        }
        tx.execute(
            "INSERT INTO snapshots (account, saved_at) VALUES (?1, ?2) ON CONFLICT(account) DO UPDATE SET saved_at=excluded.saved_at",
            params![account, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_snapshot(&self, account: UserId) -> Result<Snapshot> {
        let mut snap = Snapshot::default();
        let mut st = self.conn.prepare("SELECT json FROM rooms WHERE account=?1")?;
        for j in st.query_map([account], |r| r.get::<_, String>(0))? {
            snap.rooms.push(serde_json::from_str(&j?)?);
        }
        let mut st = self.conn.prepare("SELECT json FROM messages WHERE account=?1 ORDER BY seq")?;
        for j in st.query_map([account], |r| r.get::<_, String>(0))? {
            snap.messages.push(serde_json::from_str(&j?)?);
        }
        let mut st = self.conn.prepare("SELECT json FROM profiles WHERE account=?1")?;
        for j in st.query_map([account], |r| r.get::<_, String>(0))? {
            snap.profiles.push(serde_json::from_str(&j?)?);
        }
        snap.saved_at = self
            .conn
            .query_row("SELECT saved_at FROM snapshots WHERE account=?1", [account], |r| r.get(0))
            .optional()?;
        Ok(snap)
    }

    pub fn clear_cache(&self, account: UserId) -> Result<()> {
        for t in ["rooms", "messages", "profiles", "snapshots"] {
            self.conn.execute(&format!("DELETE FROM {t} WHERE account=?1"), [account])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kordus_api::{MessageType, Role};

    fn msg(room: RoomId, i: i64) -> Message {
        Message { id: Some(i), created: Some(i as f64), kind: MessageType::User, room, text: format!("m{i}"), user: None, extra: None, resolve: None }
    }

    #[test]
    fn accounts_roundtrip_and_ordering() {
        let s = Store::in_memory().unwrap();
        s.upsert_account(&AccountRecord { id: 1, name: "a".into(), color: None, pfphash: None, last_used: 10, session_valid: true }).unwrap();
        s.upsert_account(&AccountRecord { id: 2, name: "b".into(), color: Some("#fff".into()), pfphash: None, last_used: 20, session_valid: true }).unwrap();
        s.set_session_valid(1, false).unwrap();
        let a = s.accounts().unwrap();
        assert_eq!(a[0].id, 2);
        assert!(!a[1].session_valid);
        s.set_active_account(Some(2)).unwrap();
        assert_eq!(s.active_account().unwrap(), Some(2));
        s.remove_account(2).unwrap();
        assert_eq!(s.accounts().unwrap().len(), 1);
    }

    #[test]
    fn snapshot_caps_per_room_and_roundtrips() {
        let mut s = Store::in_memory().unwrap();
        let rooms = vec![Room { id: 30, name: "hall".into(), summary: String::new(), ordering: 2, minrole: Role::User }];
        let mut msgs: Vec<Message> = (0..400).map(|i| msg(30, i)).collect();
        msgs.push(msg(31, 1000));
        s.save_snapshot(7, &rooms, &msgs, &[]).unwrap();
        let snap = s.load_snapshot(7).unwrap();
        assert_eq!(snap.rooms, rooms);
        assert_eq!(snap.messages.len(), CACHED_MESSAGES_PER_ROOM + 1);
        assert_eq!(snap.messages.first().unwrap().id, Some(100));
        assert!(snap.saved_at.is_some());
        s.clear_cache(7).unwrap();
        assert!(s.load_snapshot(7).unwrap().messages.is_empty());
    }

    #[test]
    fn preferences_default_like_web_client() {
        let s = Store::in_memory().unwrap();
        let p = s.preferences(0).unwrap();
        assert!(p.is_4by3);
        s.set_preferences(0, &Preferences { is_4by3: false, ..p }).unwrap();
        assert!(!s.preferences(0).unwrap().is_4by3);
    }
}
