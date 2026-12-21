# KordusBot

Mini-games for Kordus chat. Prefix: `kb!`.

## Start it

1. Double-click `kordusbot.exe`.
2. The first time, it shows a QR code in the terminal. On your phone, open the
   Steam app signed in to the account the bot should use (a second Steam
   account works well), go to **Steam Guard → scan QR code** and approve.
3. The bot connects and starts answering `kb!` commands. Leave the window open.
   Ctrl+C stops it and saves the scores.

The bot's session is kept in the Windows Credential Manager, like the desktop
app's. The bot's account is not made the desktop app's default account. Use
`kordusbot --relogin` to sign in a different account.

Options:

- `--rooms hall,tower`: only play in these rooms (default: every room it can write in)
- `--home hall`: the room it sits in while idle
- `--min-interval 1500`: minimum milliseconds between its messages (at least 1000)
- `--server https://…`: use a custom Kordus server

Scores are kept in `%LOCALAPPDATA%\Kordus Native\data\kordusbot-games.json`.

## Commands

| Command | What it does |
|---|---|
| `kb!help`, `kb!help duel`, `kb!help money` | command list |
| `kb!daily` | 150 coins every 20 hours (everyone starts with 100) |
| `kb!bal [@name]`, `kb!top`, `kb!give @name 50` | balances, leaderboard, gifts |
| `kb!slots [bet]` | slot machine (bet a number, `half` or `all`; max 5000) |
| `kb!coin heads [bet]` | coin flip, double or nothing |
| `kb!roll`, `kb!roll 20`, `kb!roll 3d6` | dice |
| `kb!8ball question` | magic 8-ball |
| `kb!rps rock` | rock-paper-scissors against the bot (+5 coins for a win) |
| `kb!fish` | fishing, every 45 s, 12 catches from boots to whales |
| `kb!trivia` | 40 questions; first correct answer typed in chat wins 50 |
| `kb!scramble` | unscramble the word (30 coins) |
| `kb!guess` | guess the number from 1 to 100 (fewer tries, more coins) |
| `kb!hangman` | type letters or the whole word, 6 lives (40 coins) |
| `kb!hint`, `kb!stop` | hint or stop the running round |
| `kb!duel @name [bet]` | shotgun duel (below) |

### Shotgun duel

`kb!duel @name 50` challenges someone; they answer `kb!accept` or
`kb!decline`. Each player has 3 ❤️. The shotgun is loaded with 2 to 6 shells,
some live and some blank, in a random order; the bot says how many of each.
On your turn:

- `kb!shoot them`: a live shell takes a ❤️ from your opponent. Then it's their turn.
- `kb!shoot me`: a blank lets you go again; a live shell costs you a ❤️.

When the shotgun is empty it is reloaded. First to 0 ❤️ loses (and pays the bet).
60 seconds to move, or you forfeit.

## Manners

The bot only answers `kb!` commands and the answers to a running round, one
command per person every 2 seconds, and never posts more often than every
1.5 seconds. It does no moderation.
