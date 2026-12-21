//! Persistent Socket.IO connection to Kordus with automatic reconnection.
//!
//! The worker runs on Tokio and talks to the UI through two channels, so the
//! UI thread never blocks on the network.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, http::HeaderValue, Message as WsMessage};
use tracing::{debug, info, warn};

use crate::engineio::{self, Packet};
use crate::models::*;
use crate::{ApiError, USER_AGENT};

/// Profile fields accepted by the `update` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    Name,
    Bio,
    /// Value is `"h,s,l"`.
    Color,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    RoomChange(RoomId),
    Chat { room: RoomId, message: String, pending: Option<String> },
    Status(Presence),
    Profile(UserId),
    Delete(MessageId),
    Report(MessageId, String),
    Update(ProfileField, String),
    /// `gamble` = the 50/50 variant; `room` is where the result is announced.
    DeleteAccount { gamble: bool, room: RoomId },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connecting { attempt: u32 },
    Connected,
    Disconnected { reason: String, retry_in: Duration },
    /// The server refused the socket (handshake 401/403 or Socket.IO connect error).
    /// The caller should verify the session over HTTP; the worker has stopped.
    Rejected(String),
    Rooms(Vec<Room>),
    History(Vec<Message>),
    Message(Message),
    Deleted(Vec<MessageId>),
    Profiles(Vec<ProfileUpdate>),
    Ego(Ego),
    /// Result of `deleteaccount`: `blank == true` means the account survived the gamble.
    AccountDeleteResult { blank: bool },
    /// The worker has exited (after `Shutdown` or rejection).
    Stopped,
}

#[derive(Clone, Debug)]
pub struct SocketHandle {
    tx: mpsc::UnboundedSender<Command>,
}

impl SocketHandle {
    pub fn send(&self, cmd: Command) {
        // Errors only mean the worker already stopped; the UI learns that via `Event::Stopped`.
        let _ = self.tx.send(cmd);
    }
}

#[derive(Clone, Debug)]
pub struct SocketConfig {
    pub url: String,
    pub origin: String,
    /// `Cookie` header value for kordusclient.com. Never logged.
    pub cookie: String,
}

impl SocketConfig {
    pub fn kordus(cookie: String) -> Self {
        Self {
            url: format!("{}://{}/socket.io/?EIO=4&transport=websocket", if crate::server().secure { "wss" } else { "ws" }, crate::server().host),
            origin: crate::base_url().to_owned(),
            cookie,
        }
    }
}

/// Spawns the connection worker on the current Tokio runtime.
pub fn spawn(config: SocketConfig) -> (SocketHandle, mpsc::UnboundedReceiver<Event>) {
    let (handle, rx, fut) = connect(config);
    tokio::spawn(fut);
    (handle, rx)
}

/// Creates the connection without spawning it: the caller drives the returned
/// future on its executor (used by the UI, whose runtime owns all tasks).
pub fn connect(
    config: SocketConfig,
) -> (SocketHandle, mpsc::UnboundedReceiver<Event>, impl std::future::Future<Output = ()> + Send + 'static) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel();
    (SocketHandle { tx: cmd_tx }, ev_rx, worker(config, cmd_rx, ev_tx))
}

struct State {
    /// Newest `created` seen, used for `init` on reconnect (same as the web client).
    last_created: f64,
    initialized: bool,
    room: Option<RoomId>,
    status: Option<Presence>,
    next_ack: u64,
    pending_delete_ack: Option<u64>,
}

enum Outcome {
    Shutdown,
    Rejected(String),
    Lost(String),
}

async fn worker(config: SocketConfig, mut cmds: mpsc::UnboundedReceiver<Command>, events: mpsc::UnboundedSender<Event>) {
    let mut st = State { last_created: 0.0, initialized: false, room: None, status: None, next_ack: 0, pending_delete_ack: None };
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let _ = events.send(Event::Connecting { attempt });
        let started = Instant::now();
        let outcome = run_once(&config, &mut st, &mut cmds, &events).await;
        match outcome {
            Outcome::Shutdown => break,
            Outcome::Rejected(reason) => {
                warn!("socket rejected by server");
                let _ = events.send(Event::Rejected(reason));
                break;
            }
            Outcome::Lost(reason) => {
                if started.elapsed() > Duration::from_secs(60) {
                    attempt = 1; // the connection was healthy for a while; reset backoff
                }
                let retry_in = backoff(attempt);
                info!(%reason, ?retry_in, "socket lost, reconnecting");
                let _ = events.send(Event::Disconnected { reason, retry_in });
                // Keep handling Shutdown while waiting; drop other commands (they would be stale).
                let wait = sleep(retry_in);
                tokio::pin!(wait);
                loop {
                    tokio::select! {
                        _ = &mut wait => break,
                        cmd = cmds.recv() => match cmd {
                            None | Some(Command::Shutdown) => { let _ = events.send(Event::Stopped); return; }
                            Some(Command::RoomChange(r)) => st.room = Some(r),
                            Some(Command::Status(s)) => st.status = Some(s),
                            Some(_) => {}
                        }
                    }
                }
            }
        }
    }
    let _ = events.send(Event::Stopped);
}

/// 1s, 2s, 4s … capped at 30s, with ±20% jitter.
pub fn backoff(attempt: u32) -> Duration {
    let base = 1u64 << attempt.saturating_sub(1).min(5);
    let ms = (base * 1000).min(30_000) as f64;
    let jitter = 0.8 + rand::random::<f64>() * 0.4;
    Duration::from_millis((ms * jitter) as u64)
}

async fn run_once(
    config: &SocketConfig,
    st: &mut State,
    cmds: &mut mpsc::UnboundedReceiver<Command>,
    events: &mpsc::UnboundedSender<Event>,
) -> Outcome {
    let mut req = match config.url.as_str().into_client_request() {
        Ok(r) => r,
        Err(e) => return Outcome::Lost(e.to_string()),
    };
    let headers = req.headers_mut();
    match HeaderValue::from_str(&config.cookie) {
        Ok(v) => {
            headers.insert("Cookie", v);
        }
        Err(_) => return Outcome::Rejected("stored session is malformed".into()),
    }
    headers.insert("Origin", HeaderValue::from_str(&config.origin).expect("static origin"));
    headers.insert("User-Agent", HeaderValue::from_static(USER_AGENT));

    let ws = match timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req)).await {
        Err(_) => return Outcome::Lost("connection timed out".into()),
        Ok(Err(e)) => {
            return match ApiError::from(e) {
                ApiError::SessionExpired => Outcome::Rejected("server refused the session".into()),
                other => Outcome::Lost(other.to_string()),
            }
        }
        Ok(Ok((ws, _resp))) => ws,
    };
    let (mut sink, mut stream) = ws.split();

    // Engine.IO open → wait for "0{...}"
    let mut ping_deadline = Duration::from_secs(45);
    let mut sio_connected = false;

    loop {
        tokio::select! {
            frame = timeout(ping_deadline, stream.next()) => {
                let frame = match frame {
                    Err(_) => return Outcome::Lost("server stopped responding".into()),
                    Ok(None) => return Outcome::Lost("connection closed".into()),
                    Ok(Some(Err(e))) => return Outcome::Lost(e.to_string()),
                    Ok(Some(Ok(f))) => f,
                };
                let text = match frame {
                    WsMessage::Text(t) => t.to_string(),
                    WsMessage::Close(_) => return Outcome::Lost("server closed the connection".into()),
                    WsMessage::Ping(p) => { let _ = sink.send(WsMessage::Pong(p)).await; continue; }
                    _ => continue,
                };
                match engineio::decode(&text) {
                    Packet::Open(info) => {
                        ping_deadline = Duration::from_millis(info.ping_interval + info.ping_timeout + 2_000);
                        debug!(ping_interval = info.ping_interval, "engine.io open");
                        if sink.send(WsMessage::Text(engineio::CONNECT.into())).await.is_err() {
                            return Outcome::Lost("send failed".into());
                        }
                    }
                    Packet::Ping => {
                        if sink.send(WsMessage::Text(engineio::PONG.into())).await.is_err() {
                            return Outcome::Lost("send failed".into());
                        }
                    }
                    Packet::Connect => {
                        sio_connected = true;
                        let since = if st.initialized { st.last_created } else { 0.0 };
                        let mut out = vec![engineio::encode_event("init", &[json!(since)], None)];
                        st.initialized = true;
                        if let Some(r) = st.room { out.push(engineio::encode_event("roomchange", &[json!(r)], None)); }
                        if let Some(s) = st.status { out.push(engineio::encode_event("status", &[json!(i64::from(s))], None)); }
                        for f in out {
                            if sink.send(WsMessage::Text(f.into())).await.is_err() { return Outcome::Lost("send failed".into()); }
                        }
                        let _ = events.send(Event::Connected);
                    }
                    Packet::ConnectError(v) => {
                        let msg = v.get("message").and_then(Value::as_str).unwrap_or("connection refused").to_owned();
                        return Outcome::Rejected(msg);
                    }
                    Packet::Disconnect => return Outcome::Lost("disconnected by server".into()),
                    Packet::Close => return Outcome::Lost("closed by server".into()),
                    Packet::Event { name, args, .. } => {
                        if let Some(ev) = map_event(&name, args, st) { let _ = events.send(ev); }
                    }
                    Packet::Ack { id, args } => {
                        if st.pending_delete_ack == Some(id) {
                            st.pending_delete_ack = None;
                            let blank = args.first().and_then(Value::as_bool).unwrap_or(false);
                            let _ = events.send(Event::AccountDeleteResult { blank });
                        }
                    }
                    Packet::Pong | Packet::Noop => {}
                    Packet::Unknown(_) => debug!("ignored unknown packet"),
                }
            }
            cmd = cmds.recv() => {
                let Some(cmd) = cmd else { return Outcome::Shutdown };
                if cmd == Command::Shutdown {
                    let _ = sink.send(WsMessage::Text("41".into())).await;
                    let _ = sink.close().await;
                    return Outcome::Shutdown;
                }
                if !sio_connected {
                    remember(st, &cmd);
                    continue;
                }
                let frame = encode_command(st, &cmd);
                remember(st, &cmd);
                if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                    return Outcome::Lost("send failed".into());
                }
            }
        }
    }
}

fn remember(st: &mut State, cmd: &Command) {
    match cmd {
        Command::RoomChange(r) => st.room = Some(*r),
        Command::Status(s) => st.status = Some(*s),
        _ => {}
    }
}

fn encode_command(st: &mut State, cmd: &Command) -> String {
    use engineio::encode_event as e;
    match cmd {
        Command::RoomChange(r) => e("roomchange", &[json!(r)], None),
        Command::Chat { room, message, pending } => {
            let mut obj = json!({ "room": room, "message": message });
            if let Some(p) = pending {
                obj["pending"] = json!(p);
            }
            e("chat", &[obj], None)
        }
        Command::Status(s) => e("status", &[json!(i64::from(*s))], None),
        Command::Profile(id) => e("profile", &[json!(id)], None),
        Command::Delete(id) => e("delete", &[json!(id)], None),
        Command::Report(id, reason) => e("report", &[json!(id), json!(reason)], None),
        Command::Update(field, value) => {
            let f = match field {
                ProfileField::Name => "name",
                ProfileField::Bio => "bio",
                ProfileField::Color => "color",
            };
            e("update", &[json!(f), json!(value)], None)
        }
        Command::DeleteAccount { gamble, room } => {
            let id = st.next_ack;
            st.next_ack += 1;
            st.pending_delete_ack = Some(id);
            let (kind, room) = if *gamble { ("gamble", *room) } else { ("normal", 0) };
            e("deleteaccount", &[json!(kind), json!(room)], Some(id))
        }
        Command::Shutdown => unreachable!("handled by caller"),
    }
}

fn first<T: serde::de::DeserializeOwned>(args: Vec<Value>) -> Option<T> {
    let v = args.into_iter().next()?;
    match serde_json::from_value(v) {
        Ok(t) => Some(t),
        Err(e) => {
            warn!(error = %e, "invalid payload from server");
            None
        }
    }
}

fn map_event(name: &str, args: Vec<Value>, st: &mut State) -> Option<Event> {
    let track = |st: &mut State, m: &Message| {
        if let Some(c) = m.created {
            if c > st.last_created {
                st.last_created = c;
            }
        }
    };
    match name {
        "rooms" => first(args).map(Event::Rooms),
        "history" => {
            let msgs: Vec<Message> = first(args)?;
            msgs.iter().for_each(|m| track(st, m));
            Some(Event::History(msgs))
        }
        "message" => {
            let m: Message = first(args)?;
            track(st, &m);
            Some(Event::Message(m))
        }
        "delete" => first(args).map(Event::Deleted),
        "profiles" => first(args).map(Event::Profiles),
        "ego" => first(args).map(Event::Ego),
        "kordus" => None, // debug channel, ignored by the web client too
        other => {
            debug!(event = other, "unhandled server event");
            None
        }
    }
}

// Silence an unused import warning when tracing is compiled out.
#[allow(unused)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<Command>();
    is_send::<Event>();
    let _ = tungstenite::Message::Text("".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert!(backoff(1) <= Duration::from_millis(1200));
        assert!(backoff(10) <= Duration::from_millis(36_000));
        assert!(backoff(10) >= Duration::from_millis(24_000));
    }

    #[test]
    fn encodes_commands_like_the_web_client() {
        let mut st = State { last_created: 0.0, initialized: false, room: None, status: None, next_ack: 0, pending_delete_ack: None };
        assert_eq!(
            encode_command(&mut st, &Command::Chat { room: 30, message: "hi".into(), pending: Some("abc".into()) }),
            r#"42["chat",{"message":"hi","pending":"abc","room":30}]"#
        );
        assert_eq!(encode_command(&mut st, &Command::Update(ProfileField::Color, "120,80,60".into())), r#"42["update","color","120,80,60"]"#);
        assert_eq!(encode_command(&mut st, &Command::Status(Presence::Away)), r#"42["status",1]"#);
        assert_eq!(encode_command(&mut st, &Command::DeleteAccount { gamble: false, room: 30 }), r#"420["deleteaccount","normal",0]"#);
        assert_eq!(st.pending_delete_ack, Some(0));
    }
}
