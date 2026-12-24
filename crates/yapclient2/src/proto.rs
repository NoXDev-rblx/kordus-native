//! How YapClient2 uses the Discord server.
//!
//! - **Chat** (text channels in the visible category): every message goes out
//!   through the bot as `**name** ` `` `steamid` `` `: text`. Clients show the
//!   name from the registry for that Steam ID, so a renamed user's old
//!   messages update too. In Discord itself it still reads fine.
//! - **Registry** channel: one bot message per user, edited when their name
//!   changes: `{"yc2":"register","steam_id":"…","name":"…"}`.
//! - **Status** channel: one bot message per user, edited every few minutes:
//!   `{"yc2":"status","steam_id":"…","status":"online","t":1766540000}`.
//!   A status older than [`STALE_SECS`] counts as offline.

use serde::{Deserialize, Serialize};

/// Channel layout of the server.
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "yc2", rename_all = "lowercase")]
pub enum Record {
    Register { steam_id: String, name: String },
    Status { steam_id: String, status: Status, t: i64 },
}

impl Record {
    pub fn steam_id(&self) -> &str {
        match self {
            Record::Register { steam_id, .. } | Record::Status { steam_id, .. } => steam_id,
        }
    }

    pub fn to_content(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn parse(content: &str) -> Option<Record> {
        let r: Record = serde_json::from_str(content.trim().trim_matches('`')).ok()?;
        is_steam_id(r.steam_id()).then_some(r)
    }
}

pub fn is_steam_id(s: &str) -> bool {
    s.len() == 17 && s.starts_with("7656") && s.chars().all(|c| c.is_ascii_digit())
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

pub fn chat_content(name: &str, steam_id: &str, text: &str) -> String {
    format!("**{}** `{}`: {}", clean_name(name), steam_id, text)
}

/// A chat message written by YapClient2: (name, steam id, text).
pub fn parse_chat(content: &str) -> Option<(&str, &str, &str)> {
    let rest = content.strip_prefix("**")?;
    let (name, rest) = rest.split_once("** `")?;
    let (id, text) = rest.split_once("`: ")?;
    is_steam_id(id).then_some((name, id, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_round_trip() {
        let c = chat_content("al*ice", "76561198000000001", "hi **there**");
        assert_eq!(c, "**alice** `76561198000000001`: hi **there**");
        assert_eq!(parse_chat(&c), Some(("alice", "76561198000000001", "hi **there**")));
        assert_eq!(parse_chat("**bold** `x`: no"), None);
        assert_eq!(parse_chat("plain"), None);
    }

    #[test]
    fn records_round_trip() {
        let r = Record::Status { steam_id: "76561198000000001".into(), status: Status::Dnd, t: 5 };
        let c = r.to_content();
        assert_eq!(c, r#"{"yc2":"status","steam_id":"76561198000000001","status":"dnd","t":5}"#);
        assert_eq!(Record::parse(&c), Some(r));
        let reg = Record::Register { steam_id: "76561198000000001".into(), name: "alice".into() };
        assert_eq!(Record::parse(&format!("`{}`", reg.to_content())), Some(reg));
        assert_eq!(Record::parse(r#"{"yc2":"register","steam_id":"123","name":"x"}"#), None);
    }
}
