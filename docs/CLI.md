# kordus: Kordus in the terminal

`kordus` is a full chat client for the terminal, plus a few subcommands for
scripts and bots. It shares accounts with the desktop app.

## Install (Linux)

```sh
install -m 755 kordus-linux-x86_64 ~/.local/bin/kordus   # any distro, statically linked
kordus login      # shows a QR code; scan it in the Steam app (Steam Guard > scan)
kordus            # open the chat
```

The session is kept in your desktop keyring (GNOME Keyring, KWallet or another
Secret Service), never in a file. On a server without a keyring, use the
Windows or desktop build to run bots instead.

## The chat client

`kordus` (or `kordus -r "factory floor"` to open a room first).

| Key | |
|---|---|
| Enter | send |
| Tab / Shift+Tab, Ctrl+N / Ctrl+P, Alt+↑/↓ | next / previous room |
| `@na` + Tab | complete a name |
| ↑ / ↓ in an empty line | your earlier messages |
| PgUp / PgDn, mouse wheel | scroll; Esc jumps back down |
| Ctrl+A / Ctrl+E, Ctrl+U, Ctrl+W | start / end of line, delete to start, delete word |
| Ctrl+L | hide or show the people list |
| Ctrl+C | quit |

Commands: `/join room`, `/reply name` (quotes their last message, like the
desktop app's reply), `/keys`, `/quit`. Anything else starting with `/`
(`/help`, `/me`, `/shoot`, `/tower`…) goes to the server as usual.
A ping rings the terminal bell (`--no-bell` to turn it off). Colors, bold,
italic and underline follow the site's formatting.

# kordus

A terminal client for scripts and bots. It uses the same protocol, sign-in and
saved accounts as the desktop app (same SQLite account list, same OS keyring
entries). The session cookie is never printed or written outside the keyring.

## Commands

| Command | What it does |
|---|---|
| `kordus login` | Steam QR sign-in in the terminal; saves the account (also visible in the desktop app) |
| `kordus accounts` / `use <name>` / `logout` | Manage accounts; `--account <name or id>` works on every command |
| `kordus rooms [--json]` | List rooms |
| `kordus send -r hall hello there` | Send one message, wait for the server's confirmation, print it as JSON |
| `kordus listen [-r hall] [--history]` | Print events as JSON lines until stopped |
| `kordus bot [-r hall] [--min-interval 1500]` | Events as JSON lines on stdout, commands as JSON lines on stdin |

## Events (stdout, one JSON object per line)

`ready` (your id and the room list), `message` (`message` object as the server sends it, plus `room_name`),
`deleted` (`ids`), `profiles` (presence/profile updates), `rooms`, `connected`, `disconnected`, `rejected`, `stopped`, `error`.

## Bot commands (stdin)

```json
{"op":"send","text":"hello","room":"hall"}
{"op":"join","room":"hall"}
{"op":"status","value":"online"}
{"op":"delete","id":123}
{"op":"profile","id":42}
{"op":"rooms"}
{"op":"quit"}
```

A line that is not JSON is sent as a message to the current room. Sends are
spaced at least `--min-interval` ms apart (minimum 500 ms). See
`examples/echo_bot.py` for a complete bot.

## Rules

A bot acts as your account. Follow the Kordus rules (the `* RULES` room); the
server's own limits and moderation apply to bots like anyone else. Nothing in
the CLI bypasses them.
