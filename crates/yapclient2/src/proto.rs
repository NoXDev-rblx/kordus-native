//! How YapClient2 uses the Discord server.
//!
//! - **Chat** (text channels in the visible category): every message goes out
//!   through the bot as `**name** ` `` `userid` `` `: text`. Clients show the
//!   name from the registry for that Steam ID, so a renamed user's old
//!   messages update too. In Discord itself it still reads fine.
//! - **Registry** channel: one bot message per user, edited when their name
//!   changes: `{"yc2":"register","id":"…","name":"…","salt":"…","pin":"…"}`.
//!   `pin` is a salted, slow PBKDF2 hash of the PIN, never the PIN itself.
//! - **Status** channel: one bot message per user, edited every few minutes:
//!   `{"yc2":"status","id":"…","status":"online","t":1766540000}`.
//!   A status older than [`STALE_SECS`] counts as offline.
//! - **Roles**, also in the registry: `{"yc2":"role","id":"…","role":"moderator","by":"…"}`.
//!   One bot message per person, edited when it changes. It only counts when
//!   `by` is an Administrator. The first Administrator is made from Discord
//!   itself (not through the app) by posting `--admin <username>` in the registry.
//! - **Read-only** channels: someone posts `--readonly` in the channel from
//!   Discord itself. `--readwrite` (or deleting the message) undoes it.
//!   Moderators and Administrators can still write there.
//! - **Servers**: a server is a Discord category. Its text channels are the
//!   server's channels. The IDs can be changed in Settings.

use serde::{Deserialize, Serialize};

/// Default channel layout (changeable in Settings).
pub const STATUS_CHANNEL: &str = "1585456935162093729";
pub const REGISTRY_CHANNEL: &str = "1585456956263366696";
/// Category whose text channels people can chat in.
pub const CHAT_CATEGORY: &str = "1585456471762800651";

/// How often a running client refreshes its status, and when it goes stale.
pub const HEARTBEAT_SECS: u64 = 240;
pub const STALE_SECS: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Online,
    Away,
    Dnd,
    Offline,
}

impl Status {
    pub const PICKABLE: [Status; 3] = [Status::Online, Status::Away, Status::Dnd];
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Status::Online => "Online",
            Status::Away => "Away",
            Status::Dnd => "Do not disturb",
            Status::Offline => "Offline",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Member,
    Supporter,
    Moderator,
    Admin,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Member, Role::Supporter, Role::Moderator, Role::Admin];

    pub fn from_word(w: &str) -> Option<Role> {
        Some(match w.to_ascii_lowercase().as_str() {
            "member" | "none" => Role::Member,
            "supporter" => Role::Supporter,
            "moderator" | "mod" => Role::Moderator,
            "admin" | "administrator" => Role::Admin,
            _ => return None,
        })
    }

    /// IRC-style prefix for the user list.
    pub fn prefix(self) -> &'static str {
        match self {
            Role::Member => "",
            Role::Supporter => "+",
            Role::Moderator => "@",
            Role::Admin => "&",
        }
    }

    pub fn can_write_readonly(self) -> bool {
        self >= Role::Moderator
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Role::Member => "Member",
            Role::Supporter => "Supporter",
            Role::Moderator => "Moderator",
            Role::Admin => "Administrator",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "yc2", rename_all = "lowercase")]
pub enum Record {
    Register { id: String, name: String, salt: String, pin: String },
    Status { id: String, status: Status, t: i64 },
    Role { id: String, role: Role, by: String },
}

impl Record {
    pub fn id(&self) -> &str {
        match self {
            Record::Register { id, .. } | Record::Status { id, .. } | Record::Role { id, .. } => id,
        }
    }

    pub fn to_content(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn parse(content: &str) -> Option<Record> {
        let r: Record = serde_json::from_str(content.trim().trim_matches('`')).ok()?;
        is_user_id(r.id()).then_some(r)
    }
}

/// Commands typed in Discord itself (not through the app).
#[derive(Debug, Clone, PartialEq)]
pub enum DiscordCommand {
    ReadOnly(bool),
    Role(String, Role),
}

pub fn parse_discord_command(content: &str) -> Option<DiscordCommand> {
    let mut w = content.split_whitespace();
    let cmd = w.next()?;
    let rest: Vec<&str> = w.collect();
    match (cmd.to_ascii_lowercase().as_str(), rest.as_slice()) {
        ("--readonly", []) => Some(DiscordCommand::ReadOnly(true)),
        ("--readwrite", []) => Some(DiscordCommand::ReadOnly(false)),
        // The target is a username or a user id; the app looks it up.
        ("--admin", [who]) => Some(DiscordCommand::Role((*who).into(), Role::Admin)),
        ("--role", [who, role]) => Some(DiscordCommand::Role((*who).into(), Role::from_word(role)?)),
        _ => None,
    }
}

/// Works out everyone's role. `discord` are roles set from Discord itself,
/// oldest first; `records` are the app's role records. A record counts only
/// when the person who set it is an Administrator.
pub fn resolve_roles(discord: &[(String, Role)], records: &[(String, Role, String)]) -> std::collections::HashMap<String, Role> {
    let mut roles = std::collections::HashMap::new();
    for (id, r) in discord {
        roles.insert(id.clone(), *r);
    }
    let base = roles.clone();
    // Grants can chain (an admin made by another admin), so repeat until settled.
    for _ in 0..8 {
        let mut next = base.clone();
        for (id, r, by) in records {
            if roles.get(by) == Some(&Role::Admin) && id != by {
                next.insert(id.clone(), *r);
            }
        }
        if next == roles {
            break;
        }
        roles = next;
    }
    roles.retain(|_, r| *r != Role::Member);
    roles
}

/// User ids are 16 random lowercase hex digits, made when an account is created.
pub fn is_user_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

pub fn new_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("no randomness available");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// PINs are 4 to 12 digits.
pub fn valid_pin(pin: &str) -> bool {
    (4..=12).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit())
}

/// How many PBKDF2 rounds a PIN gets. Slow on purpose: the hashes sit in a
/// Discord channel, so guessing should cost as much as possible.
pub const PIN_ROUNDS: u32 = 300_000;

pub fn hash_pin(pin: &str, salt: &str) -> String {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pin.as_bytes(), format!("yapclient2:{salt}").as_bytes(), PIN_ROUNDS, &mut out);
    out.iter().map(|x| format!("{x:02x}")).collect()
}

/// Compares without stopping at the first difference.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Removes characters that would break the `**name**` wrapper.
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '~' | '|' | '\n' | '\r')).collect();
    let n = n.trim();
    if n.is_empty() {
        "someone".into()
    } else {
        n.chars().take(32).collect()
    }
}

pub fn chat_content(name: &str, id: &str, text: &str) -> String {
    format!("**{}** `{}`: {}", clean_name(name), id, text)
}

/// A chat message written by YapClient2: (name, user id, text).
pub fn parse_chat(content: &str) -> Option<(&str, &str, &str)> {
    let rest = content.strip_prefix("**")?;
    let (name, rest) = rest.split_once("** `")?;
    let (id, text) = rest.split_once("`: ")?;
    is_user_id(id).then_some((name, id, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_round_trip() {
        let c = chat_content("al*ice", "0123456789abcdef", "hi **there**");
        assert_eq!(c, "**alice** `0123456789abcdef`: hi **there**");
        assert_eq!(parse_chat(&c), Some(("alice", "0123456789abcdef", "hi **there**")));
        assert_eq!(parse_chat("**bold** `x`: no"), None);
        assert_eq!(parse_chat("plain"), None);
    }

    #[test]
    fn discord_commands_and_roles() {
        let a = "aaaaaaaaaaaaaaaa";
        let b = "bbbbbbbbbbbbbbbb";
        let c = "cccccccccccccccc";
        assert_eq!(parse_discord_command(" --readonly "), Some(DiscordCommand::ReadOnly(true)));
        assert_eq!(parse_discord_command("--readonly please"), None);
        assert_eq!(parse_discord_command(&format!("--admin {a}")), Some(DiscordCommand::Role(a.into(), Role::Admin)));
        assert_eq!(parse_discord_command(&format!("--role {b} mod")), Some(DiscordCommand::Role(b.into(), Role::Moderator)));
        assert_eq!(parse_discord_command("--admin"), None);
        assert_eq!(parse_discord_command("--role bob king"), None);
        // a is admin from Discord; a makes b admin; b makes c a moderator.
        // c (not admin) tries to make itself admin through a record from b... no: from c.
        let recs = vec![(c.to_string(), Role::Moderator, b.to_string()), (b.to_string(), Role::Admin, a.to_string()), (a.to_string(), Role::Member, c.to_string())];
        let r = resolve_roles(&[(a.into(), Role::Admin)], &recs);
        assert_eq!(r.get(a), Some(&Role::Admin));
        assert_eq!(r.get(b), Some(&Role::Admin));
        assert_eq!(r.get(c), Some(&Role::Moderator));
        // Nobody is admin: records do nothing.
        assert!(resolve_roles(&[], &recs).is_empty());
    }

    #[test]
    fn pins() {
        assert!(valid_pin("1234") && valid_pin("123456789012"));
        assert!(!valid_pin("123") && !valid_pin("12a4") && !valid_pin("1234567890123"));
        let salt = new_hex(16);
        assert_eq!(salt.len(), 32);
        let h = hash_pin("4321", &salt);
        assert!(same(&h, &hash_pin("4321", &salt)));
        assert!(!same(&h, &hash_pin("4322", &salt)));
        assert!(!same(&h, &hash_pin("4321", &new_hex(16))));
        assert!(is_user_id(&new_hex(8)));
    }

    #[test]
    fn records_round_trip() {
        let r = Record::Status { id: "0123456789abcdef".into(), status: Status::Dnd, t: 5 };
        let c = r.to_content();
        assert_eq!(c, r#"{"yc2":"status","id":"0123456789abcdef","status":"dnd","t":5}"#);
        assert_eq!(Record::parse(&c), Some(r));
        let reg = Record::Register { id: "0123456789abcdef".into(), name: "alice".into(), salt: "s".into(), pin: "h".into() };
        assert_eq!(Record::parse(&format!("`{}`", reg.to_content())), Some(reg));
        assert_eq!(Record::parse(r#"{"yc2":"register","id":"123","name":"x","salt":"s","pin":"h"}"#), None);
    }
}
