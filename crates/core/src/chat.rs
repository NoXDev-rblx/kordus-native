//! Client-side chat state, mirroring the web client's bookkeeping
//! (rooms, unread counters, pending echoes, profiles, permissions).

use std::collections::{BTreeMap, HashMap};

use kordus_api::*;
#[allow(unused_imports)]
use std::result::Result;

/// Messages rendered per page (web client: `MESSAGES_PAGINATION_AMOUNT`).
pub const PAGE_SIZE: usize = 256;

#[derive(Debug, Clone)]
pub struct RoomState {
    pub room: Room,
    pub unread: usize,
    pub mentions: usize,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub msg: Message,
    /// Local echo id while waiting for the server copy.
    pub pending: Option<String>,
    /// Position in the room where the unread separator goes (set on switch).
    pub local_only: bool,
}

#[derive(Debug, Default)]
pub struct Ingest {
    pub mentioned_me: bool,
    pub shown_in_current: bool,
}

#[derive(Debug)]
pub struct ChatModel {
    pub me: Me,
    pub my_color: Option<String>,
    pub rooms: BTreeMap<RoomId, RoomState>,
    pub messages: Vec<ChatMessage>,
    pub profiles: HashMap<UserId, Profile>,
    pub current: Option<RoomId>,
    pub history_received: bool,
    /// True while what is displayed came from the local cache, not the server.
    pub from_cache: bool,
    pub cache_saved_at: Option<i64>,
    /// Messages of the current room to render (grows by PAGE_SIZE on scroll up).
    pub visible_limit: usize,
    /// Absolute index into the current room's messages where the unread separator goes.
    pub unread_index: Option<usize>,
}

impl ChatModel {
    pub fn new(me: Me) -> Self {
        let mut profiles = HashMap::new();
        profiles.insert(
            me.id,
            Profile {
                id: me.id,
                status: Presence::Online,
                room: None,
                user: User { id: Some(me.id), name: Some(me.name.clone()), role: Some(me.role), ..Default::default() },
                full: false,
            },
        );
        Self {
            me,
            my_color: None,
            rooms: BTreeMap::new(),
            messages: Vec::new(),
            profiles,
            current: None,
            history_received: false,
            from_cache: false,
            cache_saved_at: None,
            visible_limit: PAGE_SIZE,
            unread_index: None,
        }
    }

    pub fn load_cache(&mut self, snap: kordus_storage::Snapshot) {
        for r in snap.rooms {
            self.rooms.insert(r.id, RoomState { room: r, unread: 0, mentions: 0 });
        }
        self.messages = snap.messages.into_iter().map(|m| ChatMessage { msg: m, pending: None, local_only: false }).collect();
        for p in snap.profiles {
            // Presence from the cache is not current: show everyone offline until the server says otherwise.
            let mut p = p;
            if p.id != self.me.id {
                p.status = Presence::Offline;
            }
            self.profiles.insert(p.id, p);
        }
        self.from_cache = true;
        self.cache_saved_at = snap.saved_at;
    }

    pub fn sorted_rooms(&self) -> Vec<&RoomState> {
        let mut v: Vec<&RoomState> = self.rooms.values().collect();
        v.sort_by_key(|r| (r.room.ordering, r.room.id));
        v
    }

    pub fn current_room(&self) -> Option<&RoomState> {
        self.current.and_then(|id| self.rooms.get(&id))
    }

    pub fn can_write_current(&self) -> bool {
        self.current_room().is_some_and(|r| r.room.minrole <= self.me.role) && !self.is_banned()
    }

    pub fn is_banned(&self) -> bool {
        self.banned_for().is_some()
    }

    /// Seconds remaining on a ban.
    pub fn banned_for(&self) -> Option<f64> {
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
        self.me.banned.filter(|b| *b > now).map(|b| b - now)
    }

    /// Applies a `rooms` event. Returns the room to switch to, if the current one changed.
    pub fn apply_rooms(&mut self, rooms: Vec<Room>, preferred: Option<RoomId>) -> Option<RoomId> {
        let ids: Vec<RoomId> = rooms.iter().map(|r| r.id).collect();
        self.rooms.retain(|id, _| ids.contains(id));
        for r in rooms {
            match self.rooms.get_mut(&r.id) {
                Some(s) => s.room = r,
                None => {
                    self.rooms.insert(r.id, RoomState { room: r, unread: 0, mentions: 0 });
                }
            }
        }
        let current_valid = self.current.is_some_and(|c| self.rooms.contains_key(&c));
        if current_valid {
            return None;
        }
        let target = preferred
            .filter(|p| self.rooms.contains_key(p))
            .or_else(|| self.sorted_rooms().first().map(|r| r.room.id));
        target
    }

    /// Applies `history`. The first history after (re)connecting with an empty
    /// `init` is authoritative and replaces cached messages.
    pub fn apply_history(&mut self, msgs: Vec<Message>) {
        if self.from_cache || !self.history_received {
            let pending: Vec<ChatMessage> = self.messages.drain(..).filter(|m| m.pending.is_some() || m.local_only).collect();
            self.messages = msgs.into_iter().map(|m| ChatMessage { msg: m, pending: None, local_only: false }).collect();
            self.messages.extend(pending);
            self.from_cache = false;
            self.cache_saved_at = None;
        } else {
            // Reconnect: messages since the newest one we had.
            for m in msgs {
                let dup = m.id.is_some() && self.messages.iter().rev().take(512).any(|c| c.msg.id == m.id);
                if !dup {
                    self.messages.push(ChatMessage { msg: m, pending: None, local_only: false });
                }
            }
        }
        self.history_received = true;
    }

    /// Applies a live `message`. `focused` = window has focus.
    pub fn ingest(&mut self, msg: Message, focused: bool) -> Ingest {
        let mut out = Ingest::default();
        if let Some(resolve) = &msg.resolve {
            self.messages.retain(|m| m.pending.as_deref() != Some(resolve.as_str()));
        }
        let mentioned = self.history_received && msg.mentions(self.me.id);
        let in_current = Some(msg.room) == self.current || msg.is_global();
        if let Some(r) = self.rooms.get_mut(&msg.room) {
            if mentioned {
                r.mentions += 1;
            }
            if self.history_received && (!in_current || !focused) {
                r.unread += 1;
            }
        }
        out.mentioned_me = mentioned;
        out.shown_in_current = in_current;
        self.messages.push(ChatMessage { msg, pending: None, local_only: false });
        out
    }

    pub fn push_local(&mut self, msg: Message, pending: Option<String>) {
        self.messages.push(ChatMessage { msg, pending, local_only: true });
    }

    pub fn delete(&mut self, ids: &[MessageId]) {
        self.messages.retain(|m| !m.msg.id.is_some_and(|id| ids.contains(&id)));
    }

    /// Merges `profiles`. Returns avatar hashes that appeared.
    pub fn apply_profiles(&mut self, updates: Vec<ProfileUpdate>) -> Vec<String> {
        let mut hashes = Vec::new();
        for u in updates {
            let p = self.profiles.entry(u.id).or_insert_with(|| Profile { id: u.id, ..Default::default() });
            let before = p.user.pfphash.clone();
            p.merge(&u);
            if p.user.pfphash != before {
                if let Some(h) = &p.user.pfphash {
                    hashes.push(h.clone());
                }
            }
            if u.id == self.me.id {
                if let Some(user) = &u.user {
                    if let Some(r) = user.role {
                        self.me.role = r;
                    }
                    if let Some(n) = &user.name {
                        self.me.name = n.clone();
                    }
                    if user.color.is_some() {
                        self.my_color = user.color.clone();
                    }
                }
            }
        }
        hashes
    }

    /// Switches room and returns true if it changed.
    /// `/clear`: drops a room's messages from this view (the server keeps them).
    pub fn clear_room(&mut self, id: RoomId) {
        self.messages.retain(|m| m.msg.room != id);
        if let Some(r) = self.rooms.get_mut(&id) {
            r.unread = 0;
            r.mentions = 0;
        }
        self.unread_index = None;
    }

    pub fn switch_room(&mut self, id: RoomId) -> bool {
        let changed = self.current != Some(id);
        self.current = Some(id);
        self.visible_limit = PAGE_SIZE;
        let total = self.room_messages(id).count();
        self.unread_index = None;
        if let Some(r) = self.rooms.get_mut(&id) {
            if r.unread > 0 {
                self.unread_index = Some(total.saturating_sub(r.unread));
            }
            r.unread = 0;
            r.mentions = 0;
        }
        changed
    }

    /// Window lost focus: put the separator after the last message (web: blur handler).
    pub fn mark_blur(&mut self) {
        if let Some(room) = self.current {
            self.unread_index = Some(self.room_messages(room).count());
        }
    }

    /// Window regained focus: drop the separator if nothing arrived meanwhile.
    pub fn mark_focus(&mut self) {
        if let Some(room) = self.current {
            if self.unread_index == Some(self.room_messages(room).count()) {
                self.unread_index = None;
            }
        }
        self.mark_current_read();
    }

    pub fn mark_current_read(&mut self) {
        if let Some(r) = self.current.and_then(|c| self.rooms.get_mut(&c)) {
            r.unread = 0;
            r.mentions = 0;
        }
    }

    /// All messages for a room (including global), oldest first.
    pub fn room_messages(&self, room: RoomId) -> impl DoubleEndedIterator<Item = &ChatMessage> {
        let staff_room = self.rooms.get(&room).is_some_and(|r| r.room.minrole > Role::User);
        self.messages.iter().filter(move |m| {
            (m.msg.room == room || m.msg.is_global())
                && !(staff_room && m.msg.extra.as_ref().and_then(|e| e.welcome).unwrap_or(false))
        })
    }

    /// The page of messages to render for the current room, the absolute index
    /// of its first element, and whether older ones exist.
    pub fn visible(&self) -> (Vec<&ChatMessage>, usize, bool) {
        let Some(room) = self.current else { return (Vec::new(), 0, false) };
        let all: Vec<&ChatMessage> = self.room_messages(room).collect();
        let start = all.len().saturating_sub(self.visible_limit);
        (all[start..].to_vec(), start, start > 0)
    }

    pub fn users_in(&self, room: RoomId) -> Vec<&Profile> {
        let mut v: Vec<&Profile> = self
            .profiles
            .values()
            .filter(|p| p.status != Presence::Offline && p.room == Some(room) && p.user.name.is_some())
            .collect();
        // Admins first, then mods (web: order = 3 - role), then by name for stability.
        v.sort_by(|a, b| {
            b.user.role().cmp(&a.user.role()).then_with(|| a.user.display_name().to_lowercase().cmp(&b.user.display_name().to_lowercase()))
        });
        v
    }

    pub fn people_in(&self, room: RoomId) -> usize {
        self.profiles.values().filter(|p| p.status != Presence::Offline && p.room == Some(room)).count()
    }

    pub fn online_in(&self, room: RoomId) -> usize {
        self.profiles.values().filter(|p| p.status == Presence::Online && p.room == Some(room)).count()
    }

    pub fn any_mentions(&self) -> bool {
        self.rooms.values().any(|r| r.mentions > 0)
    }

    pub fn total_unread(&self) -> usize {
        self.rooms.values().map(|r| r.unread).sum()
    }

    pub fn can_delete(&self, m: &Message) -> bool {
        let Some(_) = m.id else { return false };
        let author = m.user.as_ref();
        let author_role = author.map(|u| u.role()).unwrap_or_default();
        let is_mine = author.and_then(|u| u.id) == Some(self.me.id);
        let shoot = m.extra.as_ref().and_then(|e| e.shoot).unwrap_or(false);
        (self.me.role >= Role::Moderator && author_role <= self.me.role) || (is_mine && !shoot)
    }

    pub fn can_report(&self, m: &Message) -> bool {
        let Some(u) = m.user.as_ref() else { return false };
        m.id.is_some() && u.id.is_some() && u.id != Some(self.me.id) && u.role() < Role::Administrator
    }

    /// Profiles worth caching (those with a name).
    pub fn cacheable_profiles(&self) -> Vec<Profile> {
        self.profiles.values().filter(|p| p.user.name.is_some()).cloned().collect()
    }

    pub fn server_messages(&self) -> Vec<Message> {
        self.messages.iter().filter(|m| !m.local_only).map(|m| m.msg.clone()).collect()
    }

    /// Rules room: the first room whose name contains "rules" (web client heuristic).
    pub fn rules_room(&self) -> Option<RoomId> {
        self.sorted_rooms().into_iter().find(|r| r.room.name.to_lowercase().contains("rules")).map(|r| r.room.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Me {
        Me { id: 325, name: "me".into(), role: Role::User, banned: None }
    }
    fn room(id: RoomId, ordering: i64, minrole: Role) -> Room {
        Room { id, name: format!("r{id}"), summary: String::new(), ordering, minrole }
    }
    fn msg(id: i64, room: RoomId, author: UserId) -> Message {
        Message {
            id: Some(id),
            created: Some(id as f64),
            kind: MessageType::User,
            room,
            text: "x".into(),
            user: Some(User { id: Some(author), name: Some("u".into()), role: Some(Role::User), ..Default::default() }),
            extra: None,
            resolve: None,
        }
    }

    #[test]
    fn rooms_pick_lowest_ordering_or_preferred() {
        let mut c = ChatModel::new(me());
        assert_eq!(c.apply_rooms(vec![room(30, 2, Role::User), room(29, 0, Role::Administrator)], None), Some(29));
        let mut c = ChatModel::new(me());
        assert_eq!(c.apply_rooms(vec![room(30, 2, Role::User), room(29, 0, Role::Administrator)], Some(30)), Some(30));
        c.switch_room(30);
        assert_eq!(c.apply_rooms(vec![room(30, 2, Role::User)], None), None);
        assert_eq!(c.apply_rooms(vec![room(31, 2, Role::User)], None), Some(31));
    }

    #[test]
    fn unread_and_mentions() {
        let mut c = ChatModel::new(me());
        c.apply_rooms(vec![room(30, 0, Role::User), room(31, 1, Role::User)], None);
        c.switch_room(30);
        c.apply_history(vec![]);
        c.ingest(msg(1, 31, 9), true);
        let mut m = msg(2, 31, 9);
        m.extra = Some(MessageExtra { mentions: Some(vec![325]), ..Default::default() });
        assert!(c.ingest(m, true).mentioned_me);
        assert_eq!(c.rooms[&31].unread, 2);
        assert_eq!(c.rooms[&31].mentions, 1);
        c.ingest(msg(3, 30, 9), true);
        assert_eq!(c.rooms[&30].unread, 0);
        c.ingest(msg(4, 30, 9), false);
        assert_eq!(c.rooms[&30].unread, 1);
        c.switch_room(31);
        assert_eq!(c.unread_index, Some(0));
        assert_eq!(c.rooms[&31].unread, 0);
    }

    #[test]
    fn pending_echo_is_resolved() {
        let mut c = ChatModel::new(me());
        c.apply_rooms(vec![room(30, 0, Role::User)], None);
        c.switch_room(30);
        c.apply_history(vec![]);
        c.push_local(msg(0, 30, 325), Some("abc".into()));
        let mut server = msg(10, 30, 325);
        server.resolve = Some("abc".into());
        c.ingest(server, true);
        assert_eq!(c.messages.len(), 1);
        assert!(c.messages[0].pending.is_none());
    }

    #[test]
    fn history_replaces_cache_then_appends() {
        let mut c = ChatModel::new(me());
        c.load_cache(kordus_storage::Snapshot { messages: vec![msg(1, 30, 9), msg(2, 30, 9)], ..Default::default() });
        assert!(c.from_cache);
        c.apply_history(vec![msg(2, 30, 9), msg(3, 30, 9)]);
        assert!(!c.from_cache);
        assert_eq!(c.messages.len(), 2);
        c.apply_history(vec![msg(3, 30, 9), msg(4, 30, 9)]);
        assert_eq!(c.messages.iter().map(|m| m.msg.id.unwrap()).collect::<Vec<_>>(), vec![2, 3, 4]);
    }

    #[test]
    fn permissions_match_web_client() {
        let mut c = ChatModel::new(me());
        let mine = msg(1, 30, 325);
        let other = msg(2, 30, 9);
        assert!(c.can_delete(&mine));
        assert!(!c.can_delete(&other));
        assert!(c.can_report(&other));
        assert!(!c.can_report(&mine));
        let mut shot = mine.clone();
        shot.extra = Some(MessageExtra { shoot: Some(true), ..Default::default() });
        assert!(!c.can_delete(&shot));
        c.me.role = Role::Moderator;
        assert!(c.can_delete(&other));
        let mut admin = other.clone();
        admin.user.as_mut().unwrap().role = Some(Role::Administrator);
        assert!(!c.can_delete(&admin));
        assert!(!c.can_report(&admin));
    }

    #[test]
    fn pagination() {
        let mut c = ChatModel::new(me());
        c.apply_rooms(vec![room(30, 0, Role::User)], None);
        c.switch_room(30);
        c.apply_history((0..600).map(|i| msg(i, 30, 9)).collect());
        let (v, start, more) = c.visible();
        assert_eq!(v.len(), PAGE_SIZE);
        assert_eq!(start, 600 - PAGE_SIZE);
        assert!(more);
        c.visible_limit += PAGE_SIZE * 2;
        let (v, _, more) = c.visible();
        assert_eq!(v.len(), 600);
        assert!(!more);
    }

    #[test]
    fn welcome_hidden_in_staff_rooms() {
        let mut c = ChatModel::new(me());
        c.apply_rooms(vec![room(29, 0, Role::Administrator), room(30, 1, Role::User)], None);
        let mut w = msg(1, -1, 0);
        w.extra = Some(MessageExtra { welcome: Some(true), ..Default::default() });
        c.apply_history(vec![w]);
        assert_eq!(c.room_messages(29).count(), 0);
        assert_eq!(c.room_messages(30).count(), 1);
    }
}
