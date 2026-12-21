# Feature Checklist

Scope = what the Kordus web client does (inspected 2026-12-17). Status:
✅ implemented · 🧪 implemented, awaiting a live test on Windows · ⏸ not implemented (reason given).

| Feature (web client) | Kordus Native | Notes |
|---|---|---|
| Steam sign-in | 🧪 | Steam QR sign-in, then Kordus's own OpenID confirmation (AUTHENTICATION.md) |
| Persistent session, auto-restore | 🧪 | Cookie in Windows Credential Manager; checked with `GET /` on start |
| Session expiry → sign in again | ✅ | Redirect to `/login` or a refused socket clears the saved session |
| Log out | ✅ | Calls `/logout`, deletes the credential and cache |
| Multiple accounts / switcher | ✅ | Accounts screen + Settings → Accounts (native addition, required by the project brief) |
| Room list, order, unread "(n)", red when mentioned | ✅ | |
| "N people are here" | ✅ | |
| Read-only staff rooms | ✅ | Composer hidden when `minrole` > your role |
| Room header "name \| summary" + live date/time | ✅ | |
| Message history (all retained), 256 per page, load older on scroll | ✅ | |
| Live messages, deletes | ✅ | |
| Message types: user, error, announcement, activity, MOTD | ✅ | |
| Formatting `**b**` `*i*` `_i_` `__u__`, `\` escapes | ✅ | Same parser rules, unit-tested |
| `%user%` / `%mention%`, highlight when you're mentioned | ✅ | Clickable → profile |
| Pending echo (30% opacity until the server confirms) | ✅ | |
| Unread separator, window title "(n!) Kordus Client" | ✅ | Plus taskbar flash on a mention while unfocused |
| Hover: timestamp, report, delete (same permission rules) | ✅ | Shift = delete without confirmation |
| Report dialog with reason | ✅ | |
| Composer: 400 chars, Enter sends, Shift+Enter newline, B/I/U | ✅ | |
| Slash-command popup, Tab completion, `/help` (local) | ✅ | `/me`, `/shoot`, `/tower` are sent to the server |
| Room users: avatar, name, Online/Away, role tint | ✅ | Avatars from Steam CDN, cached on disk |
| "N users online" | ✅ | |
| Presence: Online / Away after 15 min idle (+10 when unfocused) | ✅ | Same thresholds as the web client |
| Profile popup: role banner, avatar, joined date, ID, Tester/Gambler, bio, owned games | ✅ | |
| Edit name (16 chars, allowed charset, confirmation) | ✅ | |
| Edit bio (400 chars, saved on close) | ✅ | |
| Name color picker (16 random HSL swatches) | ✅ | |
| Rules acceptance dialog | ✅ | Stored per account locally, like the web client's localStorage |
| Ban state: "Banned for …", composer hidden | ✅ | From the page's `me.banned` and the `ego` event |
| Settings: 4:3 aspect ratio | ✅ | With the side banner art |
| Settings: Download my data | ✅ | Saved to your Downloads folder |
| Settings: Delete my account (DELETE / GAMBLE) | ✅ | Same delays and server event |
| Privacy policy link | ✅ | Opens in the system browser |
| Reconnect after network loss | ✅ | Backoff 1–30 s; resumes with `init(since)` |
| Offline start from cache | ✅ | Clearly labelled as saved data until the server answers |
| Sound effects (+ volume, incoming-sound toggle) | ✅ | Same `/static/audio/*.opus` files (downloaded + cached), same pitch/variance table and `SFX_INC` rules; decoded with `opus-pure`, played with `rodio` |
| Status: Online / Do not disturb | ✅ native | DND is local: mutes incoming sounds, pings, notifications and taskbar flashing. The server only knows Online/Away, so others still see you online |
| Desktop notification on ping | ✅ native | Windows toast when you are mentioned and the window is not focused (off in DND) |
| Tray icon, close to tray | ✅ native | Windows: closing hides the window, connection stays up; tray menu Open / Online / Do not disturb / Quit |
| Imgur images inline | ✅ native | i.imgur.com/ID.ext and imgur.com/ID links (max 3 per message, downscaled, click opens the link). Albums/galleries need imgur's API and stay links. Toggle in Settings |
| Clickable web links | ✅ native | `http(s)://` links open in the system browser |
| Twemoji emoji + picker | ✅ native | Bundled Twemoji 16 (converted to COLRv0 by `tools/twemoji_colr0.py`, CC-BY 4.0) used for emoji in messages and bios; picker with 9 groups and name search. The text box itself uses the system emoji font |
| Typing indicators | ⏸ | Mentioned in the privacy policy but not present in the current client or protocol |
| Moderator tools beyond delete (ban UI) | ⏸ | Not visible to a regular account; could not be inspected |
| Marquee / custom style / admin HTML in messages | ⏸ | Rendered as plain text on purpose (no HTML engine) |
| Easter eggs | ⏸ | Intentionally not reproduced |
| Mobile layout | n/a | Desktop app; window has a minimum size instead |

## v0.4.0
- Settings in tabs: General, Appearance, Chat, Notifications, Rich presence, Accounts.
- Five themes: Kordus, Terminal, IRC Classic (`[time] <nick>` lines), Blurple and Aubergine (grouped messages with avatars).
- Reply from the hover menu: sends `*Reply to @name "quote"*` on the first line; replies show as a quote line.
- Rich presence in the bio: custom text, detected app or Steam game, or the Spotify song (scrolling a few characters per update), plus local time and uptime. Updates at most every 20 s (default 30 s) and only when the text changes; the original bio is restored on quit or when turned off.
- Search the room (Ctrl+F), jump to a room (Ctrl+K), Alt+Up/Down between rooms, jump-to-latest button, copy message, per-room drafts.
- Hide activity lines, 12/24-hour clock, UI scale, quiet hours, start with Windows, start hidden in the tray.

## v0.5.0
- KordusBot (`kordusbot.exe`): mini-games with the `kb!` prefix. See KORDUSBOT.md.
- Custom servers: Settings > General > Server (or `--server URL`). The address is checked for a Socket.IO server first; each server keeps its own accounts, sign-ins and settings. kordus-cli and kordusbot follow the same setting.
- Hover a message for an `@` button that mentions its author.
