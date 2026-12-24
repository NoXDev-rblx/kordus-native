//! Just enough of Discord's bot API: the gateway (live events) and a few REST
//! calls (history, sending). See https://discord.com/developers/docs.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as WsMessage;

const API: &str = "https://discord.com/api/v10";
const GATEWAY: &str = "wss://gateway.discord.gg/?v=10&encoding=json";
const USER_AGENT: &str = concat!("DiscordBot (https://github.com/NoXDev-rblx/kordus-native, ", env!("CARGO_PKG_VERSION"), ")");

/// GUILDS | GUILD_MESSAGES | MESSAGE_CONTENT. Message Content is a
/// privileged intent: turn it on for the bot in the Developer Portal.
const INTENTS: u64 = (1 << 0) | (1 << 9) | (1 << 15);

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
}

impl User {
    pub fn display(&self) -> &str {
        self.global_name.as_deref().unwrap_or(&self.username)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub id: String,
    pub channel_id: String,
    pub author: User,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub timestamp: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Channel {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Guild {
    pub id: String,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub unavailable: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Connecting,
    Ready { me: User },
    Guild(Guild),
    Message(Message),
    Deleted { channel_id: String, id: String },
    Edited { channel_id: String, id: String, content: String },
    /// The connection dropped; it retries by itself.
    Lost(String),
    /// Discord refused the token or the intents: retrying won't help.
    Fatal(String),
}

/// Runs the gateway until a fatal error, sending events to `out`.
/// Reconnects with a growing pause after a drop.
pub async fn run(token: String, mut out: iced::futures::channel::mpsc::Sender<Event>) {
    let mut backoff = 1u64;
    loop {
        let _ = out.send(Event::Connecting).await;
        match session(&token, &mut out).await {
            Ok(()) => backoff = 1,
            Err(Stop::Fatal(e)) => {
                let _ = out.send(Event::Fatal(e)).await;
                return;
            }
            Err(Stop::Retry(e)) => {
                let _ = out.send(Event::Lost(e)).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(60);
    }
}

enum Stop {
    Retry(String),
    Fatal(String),
}

async fn session(token: &str, out: &mut iced::futures::channel::mpsc::Sender<Event>) -> Result<(), Stop> {
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(GATEWAY))
        .await
        .map_err(|_| Stop::Retry("timed out connecting to Discord".into()))?
        .map_err(|e| Stop::Retry(format!("could not connect to Discord: {e}")))?;
    let (mut tx, mut rx) = ws.split();
    let mut seq: Option<u64> = None;
    let mut beat: Option<tokio::time::Interval> = None;
    let mut acked = true;
    loop {
        let next_beat = async {
            match beat.as_mut() {
                Some(b) => {
                    b.tick().await;
                }
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = next_beat => {
                if !acked {
                    return Err(Stop::Retry("Discord stopped answering".into()));
                }
                acked = false;
                tx.send(WsMessage::text(json!({"op": 1, "d": seq}).to_string())).await.map_err(|e| Stop::Retry(e.to_string()))?;
            }
            frame = rx.next() => {
                let frame = match frame {
                    Some(Ok(f)) => f,
                    Some(Err(e)) => return Err(Stop::Retry(e.to_string())),
                    None => return Err(Stop::Retry("connection closed".into())),
                };
                let text = match frame {
                    WsMessage::Text(t) => t.to_string(),
                    WsMessage::Close(c) => {
                        let code = c.as_ref().map(|c| u16::from(c.code)).unwrap_or(0);
                        return Err(match code {
                            4004 => Stop::Fatal("Discord rejected the bot token".into()),
                            4013 | 4014 => Stop::Fatal("the bot needs the Message Content intent: turn it on in the Developer Portal (Bot > Privileged Gateway Intents)".into()),
                            _ => Stop::Retry(format!("Discord closed the connection ({code})")),
                        });
                    }
                    _ => continue,
                };
                let v: Value = serde_json::from_str(&text).map_err(|e| Stop::Retry(e.to_string()))?;
                if let Some(s) = v["s"].as_u64() {
                    seq = Some(s);
                }
                match v["op"].as_u64().unwrap_or(99) {
                    10 => {
                        let ms = v["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250);
                        let mut i = tokio::time::interval(Duration::from_millis(ms));
                        i.tick().await;
                        beat = Some(i);
                        let identify = json!({"op": 2, "d": {
                            "token": token,
                            "intents": INTENTS,
                            "properties": {"os": std::env::consts::OS, "browser": "yapclient2", "device": "yapclient2"}
                        }});
                        tx.send(WsMessage::text(identify.to_string())).await.map_err(|e| Stop::Retry(e.to_string()))?;
                    }
                    11 => acked = true,
                    1 => {
                        tx.send(WsMessage::text(json!({"op": 1, "d": seq}).to_string())).await.map_err(|e| Stop::Retry(e.to_string()))?;
                    }
                    7 => return Err(Stop::Retry("Discord asked to reconnect".into())),
                    9 => return Err(Stop::Retry("session ended".into())),
                    0 => {
                        if let Some(ev) = dispatch(v["t"].as_str().unwrap_or(""), &v["d"]) {
                            if out.send(ev).await.is_err() {
                                return Ok(());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn dispatch(t: &str, d: &Value) -> Option<Event> {
    match t {
        "READY" => serde_json::from_value(d["user"].clone()).ok().map(|me| Event::Ready { me }),
        "GUILD_CREATE" => serde_json::from_value::<Guild>(d.clone()).ok().filter(|g| !g.unavailable).map(Event::Guild),
        "MESSAGE_CREATE" => serde_json::from_value(d.clone()).ok().map(Event::Message),
        "MESSAGE_DELETE" => Some(Event::Deleted { channel_id: d["channel_id"].as_str()?.to_owned(), id: d["id"].as_str()?.to_owned() }),
        "MESSAGE_UPDATE" => Some(Event::Edited {
            channel_id: d["channel_id"].as_str()?.to_owned(),
            id: d["id"].as_str()?.to_owned(),
            content: d["content"].as_str()?.to_owned(),
        }),
        _ => None,
    }
}

/// REST calls with the bot token.
#[derive(Clone)]
pub struct Rest {
    http: reqwest::Client,
    auth: String,
}

impl Rest {
    pub fn new(token: &str) -> Self {
        let http = reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(20)).build().unwrap_or_default();
        Rest { http, auth: format!("Bot {token}") }
    }

    async fn call(&self, req: reqwest::RequestBuilder) -> Result<Value, String> {
        for _ in 0..3 {
            let r = req.try_clone().ok_or("request can't be retried")?.header("Authorization", &self.auth).send().await.map_err(|e| e.to_string())?;
            let status = r.status();
            let body: Value = r.json().await.unwrap_or(Value::Null);
            if status.as_u16() == 429 {
                let wait = body["retry_after"].as_f64().unwrap_or(1.0).min(10.0);
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                continue;
            }
            if status.is_success() {
                return Ok(body);
            }
            return Err(match status.as_u16() {
                401 => "Discord rejected the bot token".into(),
                403 => "the bot isn't allowed to do that in this channel".into(),
                _ => body["message"].as_str().map(str::to_owned).unwrap_or_else(|| format!("Discord answered {status}")),
            });
        }
        Err("Discord is rate limiting, try again in a moment".into())
    }

    /// The newest `limit` messages, oldest first.
    pub async fn history(&self, channel: &str, limit: u8) -> Result<Vec<Message>, String> {
        let v = self.call(self.http.get(format!("{API}/channels/{channel}/messages?limit={limit}"))).await?;
        let mut ms: Vec<Message> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        ms.reverse();
        Ok(ms)
    }

    /// The newest `limit` messages before `before` (or the newest), oldest first.
    pub async fn history_before(&self, channel: &str, before: Option<&str>, limit: u8) -> Result<Vec<Message>, String> {
        let q = before.map(|b| format!("&before={b}")).unwrap_or_default();
        let v = self.call(self.http.get(format!("{API}/channels/{channel}/messages?limit={limit}{q}"))).await?;
        let mut ms: Vec<Message> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        ms.reverse();
        Ok(ms)
    }

    /// Replaces the text of one of the bot's own messages.
    pub async fn edit(&self, channel: &str, id: &str, content: &str) -> Result<Message, String> {
        let body = json!({"content": content, "allowed_mentions": {"parse": []}});
        let v = self.call(self.http.patch(format!("{API}/channels/{channel}/messages/{id}")).json(&body)).await?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }

    /// Sends `content`. Mentions are not resolved, so nobody can ping
    /// @everyone or roles through the relay.
    pub async fn send(&self, channel: &str, content: &str) -> Result<Message, String> {
        let body = json!({"content": content, "allowed_mentions": {"parse": []}});
        let v = self.call(self.http.post(format!("{API}/channels/{channel}/messages")).json(&body)).await?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_parses_events() {
        let m = json!({"id": "1", "channel_id": "2", "content": "yo", "timestamp": "2026-12-24T00:00:00Z",
            "author": {"id": "3", "username": "bob", "global_name": "Bob"}});
        match dispatch("MESSAGE_CREATE", &m) {
            Some(Event::Message(m)) => {
                assert_eq!(m.author.display(), "Bob");
                assert_eq!(m.content, "yo");
            }
            other => panic!("{other:?}"),
        }
        let g = json!({"id": "9", "channels": [{"id": "2", "type": 0, "name": "general", "position": 1}]});
        assert!(matches!(dispatch("GUILD_CREATE", &g), Some(Event::Guild(g)) if g.channels.len() == 1));
        assert!(dispatch("TYPING_START", &json!({})).is_none());
    }
}
