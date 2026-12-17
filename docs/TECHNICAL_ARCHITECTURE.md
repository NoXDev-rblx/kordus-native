# Technical Architecture

```
kordus-native/
  crates/
    api/      kordus-api      models, Engine.IO/Socket.IO codec, socket worker, HTTP helpers
    auth/     kordus-auth     Steam QR + OpenID sign-in, OS keyring vault (CredentialStore trait)
    storage/  kordus-storage  SQLite: accounts, per-account snapshot, preferences (no secrets)
    app/      kordus-native   Iced UI: state machine, views, theme, formatting, assets
  docs/
```
Four crates, split along the boundaries that matter for testing and security: protocol,
credentials, persistence, UI. No crate depends on the UI.

## Why Iced
Iced 0.14 renders natively through wgpu (DirectX 12/Vulkan/Metal) with a software fallback
(tiny-skia), has a pure-Rust text stack with rich text, and an Elm-style architecture that
keeps all state changes in one `update` function. That matches a chat client well. No
compelling reason to switch was found.

## Runtime model
- The Iced event loop owns the UI thread. Every network or disk operation runs as an Iced
  `Task` on the Tokio runtime, so the UI never waits on I/O.
- The socket worker (`kordus_api::socket`) is a Tokio future. It talks to the UI through two
  unbounded channels: commands in, events out. The UI turns the event channel into a stream
  (`Task::run`). Each session has a generation number, so events from an old session are ignored.
- Reconnection: exponential backoff 1 → 30 s with jitter; reset after 60 s of healthy connection;
  on reconnect it sends `init(<newest created>)`, then the current room and status.
- A Socket.IO connect error or a 401/403 on the upgrade stops the worker and the app re-checks
  the session over HTTP to tell "expired" from "temporarily refused".

## Data flow
1. Start → open SQLite → if there's an active account, load its cookie from the keyring and its
   snapshot from SQLite in a blocking task → render the cached rooms and messages, labelled as saved.
2. `GET /` checks the session and refreshes the user's role and ban state.
3. Socket connects → `rooms`, `history` replace the cache (the server is authoritative) → live events.
4. Every 2 minutes (and on close or account switch) the snapshot is saved: the newest 300
   messages per room, rooms, profiles.

## Storage
- `%LOCALAPPDATA%\Kordus Native\data\kordus.sqlite3` (WAL mode) and `logs\`.
- `%LOCALAPPDATA%\Kordus Native\cache\` for avatars and Kordus static assets (font, logo,
  icons, banner), downloaded from kordusclient.com at runtime rather than bundled.
- Credentials: Windows Credential Manager entries `kordus-native` / `account:<id>`.

## Security
- No password is ever entered; Steam tokens live only in memory during sign-in and are
  zeroized on drop (`Secret`).
- Cookies are never logged: `KordusHttp` and `Secret` have redacting `Debug`, reqwest errors are
  stripped of URLs, logs contain hosts and paths only.
- Admin-only HTML/CSS in messages is not interpreted.
- Avatar hashes are validated before being used in file names.

## Performance (measured)
| Metric | Value | How |
|---|---|---|
| Window shown after launch | ~110 ms | Linux release build, software renderer, preview data |
| Resident memory, idle | ~38 MB | same (VmRSS) |
| Idle CPU | ~1 % | 1 Hz clock in the header (the web client has the same clock) |
| Executable | 19.7 MB (Windows), 25 MB (Linux) | release, LTO, stripped |
Numbers against the live service (≈3,200 messages, ≈160 profiles) are still to be measured on Windows.

Mouse-move activity tracking is throttled to one message per 5 s so idle detection does not
trigger re-renders.

## Testing
- `cargo test --workspace`: 39 unit tests (protocol parsing with captured payloads, formatting,
  permissions, unread logic, cache, cookie handling, OpenID form parsing) and 2 integration
  tests that run the real socket worker against a local mock server replaying observed frames
  (handshake headers, init, ping/pong, events, reconnect with `init(since)`, connect-error rejection).
- `--features preview` renders the chat UI from synthetic data for layout checks (dev only).

## Build
- Windows (from Linux): `rustup target add x86_64-pc-windows-gnu`, MinGW-w64, then
  `cargo build --release --target x86_64-pc-windows-gnu -p kordus-native`.
- Windows (native): `cargo build --release -p kordus-native` with the MSVC toolchain.
- Linux: `cargo build --release -p kordus-native` (needs Secret Service at runtime for the keyring).
