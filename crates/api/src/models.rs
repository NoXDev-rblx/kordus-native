//! Wire models. Field names match the JSON the server sends.

use serde::{Deserialize, Serialize};

pub type UserId = i64;
pub type RoomId = i64;
pub type MessageId = i64;

/// Room id used by the server for messages shown in every room.
pub const GLOBAL_ROOM: RoomId = -1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(from = "i64", into = "i64")]
pub enum Role {
    #[default]
    User,
    Moderator,
    Administrator,
}

impl From<i64> for Role {
    fn from(v: i64) -> Self {
        match v {
            2 => Role::Administrator,
            1 => Role::Moderator,
            _ => Role::User,
        }
    }
}
impl From<Role> for i64 {
    fn from(r: Role) -> i64 {
        match r {
            Role::User => 0,
            Role::Moderator => 1,
            Role::Administrator => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub id: RoomId,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub ordering: i64,
    #[serde(default, deserialize_with = "role_or_null")]
    pub minrole: Role,
}

/// A user as embedded in messages or full profiles. Every field may be null
/// for system messages (observed for `gamble` results).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub id: Option<UserId>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub role: Option<Role>,
    #[serde(default)]
    pub color: Option<String>,
    // Full-profile fields (only present in `profiles` events).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pfphash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned: Option<Vec<i64>>,
}

fn role_or_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Role, D::Error> {
    Ok(Option::<i64>::deserialize(d)?.map(Role::from).unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(from = "i64", into = "i64")]
pub enum MessageType {
    #[default]
    User,
    Error,
    Announcement,
    Activity,
    Motd,
    Unknown(i64),
}
impl From<i64> for MessageType {
    fn from(v: i64) -> Self {
        match v {
            0 => Self::User,
            1 => Self::Error,
            2 => Self::Announcement,
            3 => Self::Activity,
            4 => Self::Motd,
            o => Self::Unknown(o),
        }
    }
}
impl From<MessageType> for i64 {
    fn from(t: MessageType) -> i64 {
        match t {
            MessageType::User => 0,
            MessageType::Error => 1,
            MessageType::Announcement => 2,
            MessageType::Activity => 3,
            MessageType::Motd => 4,
            MessageType::Unknown(o) => o,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MessageExtra {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<User>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<UserId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tower: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamble: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub welcome: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marquee: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub id: Option<MessageId>,
    #[serde(default)]
    pub created: Option<f64>,
    #[serde(rename = "type", default)]
    pub kind: MessageType,
    #[serde(default)]
    pub room: RoomId,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub extra: Option<MessageExtra>,
    /// Echo of the `pending` id we sent with `chat`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve: Option<String>,
}

impl User {
    pub fn role(&self) -> Role {
        self.role.unwrap_or_default()
    }
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }
}

impl Message {
    pub fn mentions(&self, user: UserId) -> bool {
        self.extra
            .as_ref()
            .and_then(|e| e.mentions.as_ref())
            .is_some_and(|m| m.contains(&user))
    }
    pub fn is_global(&self) -> bool {
        self.room == GLOBAL_ROOM
    }
}

/// Online state as reported in `profiles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(from = "i64", into = "i64")]
pub enum Presence {
    #[default]
    Offline,
    Away,
    Online,
}
impl From<i64> for Presence {
    fn from(v: i64) -> Self {
        match v {
            2 => Self::Online,
            1 => Self::Away,
            _ => Self::Offline,
        }
    }
}
impl From<Presence> for i64 {
    fn from(p: Presence) -> i64 {
        match p {
            Presence::Offline => 0,
            Presence::Away => 1,
            Presence::Online => 2,
        }
    }
}

/// A partial profile update from the `profiles` event. Missing fields mean "unchanged".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileUpdate {
    pub id: UserId,
    #[serde(default)]
    pub status: Option<Presence>,
    #[serde(default)]
    pub room: Option<RoomId>,
    #[serde(default)]
    pub user: Option<User>,
}

/// Merged profile state kept by the client.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Profile {
    pub id: UserId,
    pub status: Presence,
    pub room: Option<RoomId>,
    pub user: User,
    /// True once a full profile (with `created`/`owned`) was received.
    pub full: bool,
}

impl Profile {
    pub fn merge(&mut self, upd: &ProfileUpdate) {
        if let Some(s) = upd.status {
            self.status = s;
        }
        if let Some(r) = upd.room {
            self.room = Some(r);
        }
        if let Some(u) = &upd.user {
            let cur = &mut self.user;
            if u.id.is_some() {
                cur.id = u.id;
            }
            if u.name.is_some() {
                cur.name = u.name.clone();
            }
            if u.role.is_some() {
                cur.role = u.role;
            }
            if u.color.is_some() {
                cur.color = u.color.clone();
            }
            if u.bio.is_some() {
                cur.bio = u.bio.clone();
            }
            if u.created.is_some() {
                cur.created = u.created;
                self.full = true;
            }
            if u.pfphash.is_some() {
                cur.pfphash = u.pfphash.clone();
            }
            if u.owned.is_some() {
                cur.owned = u.owned.clone();
            }
        }
    }
}

/// `ego` event payload.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ego {
    #[serde(default)]
    pub banned: Option<f64>,
}

/// The signed-in user, as rendered into the app page (`const me = {...}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub id: UserId,
    pub name: String,
    pub role: Role,
    /// Unix seconds until which the user is banned (may be in the past).
    pub banned: Option<f64>,
}

/// Steam app ids of the games shown on profiles, with display names.
pub const GAMES: [(i64, &str, &str); 4] = [
    (2433730, "Unsorted Horror", "unsorted"),
    (2835570, "Buckshot Roulette", "buckshot"),
    (3684610, "s.p.l.i.t", "split"),
    (4108000, "Machine Party", "machine"),
];

/// Chat commands offered by the server (rendered into the page; `help` is client-side).
pub const COMMANDS: [(&str, &str, &str); 4] = [
    ("help", "", "Show commands help"),
    ("me", "[message]", "Makes you do something"),
    ("shoot", "(user)", "Shoot someone"),
    ("tower", "", "Add a floor to the tower"),
];

pub fn avatar_url(pfphash: &str) -> String {
    format!("https://avatars.steamstatic.com/{pfphash}_medium.jpg")
}

/// Allowed characters in display names (client-side rule from the web client).
pub const NAME_CHARS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.~_-";
pub const NAME_MAX: usize = 16;
pub const MESSAGE_MAX: usize = 400;
pub const BIO_MAX: usize = 400;

pub fn sanitize_name(input: &str) -> String {
    input
        .replace(' ', "_")
        .chars()
        .filter(|c| NAME_CHARS.contains(*c))
        .take(NAME_MAX)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_observed_user_message() {
        let j = r##"{"created":1797527831.3498275,"id":127154,"resolve":"ugte8rq0kpa","room":30,
            "text":"my roommate gave me a super delicious cake just now","type":0,
            "user":{"color":"#e6ae4c","id":3608,"name":"sparkhound","role":0}}"##;
        let m: Message = serde_json::from_str(j).unwrap();
        assert_eq!(m.id, Some(127154));
        assert_eq!(m.kind, MessageType::User);
        assert_eq!(m.resolve.as_deref(), Some("ugte8rq0kpa"));
        assert_eq!(m.user.unwrap().name.as_deref(), Some("sparkhound"));
    }

    #[test]
    fn parses_system_message_with_null_user() {
        let j = r#"{"created":1796524552.575,"extra":{"gamble":"blank","users":[{"color":null,"id":340,"name":"DELETED_USER","role":0}]},
            "id":121309,"room":38,"text":"%user% gambles with their account - blank.","type":1,
            "user":{"color":null,"id":null,"name":null,"role":null}}"#;
        let m: Message = serde_json::from_str(j).unwrap();
        assert_eq!(m.kind, MessageType::Error);
        assert_eq!(m.user.unwrap().id, None);
        assert_eq!(m.extra.unwrap().gamble.as_deref(), Some("blank"));
    }

    #[test]
    fn parses_motd_without_id() {
        let j = r#"{"created":1797527805.6193988,"extra":{"welcome":true},"room":-1,"text":"*** Hello","type":4}"#;
        let m: Message = serde_json::from_str(j).unwrap();
        assert!(m.is_global());
        assert_eq!(m.kind, MessageType::Motd);
        assert_eq!(m.id, None);
    }

    #[test]
    fn merges_partial_profiles() {
        let full: ProfileUpdate = serde_json::from_str(r##"{"id":325,"status":2,"user":{"id":325,"created":1793475908.9,"name":"wylotdev","role":0,"pfphash":"958e","bio":"hi","owned":[2433730],"color":"#8139fa"}}"##).unwrap();
        let mut p = Profile { id: 325, ..Default::default() };
        p.merge(&full);
        assert!(p.full);
        assert_eq!(p.status, Presence::Online);
        let status_only: ProfileUpdate = serde_json::from_str(r#"{"id":325,"status":1,"room":30}"#).unwrap();
        p.merge(&status_only);
        assert_eq!(p.status, Presence::Away);
        assert_eq!(p.room, Some(30));
        assert_eq!(p.user.name.as_deref(), Some("wylotdev"));
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_name("hello world!!"), "hello_world");
        assert_eq!(sanitize_name("abcdefghijklmnopqrstu"), "abcdefghijklmnop");
    }
}
