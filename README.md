# Kordus Native

A native Rust desktop client for [Kordus Client](https://kordusclient.com/), the message board
of the Mike Klubnika and Kordus Interactive OÜ community. No browser, no Electron, no WebView:
the UI is drawn with [Iced](https://iced.rs) and the app talks to the Kordus server directly
over its Socket.IO protocol.

Unofficial. Not affiliated with Kordus Interactive OÜ. Kordus artwork and fonts are loaded from
kordusclient.com at runtime and are not redistributed here.

## Use
1. Run `kordus-native.exe`.
2. Click **Sign in through STEAM** and scan the QR code with the Steam mobile app.
3. The session is stored in Windows Credential Manager; next launches open straight into chat.

Accounts can be added, switched and removed from Settings → Accounts.

## Build
```
cargo build --release -p kordus-native
cargo test --workspace
```
Cross-compiling for Windows from Linux: see docs/TECHNICAL_ARCHITECTURE.md.

## Docs
- [Reverse engineering log](docs/REVERSE_ENGINEERING.md)
- [Protocol](docs/API_DISCOVERY.md)
- [Authentication](docs/AUTHENTICATION.md)
- [Design system](docs/DESIGN_SYSTEM.md)
- [Features](docs/FEATURES.md)
- [Architecture](docs/TECHNICAL_ARCHITECTURE.md)

## Third-party assets

- Twemoji graphics © Twitter, Inc and other contributors, licensed CC-BY 4.0
  (`crates/app/assets/Twemoji.ttf`, converted from Twemoji 16.0.1 by `tools/twemoji_colr0.py`).
- Emoji names from unicode-emoji-json (MIT) (`crates/app/assets/emoji.tsv`).
- Kordus's own sounds, fonts and artwork are downloaded from kordusclient.com at runtime and cached; none are bundled.
