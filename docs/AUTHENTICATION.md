# Authentication

## How the website does it [VERIFIED]
1. `/login` links to Steam OpenID 2.0 (`checkid_setup`, `identifier_select`) with
   `openid.realm=https://kordusclient.com` and `openid.return_to=https://kordusclient.com/callback`.
2. Steam shows a confirmation page. Its form `#openidForm` POSTs **multipart/form-data** to `https://steamcommunity.com/openid/login` (no query string) with
   `action=steam_openid_login`, `openid.mode=checkid_setup`, `openidparams=<base64 json>`,
   `nonce=<per-page>`.
3. Steam redirects to `/callback?openid.*` (signed assertion with the SteamID).
4. Kordus verifies it, sets an HttpOnly Flask session cookie (Flask-Login), and redirects to `/`.

There is no OAuth client registration, no loopback or custom-scheme redirect and no token
endpoint, so the classic "open the system browser and receive a callback" desktop pattern is
**not possible**: the assertion is always delivered to kordusclient.com, and the cookie it
produces would stay inside the browser.

## How Kordus Native does it
The app plays the browser's role itself, with Steam's own QR sign-in so no password is typed:

1. `POST https://api.steampowered.com/IAuthenticationService/BeginAuthSessionViaQR/v1`
   (`device_friendly_name=Kordus Native`, `platform_type=2`) → `client_id`, `request_id`,
   `challenge_url`, `interval`.
2. The app renders `challenge_url` as a QR code. The user scans it in the **Steam mobile app**
   and approves. (The QR is refreshed when Steam returns `new_challenge_url`.)
3. `POST …/PollAuthSessionStatus/v1` every `interval` s → `refresh_token` once approved.
4. `POST https://login.steampowered.com/jwt/finalizelogin` (`nonce=<refresh_token>`,
   `sessionid`, `redir`) → `transfer_info[]`; each `{url, params}` is POSTed with `steamID`,
   which sets the `steamLoginSecure` cookie for steamcommunity.com in the app's private cookie jar.
5. The app opens Kordus's own OpenID URL (step 1 above), reads `#openidForm` and submits it,
   exactly as clicking "Sign In" does, then follows the redirect to `/callback` and `/`.
6. The page is checked for the `const me = {…}` block. Only then is the login considered
   successful. The app never reports success on its own.
7. The kordusclient.com cookies are saved in the OS credential store. The Steam tokens and
   Steam cookies are dropped from memory; they are never written anywhere.

Steps 1–4 follow Valve's public web-login flow as used by steamcommunity.com and widely
documented open-source clients (e.g. steampy). [VERIFIED against that reference; the live Steam
endpoints were not reachable from the build machine and are exercised on the user's PC.]

## Storage
| What | Where |
|---|---|
| Kordus session cookies (per account) | OS credential store via `keyring`: service `kordus-native`, user `account:<kordus id>` (Windows Credential Manager / macOS Keychain / Secret Service) |
| Account list (id, name, color, avatar hash, last used) | SQLite `accounts` table, no secrets |
| Steam refresh/access tokens | never stored |

Logs never contain cookie values; the HTTP layer logs only method, host and path.

## Session lifecycle
- **Restore**: on start the active account's cookies are loaded from the keyring and the
  socket connects. Cached rooms/messages are shown, marked as cached, until `history` arrives.
- **Expiry**: if `GET /` redirects to `/login`, or the socket handshake is rejected, the
  session is marked expired, its keyring entry deleted, and the account shows "Sign in again"
  (QR flow). Cached data stays, but is labelled stale.
- **Logout**: requests `/logout` on the server, deletes the keyring entry, removes cached
  data for that account and removes it from the switcher.
- **Multiple accounts**: each Steam account signs in separately and gets its own keyring entry
  and its own cache. Switching disconnects one socket and connects the other.

## Team usage
Kordus has three global roles (User / Moderator / Administrator) and no organisations, teams,
invitations or delegation. [VERIFIED: role field values; POLICY: role list.] So:
- The supported team model is **each person signs in with their own Steam account** in their
  own copy of Kordus Native. Moderators already get their privileges from their own account.
- Kordus Native never shares, uploads or syncs session cookies. There is no shared-password vault.
- A future team service (invites, device lists, revocation, audit) would need to be a separate,
  self-hosted service that stores **no Kordus credentials**, only membership metadata; actual
  Kordus access would still come from each member's own sign-in. Anything else (one shared
  Kordus account) would need explicit agreement from Kordus Interactive and is not built.
- The auth crate exposes an `AccountStore` trait so another backend (e.g. a team directory)
  can be added without touching the UI or networking.

## Risks and limitations
- Steam can change the web-login endpoints; failures show the real Steam/Kordus error.
- Kordus Interactive could add server-side checks that block non-browser clients. Rule 7 permits
  client modifications that follow the rules; if they ask, the right move is to ask them for an
  official app sign-in (contact@ / security@kordusclient.com).
- Password + Steam Guard code sign-in is not implemented (QR only), so a Steam mobile app is required.
