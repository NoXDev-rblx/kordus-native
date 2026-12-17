//! Drives the real socket worker against a local server that replays the
//! frames observed from kordusclient.com.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use kordus_api::socket::{self, Command, Event, SocketConfig};
use kordus_api::Presence;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message as Ws;

const OPEN: &str = r#"0{"sid":"QaHYkxCWYL4yKDZ6ABAD","upgrades":[],"pingTimeout":20000,"pingInterval":25000,"maxPayload":1000000}"#;

async fn next_event(rx: &mut mpsc::UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("event in time").expect("channel open")
}

#[tokio::test]
async fn full_session_against_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (seen_tx, mut seen) = mpsc::unbounded_channel::<String>();

    tokio::spawn(async move {
        // First connection: full session, then the server drops it.
        for round in 0..2 {
            let (tcp, _) = listener.accept().await.unwrap();
            let seen_tx = seen_tx.clone();
            let ws = tokio_tungstenite::accept_hdr_async(tcp, |req: &Request, resp: Response| {
                let cookie = req.headers().get("cookie").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
                let origin = req.headers().get("origin").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
                seen_tx.send(format!("cookie:{cookie}")).unwrap();
                seen_tx.send(format!("origin:{origin}")).unwrap();
                Ok(resp)
            })
            .await
            .unwrap();
            let (mut tx, mut rx) = ws.split();
            tx.send(Ws::Text(OPEN.into())).await.unwrap();
            // expect "40"
            let m = rx.next().await.unwrap().unwrap();
            assert_eq!(m.to_text().unwrap(), "40");
            tx.send(Ws::Text(r#"40{"sid":"x"}"#.into())).await.unwrap();
            let init = rx.next().await.unwrap().unwrap().to_text().unwrap().to_owned();
            seen_tx.send(init).unwrap();
            if round == 0 {
                tx.send(Ws::Text(r#"42["rooms",[{"id":30,"minrole":0,"name":"hall","ordering":2,"summary":"the hall. for chatting!"}]]"#.into())).await.unwrap();
                tx.send(Ws::Text(r##"42["history",[{"created":1797527801.187,"id":127153,"room":30,"text":"hi","type":0,"user":{"color":"#38fa97","id":961,"name":"Pavlovvn","role":0}}]]"##.into())).await.unwrap();
                tx.send(Ws::Text("2".into())).await.unwrap();
                // pong, then whatever the client sends next
                for _ in 0..3 {
                    let f = rx.next().await.unwrap().unwrap().to_text().unwrap().to_owned();
                    seen_tx.send(f).unwrap();
                }
                tx.send(Ws::Text(r#"42["message",{"created":1797527831.3,"id":127154,"resolve":"abc","room":30,"text":"yo","type":0,"user":{"id":325,"name":"me","role":0}}]"#.into())).await.unwrap();
                tx.send(Ws::Text(r#"42["delete",[127153]]"#.into())).await.unwrap();
                tx.send(Ws::Text(r#"42["profiles",[{"id":325,"status":1,"room":30}]]"#.into())).await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
                // Drop the connection to force a reconnect.
                drop(tx);
                drop(rx);
            } else {
                // After reconnect the client must resend its room and status.
                for _ in 0..2 {
                    let f = rx.next().await.unwrap().unwrap().to_text().unwrap().to_owned();
                    seen_tx.send(f).unwrap();
                }
                // Then reject with a Socket.IO connect error on the next round would be another test.
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    });

    let config = SocketConfig { url: format!("ws://{addr}/socket.io/?EIO=4&transport=websocket"), origin: "https://kordusclient.com".into(), cookie: "session=abc".into() };
    let (handle, mut events) = socket::spawn(config);

    assert_eq!(next_event(&mut events).await, Event::Connecting { attempt: 1 });
    assert_eq!(seen.recv().await.unwrap(), "cookie:session=abc");
    assert_eq!(seen.recv().await.unwrap(), "origin:https://kordusclient.com");
    assert_eq!(next_event(&mut events).await, Event::Connected);
    assert_eq!(seen.recv().await.unwrap(), r#"42["init",0.0]"#);

    match next_event(&mut events).await {
        Event::Rooms(r) => assert_eq!(r[0].name, "hall"),
        e => panic!("{e:?}"),
    }
    match next_event(&mut events).await {
        Event::History(h) => assert_eq!(h[0].id, Some(127153)),
        e => panic!("{e:?}"),
    }
    assert_eq!(seen.recv().await.unwrap(), "3", "client answers ping");

    handle.send(Command::RoomChange(30));
    handle.send(Command::Status(Presence::Online));
    assert_eq!(seen.recv().await.unwrap(), r#"42["roomchange",30]"#);
    assert_eq!(seen.recv().await.unwrap(), r#"42["status",2]"#);

    match next_event(&mut events).await {
        Event::Message(m) => assert_eq!(m.resolve.as_deref(), Some("abc")),
        e => panic!("{e:?}"),
    }
    assert_eq!(next_event(&mut events).await, Event::Deleted(vec![127153]));
    match next_event(&mut events).await {
        Event::Profiles(p) => assert_eq!(p[0].status, Some(Presence::Away)),
        e => panic!("{e:?}"),
    }
    match next_event(&mut events).await {
        Event::Disconnected { .. } => {}
        e => panic!("{e:?}"),
    }
    assert_eq!(next_event(&mut events).await, Event::Connecting { attempt: 2 });
    assert_eq!(next_event(&mut events).await, Event::Connected);
    let _ = seen.recv().await; // cookie
    let _ = seen.recv().await; // origin
    // Reconnect asks only for messages newer than the newest one received.
    assert_eq!(seen.recv().await.unwrap(), r#"42["init",1797527831.3]"#);
    assert_eq!(seen.recv().await.unwrap(), r#"42["roomchange",30]"#);
    assert_eq!(seen.recv().await.unwrap(), r#"42["status",2]"#);

    handle.send(Command::Shutdown);
    assert_eq!(next_event(&mut events).await, Event::Stopped);
}

#[tokio::test]
async fn connect_error_is_reported_as_rejection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let (mut tx, mut rx) = ws.split();
        tx.send(Ws::Text(OPEN.into())).await.unwrap();
        let _ = rx.next().await;
        tx.send(Ws::Text(r#"44{"message":"Connection rejected by server"}"#.into())).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    });
    let config = SocketConfig { url: format!("ws://{addr}/socket.io/?EIO=4&transport=websocket"), origin: "https://kordusclient.com".into(), cookie: "session=bad".into() };
    let (_handle, mut events) = socket::spawn(config);
    assert_eq!(next_event(&mut events).await, Event::Connecting { attempt: 1 });
    assert_eq!(next_event(&mut events).await, Event::Rejected("Connection rejected by server".into()));
    assert_eq!(next_event(&mut events).await, Event::Stopped);
}
