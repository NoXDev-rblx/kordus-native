//! Developer-only preview (cargo feature `preview`): fills the chat screen with
//! synthetic data so layouts can be checked without a server. Never shipped.

use std::collections::HashSet;
use std::time::Instant;

use iced::widget::text_editor;
use kordus_api::*;

use crate::app::{Conn, Session};
use crate::chat::ChatModel;

pub fn session() -> Session {
    let me = Me { id: 325, name: "native_tester".into(), role: Role::User, banned: None };
    let mut model = ChatModel::new(me);
    let rooms = vec![
        Room { id: 29, name: "* RULES".into(), summary: String::new(), ordering: 0, minrole: Role::Administrator },
        Room { id: 30, name: "hall".into(), summary: "the hall. for chatting!".into(), ordering: 2, minrole: Role::User },
        Room { id: 31, name: "factory floor".into(), summary: "the factory. for chatting!".into(), ordering: 3, minrole: Role::User },
        Room { id: 38, name: "tower".into(), summary: "do /tower to add a floor".into(), ordering: 9, minrole: Role::User },
    ];
    model.apply_rooms(rooms, Some(30));
    let user = |id, name: &str, role, color: &str| User { id: Some(id), name: Some(name.into()), role: Some(role), color: Some(color.into()), ..Default::default() };
    let a = user(1, "alpha", Role::Administrator, "#e98b49");
    let b = user(2, "bravo", Role::User, "#38fa97");
    let c = user(3, "charlie_mod", Role::Moderator, "#3962f9");
    let mut msgs = Vec::new();
    let mut id = 1000;
    let mut push = |room, kind, u: Option<User>, text: &str, extra: Option<MessageExtra>| {
        id += 1;
        msgs.push(Message { id: Some(id), created: Some(1797527000.0 + id as f64 * 30.0), kind, room, text: text.into(), user: u, extra, resolve: None });
    };
    push(-1, MessageType::Motd, None, "*** Hello native_tester, welcome to the Kordus Client!", Some(MessageExtra { welcome: Some(true), ..Default::default() }));
    for i in 0..40 {
        push(30, MessageType::User, Some(b.clone()), &format!("synthetic message number {i} with **bold**, *italic* and __underline__"), None);
    }
    push(30, MessageType::User, Some(a.clone()), "admins have a red mark 😀👍🏽 🇵🇱 ❤️ family: 👨‍👩‍👧 and **bold 🔥**", None);
    push(30, MessageType::User, Some(b.clone()), "check this https://i.imgur.com/AbCdE12.png lol", None);
    push(30, MessageType::User, Some(b.clone()), "*Reply to @alpha \"admins have a red mark 😀👍🏽 🇵🇱 ❤️ fami...\"*\nnice emoji support", None);
    push(30, MessageType::User, Some(c.clone()), "%mention% moderators have a green one", Some(MessageExtra { users: Some(vec![user(325, "native_tester", Role::User, "#8139fa")]), mentions: Some(vec![325]), ..Default::default() }));
    push(30, MessageType::Activity, Some(b.clone()), "%user% adds a floor to the tower, it is now 44 floors high.", Some(MessageExtra { users: Some(vec![b.clone()]), tower: Some("place".into()), ..Default::default() }));
    push(30, MessageType::Error, None, "%user% gambles with their account - blank.", Some(MessageExtra { users: Some(vec![b.clone()]), gamble: Some("blank".into()), ..Default::default() }));
    push(30, MessageType::Announcement, Some(a.clone()), "Server maintenance tonight", None);
    push(31, MessageType::User, Some(b.clone()), "unread in another room", None);
    model.apply_history(msgs);
    model.switch_room(30);
    model.rooms.get_mut(&31).unwrap().unread = 3;
    model.rooms.get_mut(&31).unwrap().mentions = 1;
    let profiles = vec![
        ProfileUpdate { id: 1, status: Some(Presence::Online), room: Some(30), user: Some(a) },
        ProfileUpdate { id: 2, status: Some(Presence::Away), room: Some(30), user: Some(b) },
        ProfileUpdate { id: 3, status: Some(Presence::Online), room: Some(31), user: Some(c) },
        ProfileUpdate { id: 325, status: Some(Presence::Online), room: Some(30), user: Some(user(325, "native_tester", Role::User, "#8139fa")) },
    ];
    model.apply_profiles(profiles);
    model.my_color = Some("#8139fa".into());
    Session {
        gen: 0,
        account: 325,
        cookie: kordus_auth::Secret::new(String::new()),
        model,
        socket: None,
        conn: Conn::Connected,
        composer: text_editor::Content::with_text("hello from the native client"),
        dialog: None,
        hovered: Some(44),
        sent_status: None,
        prefs: Default::default(),
        online_since: Instant::now(),
        dirty: false,
        requested_profiles: HashSet::new(),
        sent: Vec::new(),
        history_pos: None,
        highlight_input: String::new(),
        picker: std::env::var_os("KORDUS_PREVIEW_PICKER").map(|_| crate::app::Picker::default()),
        replying: std::env::var_os("KORDUS_PREVIEW_REPLY").map(|_| ("alpha".into(), "admins have a red mark...".into())),
        search: std::env::var("KORDUS_PREVIEW_SEARCH").ok(),
        switcher: std::env::var("KORDUS_PREVIEW_SWITCHER").ok(),
        drafts: Default::default(),
        away_from_bottom: std::env::var_os("KORDUS_PREVIEW_AWAY").is_some(),
        presence: Default::default(),
    }
}

/// A fake loaded imgur preview for the synthetic message.
pub fn embeds() -> Vec<(String, crate::imgur::State)> {
    let (w, h) = (480u32, 300u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 160, 255]);
        }
    }
    vec![("https://i.imgur.com/AbCdE12.png".into(), crate::imgur::State::Ready { handle: iced::widget::image::Handle::from_rgba(w, h, px), width: w, height: h })]
}
