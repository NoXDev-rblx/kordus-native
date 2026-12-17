# Reverse Engineering Log

Inspection date: 2026-12-17. Method: the account owner signed in through Steam in a browser
they control; the page's own source, its network requests and its in-memory state were read
with developer tooling. No credentials or cookies were copied out of the browser.

Legend: **[VERIFIED]** observed directly · **[POLICY]** stated in the privacy policy ·
**[ASSUMPTION]** inferred, not observed.

## Stack
- [VERIFIED] Server: Flask, Flask-Login, Flask-SocketIO, Requests (listed in the in-app Credits).
- [VERIFIED] Client: a single server-rendered HTML page with inline JS and CSS, plus
  `/static/socket.io.min.js` (Socket.IO v4 client, Engine.IO protocol 4). No framework, no bundle.
- [VERIFIED] Realtime: one Socket.IO connection to `wss://kordusclient.com/socket.io/?EIO=4`.
  Handshake: `{"sid":…,"upgrades":["websocket"],"pingTimeout":20000,"pingInterval":25000,"maxPayload":1000000}`.
  The browser starts with long-polling and upgrades to WebSocket.
- [VERIFIED] There is **no REST/JSON API**. Every data operation is a Socket.IO event (see API_DISCOVERY.md).

## Pages and routes [VERIFIED]
| Route | Behaviour |
|---|---|
| `/` | App shell when signed in; 302 → `/login` when not |
| `/login` | Steam sign-in page |
| `/callback` | Steam OpenID return target; 302 → `/` after setting the session |
| `/logout` | Ends the session (navigated to by the Log out button) |
| `/takeout` | Data download ("Download my data"), opened in a new window |
| `/privacypolicy.html` | Privacy policy |
| `/static/…` | Font `F25_Bank_Printer.woff2/.ttf`, `banner.png`, `sits_small.png`, `kordus.gif`, `icons/{unsorted,buckshot,split,machine}.png`, `audio/*.opus` |

## Bootstrap data embedded in `/` [VERIFIED]
The server renders the signed-in user into the page script:
```js
const me = { id: 325, name: "wylotdev", role: 0, banned: 1793466807.76243 };
```
`banned` is a Unix timestamp (seconds); the user is banned while it is in the future.
The command list is rendered into the page too: `help` (client-only), `me [message]`,
`shoot (user)`, `tower`. Commands are sent as ordinary chat text.

## UI structure [VERIFIED]
Three-column grid (16rem | 1fr | 16rem), optional 4:3 frame with side banners:
- **CHAT ROOMS** panel: room buttons (name + "N people are here"), unread count "(n)" prefix,
  red when mentioned; footer buttons **Settings | Profile | Log out**.
- **Messages** panel: header bar "room name | summary" and the date/time; message list;
  hovering a message shows its timestamp and **report** / **delete** buttons.
- **Composer**: 400-char textarea, SEND button, B / I / U formatting buttons; slash-command
  popup; status line "Connected as: <name>" and "Online: N mins" (or "Banned for …").
  Rooms with `minrole` above the user's role are read-only (composer hidden).
- **ROOM USERS** panel: users in the current room with avatar, name and Online/Away dot;
  footer "N users online".
- Dialogs: Settings, Profile (name, color, bio, owned games), Pick a color, Report a message,
  Delete account (DELETE or 50/50 GAMBLE), Rules acceptance (shown until accepted, stored locally).
- Profile popup on clicking a name: role banner, avatar, name, "Joined YYYY-MM-DD", "ID #n",
  Tester/Gambler badge for ids ≤ 255, bio, owned games.

## Message rendering rules [VERIFIED]
- Types: 0 user, 1 error (red), 2 announcement (gold #E4BA00, 1.6em bold, `*** ` prefix),
  3 activity (grey italic), 4 MOTD (#b1b1b1).
- Formatting: `**bold**`, `*italic*`, `_italic_`, `__underline__`, `\` escapes.
- `%user%` / `%mention%` placeholders are replaced, in order, by `extra.users[]`.
  A mention of yourself is highlighted (white background, black text).
- `extra.marquee` scrolls the text; `extra.style` adds inline CSS (admin only in practice);
  `extra.dangerous_html` renders raw HTML for admins. **Kordus Native renders these as plain text.**
- `extra.welcome` messages are hidden in staff-only rooms.
- Pending echo: the client shows its own message at 30% opacity with a random `pending` id
  and removes it when the server's copy arrives with the same id in `resolve`.

## Presence [VERIFIED]
`status` 2 = Online, 1 = Away, 0 = offline (hidden). The client reports Away after 15 min
without focus/mouse/keyboard activity (10 min if the tab is hidden), checked every 60 s.

## Not observed
- Typing indicators: the privacy policy mentions them, but the current client sends and
  handles no typing event. **Not implemented.**
- Rate limits: none visible in the client; server-side limits are unknown.
- Images/attachments in messages: not supported by the product.
- Moderator/admin tools beyond deleting messages: this account is a regular user. Ban flows
  ("Ban details" in the policy) are server-side and could not be inspected.
- Sound effects: the web client plays `.opus` UI sounds. Not reproduced yet (see FEATURES.md).
- Easter eggs (hidden dialog that loads an extra script) are intentionally not reproduced.

## Product rules relevant to a third-party client [VERIFIED, from #rules]
Rule 7: automated accounts must say so (e.g. "bot" in the name), and "automations or client
modifications must still follow the rules, respect people's privacy, and not be disruptive."
Kordus Native is a user-driven client and sends exactly the events the web client sends.
