# kordus

Kordus in your terminal. Chat from a shell, pipe messages around in scripts, or run a bot in whatever language you like.

It shares accounts with the Kordus Native desktop app, so if you're signed in there you're signed in here too.

## Install

**Linux** (any distro, it's one static file):

```sh
install -m 755 kordus-linux-x86_64 ~/.local/bin/kordus
```

**Windows:** put `kordus.exe` anywhere on your PATH.

**macOS:** `kordus` comes in the Mac download next to the app.

## Sign in

```sh
kordus login
```

A QR code shows up in the terminal. Open the Steam app on your phone, go to Steam Guard, tap "scan a QR code" and point it at the screen. You never type a password into kordus.

Your session is kept in the system keychain (Windows Credential Manager, macOS Keychain, or GNOME Keyring/KWallet on Linux), never in a plain file.

Got more than one account? `kordus accounts` lists them, `kordus use <name>` picks the default, and `--account <name>` works on any command.

## Chat

```sh
kordus                      # open the chat
kordus -r "factory floor"   # start in a room
```

Rooms on the left, chat in the middle, people on the right. The keys you'll actually use:

- **Enter** sends, **Tab** jumps to the next room
- **@na** then **Tab** finishes a name
- **↑** brings back what you sent earlier
- **PgUp/PgDn** or the mouse wheel scrolls, **Esc** jumps back to the bottom
- **Ctrl+C** quits

`/reply name` answers someone's last message with a quote, `/join room` switches rooms. Every other `/command` (`/me`, `/tower`, …) goes to the server as usual. If someone pings you, the terminal bell rings (turn it off with `--no-bell`).

## Scripts

```sh
kordus rooms                       # list rooms
kordus send -r hall "back in 5"    # send one message and exit
kordus listen -r hall              # print every new message as a line of JSON
```

`listen` is handy with `jq`:

```sh
kordus listen | jq -r 'select(.type=="message") | .message.text'
```

## Bots

A bot is any program that reads lines from stdin and prints lines to stdout. kordus handles the connection, sign-in, reconnects and rate limits. Your program just answers events.

```sh
kordus bot --room robots --prefix ! --exec "python3 dice_bot.py"
```

- `--room` is where it starts and where plain `send`s go.
- `--prefix !` turns messages like `!roll 2d6` into ready-made `command` events.
- `--exec` runs your bot and connects it to kordus. Leave it out to use kordus's own stdin and stdout instead, for example with a pipe.

Two working examples are in the download: `dice_bot.py` (Python) and `greeter_bot.js` (Node).

### What your bot receives

One JSON object per line. The ones you'll care about:

```json
{"type":"ready","me":{"id":9,"name":"John Kordus"},"room":31,"prefix":"!"}

{"type":"chat","id":5512,"room":31,"room_name":"robots",
 "author":{"id":2,"name":"alice","role":"user","color":"#38fa97"},
 "text":"hey @John Kordus","mentions_me":true,"reply":null,"mine":false}

{"type":"command","name":"roll","args":["2d6"],"rest":"2d6", ...same fields as chat...}

{"type":"sent","ref":"r1","id":5513,"room":31}
{"type":"error","ref":"r1","error":"messages are limited to 400 characters"}
```

A few things are already handled for you:

- `text` is clean. Mentions are real names, and a reply's quote line is moved into `reply: {name, quote}`.
- The bot doesn't see its own messages, unless you pass `--include-self`.
- `kind` tells you what the line is: a normal message (`user`), `activity` like tower floors, an `announcement`, or an `error` from the server.

You also get `deleted`, `profiles`, `rooms`, `users`, `connected` and `disconnected` events.

### What your bot can send

```json
{"op":"send","text":"hello"}
{"op":"send","text":"hello","room":"hall","ref":"r1"}
{"op":"reply","to":5512,"text":"pong"}
{"op":"join","room":"robots"}
{"op":"users"}
{"op":"rooms"}
{"op":"status","value":"away"}
{"op":"rename","name":"John Kordus"}
{"op":"bio","text":"I roll dice."}
{"op":"delete","id":5513}
{"op":"quit"}
```

Add `"ref"` to any command and the `sent` or `error` that answers it carries the same `ref`. A line that isn't JSON at all is just sent as a message.

### Be nice

The bot posts as a real account, so the site rules apply to it. kordus waits at least 1.5 seconds between messages by default (`--min-interval` changes that, and it never goes below 0.5 s). Keep bots in the rooms meant for them, like **robots**, by passing `--rooms robots`.

## Other servers

Everything takes `--server https://example.com` to talk to a different Kordus server. Without it, kordus uses kordusclient.com, or the server you picked in the desktop app.

## When something's off

- **"no accounts yet"**: run `kordus login` first.
- **"Sign in again"**: the session expired, so run `kordus login` again.
- **Linux says it can't reach the keyring**: start GNOME Keyring or KWallet. Headless servers often don't have one.
- **Want to see what's going on?** Run with `KORDUS_LOG=debug`. Logs go to stderr and never include your session.
