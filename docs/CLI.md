# kordus-cli

A terminal client for scripts and bots. It uses the same protocol, sign-in and
saved accounts as the desktop app (same SQLite account list, same OS keyring
entries). The session cookie is never printed or written outside the keyring.

## Commands

| Command | What it does |
|---|---|
| `kordus-cli login` | Steam QR sign-in in the terminal; saves the account (also visible in the desktop app) |
| `kordus-cli accounts` / `use <name>` / `logout` | Manage accounts; `--account <name or id>` works on every command |
| `kordus-cli rooms [--json]` | List rooms |
| `kordus-cli send -r hall hello there` | Send one message, wait for the server's confirmation, print it as JSON |
| `kordus-cli listen [-r hall] [--history]` | Print events as JSON lines until stopped |
| `kordus-cli bot [-r hall] [--min-interval 1500]` | Events as JSON lines on stdout, commands as JSON lines on stdin |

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
