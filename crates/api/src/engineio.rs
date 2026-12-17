//! Minimal Engine.IO v4 / Socket.IO v5 packet codec (text frames only;
//! Kordus sends no binary packets).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    /// `0{...}` Engine.IO open handshake.
    Open(OpenInfo),
    /// `1` Engine.IO close.
    Close,
    /// `2` server ping (EIO4: server pings, client pongs).
    Ping,
    /// `3`
    Pong,
    /// `6` noop.
    Noop,
    /// `40{...}` Socket.IO connect acknowledged.
    Connect,
    /// `41` Socket.IO disconnect from server.
    Disconnect,
    /// `42[name, ...args]` event, optionally with ack id `42<id>[...]`.
    Event { name: String, args: Vec<Value>, ack: Option<u64> },
    /// `43<id>[...]` acknowledgement.
    Ack { id: u64, args: Vec<Value> },
    /// `44{...}` connect error (e.g. unauthenticated).
    ConnectError(Value),
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenInfo {
    pub sid: String,
    #[serde(default)]
    pub ping_interval: u64,
    #[serde(default)]
    pub ping_timeout: u64,
    #[serde(default)]
    pub max_payload: u64,
}

pub fn decode(frame: &str) -> Packet {
    let mut chars = frame.chars();
    match chars.next() {
        Some('0') => match serde_json::from_str::<OpenInfo>(&frame[1..]) {
            Ok(o) => Packet::Open(o),
            Err(_) => Packet::Unknown(frame.to_owned()),
        },
        Some('1') => Packet::Close,
        Some('2') => Packet::Ping,
        Some('3') => Packet::Pong,
        Some('6') => Packet::Noop,
        Some('4') => decode_socketio(&frame[1..]),
        _ => Packet::Unknown(frame.to_owned()),
    }
}

fn decode_socketio(s: &str) -> Packet {
    let Some(kind) = s.chars().next() else { return Packet::Unknown(s.to_owned()) };
    let rest = &s[1..];
    // Optional namespace ("/ns,") — Kordus uses the default namespace only.
    let rest = if rest.starts_with('/') {
        rest.split_once(',').map(|(_, r)| r).unwrap_or("")
    } else {
        rest
    };
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    let ack = if digits > 0 { rest[..digits].parse().ok() } else { None };
    let body = &rest[digits..];
    match kind {
        '0' => Packet::Connect,
        '1' => Packet::Disconnect,
        '2' => match serde_json::from_str::<Value>(body) {
            Ok(Value::Array(mut a)) if !a.is_empty() => match a.remove(0) {
                Value::String(name) => Packet::Event { name, args: a, ack },
                _ => Packet::Unknown(s.to_owned()),
            },
            _ => Packet::Unknown(s.to_owned()),
        },
        '3' => match (ack, serde_json::from_str::<Value>(body)) {
            (Some(id), Ok(Value::Array(args))) => Packet::Ack { id, args },
            _ => Packet::Unknown(s.to_owned()),
        },
        '4' => Packet::ConnectError(serde_json::from_str(body).unwrap_or(Value::Null)),
        _ => Packet::Unknown(s.to_owned()),
    }
}

/// Encode a Socket.IO event as an Engine.IO message frame.
pub fn encode_event(name: &str, args: &[Value], ack: Option<u64>) -> String {
    let mut arr = Vec::with_capacity(args.len() + 1);
    arr.push(Value::String(name.to_owned()));
    arr.extend_from_slice(args);
    let body = serde_json::to_string(&Value::Array(arr)).expect("json values always serialize");
    match ack {
        Some(id) => format!("42{id}{body}"),
        None => format!("42{body}"),
    }
}

pub const CONNECT: &str = "40";
pub const PONG: &str = "3";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_observed_frames() {
        let open = decode(r#"0{"sid":"QaHYkxCWYL4yKDZ6ABAD","upgrades":["websocket"],"pingTimeout":20000,"pingInterval":25000,"maxPayload":1000000}"#);
        match open {
            Packet::Open(o) => {
                assert_eq!(o.ping_interval, 25000);
                assert_eq!(o.ping_timeout, 20000);
            }
            p => panic!("{p:?}"),
        }
        assert_eq!(decode(r#"40{"sid":"kuD_bqGSom_F6Q28ABAE"}"#), Packet::Connect);
        assert_eq!(decode("2"), Packet::Ping);
        assert_eq!(decode("6"), Packet::Noop);
        match decode(r#"42["profiles",[{"id":325,"status":2}]]"#) {
            Packet::Event { name, args, ack } => {
                assert_eq!(name, "profiles");
                assert_eq!(args[0][0]["id"], 325);
                assert_eq!(ack, None);
            }
            p => panic!("{p:?}"),
        }
    }

    #[test]
    fn decodes_acks_and_errors() {
        assert_eq!(decode("4312[true]"), Packet::Ack { id: 12, args: vec![json!(true)] });
        assert_eq!(decode(r#"44{"message":"unauthorized"}"#), Packet::ConnectError(json!({"message":"unauthorized"})));
    }

    #[test]
    fn encodes_events() {
        assert_eq!(encode_event("init", &[json!(0)], None), r#"42["init",0]"#);
        assert_eq!(encode_event("deleteaccount", &[json!("normal"), json!(0)], Some(3)), r#"423["deleteaccount","normal",0]"#);
    }
}
