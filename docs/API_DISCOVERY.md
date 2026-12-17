# Protocol (Socket.IO over WebSocket)

Endpoint: `wss://kordusclient.com/socket.io/?EIO=4&transport=websocket`, authenticated by the
Flask session cookie sent in the `Cookie` header. [VERIFIED: the web client connects with no token
or auth payload; the cookie is HttpOnly and not visible to page scripts.]

Engine.IO v4 framing: `0` open, `2`/`3` ping/pong (server pings every 25 s, client answers),
`4` message. Socket.IO v5 packets inside `4`: `0` connect (`40`), `2` event (`42[...]`),
`3` ack (`43<id>[...]`), `1` disconnect. All verified on the wire except acks, which are verified
in client source only (`deleteaccount`).

## Client → server events [VERIFIED in client source]
| Event | Arguments | When |
|---|---|---|
| `init` | `since: number` (0 on first connect, else newest message `created`) | after `connect` |
| `roomchange` | `roomId: int` | on switching rooms |
| `chat` | `{room: int, pending: string\|undefined, message: string}` | sending text or a `/command` |
| `status` | `1` (away) \| `2` (online) | activity change |
| `profile` | `userId: int` | request a full profile |
| `delete` | `messageId: int` | delete a message |
| `report` | `messageId: int, reason: string` | report a message |
| `update` | `"name", string` · `"bio", string` · `"color", "h,s,l"` | profile edits |
| `deleteaccount` | `"normal", 0` or `"gamble", roomId` + ack `(isBlank: bool)` | account deletion |

## Server → client events [VERIFIED on the wire and in source]
| Event | Payload |
|---|---|
| `rooms` | `[{id, name, summary, ordering, minrole}]` (full list; rooms absent from it are removed) |
| `history` | `[Message]`, all retained messages across rooms (≈3,200 observed) |
| `message` | `Message` |
| `delete` | `[messageId]` |
| `profiles` | `[{id, status?, room?, user?: User}]` partial updates merged by id |
| `ego` | `{banned?: number}` |
| `kordus` | debug only, ignored |

```jsonc
// Message
{ "id": 127154, "created": 1797527831.35, "type": 0, "room": 30,
  "text": "…", "resolve": "ugte8rq0kpa",             // resolve: echo of our pending id
  "user": { "id": 3608, "name": "…", "role": 0, "color": "#e6ae4c" },
  "extra": { "users": [User], "mentions": [80], "tower": "place|fall",
             "shoot": true, "gamble": "blank" (other values = lost; exact string not observed), "welcome": true, "marquee": true } }
// room -1 = global (shown in every room). user fields can all be null for system messages.

// User (full profile)
{ "id": 325, "name": "…", "role": 0, "color": "#8139fa", "bio": "…",
  "created": 1793475908.9, "pfphash": "958ed8…", "owned": [2433730, 2835570, 3684610, 4108000] }
```
Avatars: `https://avatars.steamstatic.com/<pfphash>_medium.jpg`.
Game ids: 2433730 Unsorted Horror, 2835570 Buckshot Roulette, 3684610 s.p.l.i.t, 4108000 Machine Party.

## Pagination
None on the wire: `history` delivers everything retained. The web client only renders 256
messages at a time and prepends more on scroll; Kordus Native does the same in its list view.

## Errors and limits
- Server errors arrive as `message` with `type: 1` (e.g. failed commands).
- Message max length 400, bio 400, name 16 chars from `[A-Za-z0-9.~_-]` (client-side limits).
- A disconnect the client did not initiate triggers reconnect; if the server refuses the socket
  (e.g. expired session) the web client reloads and lands on `/login`.
- Rate limits: [UNKNOWN].
