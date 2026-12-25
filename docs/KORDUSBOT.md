# John Kordus

Mini-games for Kordus chat (formerly KordusBot). Prefix: `kb!`.

He plays in **robots** only. A command anywhere else gets: "For the sake of keeping chats clear please refrain from using the bot anywhere else than robots. Keep the chats clean. I will not work here." (at most once per room every 20 s).
On start he renames the bot account to "John Kordus" (`--name` to change, `--name ""` to leave it).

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

- `--rooms "robots"`: the rooms he plays in (default: robots)
- `--home "robots"`: the room he sits in while idle
- `--name "John Kordus"`: the name he gives the bot account
- `--min-interval 1500`: minimum milliseconds between its messages (at least 1000)
- `--server https://…`: use a custom Kordus server

Scores are kept in `%LOCALAPPDATA%\Kordus Native\data\kordusbot-games.json`.

## Commands

`kb!help` shows the four groups; each has its own short list:

- `kb!money`: `kb!daily` (150 every 20 h), `kb!bal [@name]`, `kb!top`, `kb!give @name 50`, `kb!fish`
- `kb!casino`: `kb!slots [bet]`, `kb!coin heads [bet]` (bets: a number, `half` or `all`, max 5000)
- `kb!games`: `kb!trivia`, `kb!scramble`, `kb!guess`, `kb!hangman`, `kb!memory [4-16]`, `kb!hint`, `kb!stop`, `kb!roll 2d6`, `kb!8ball`, `kb!rps rock`
- `kb!versus`: `kb!buckshot [@name] [bet]`, `kb!accept`, `kb!decline`, `kb!shoot me|them`

### Memory

`kb!memory` posts `REMEMBER: 011011`. A few seconds later he says `GO` and
deletes the code. Only the player who started it answers, by typing the code
back exactly. `kb!memory 10` for a longer code (4 to 16 digits; 6 coins per digit).

### Buckshot

`kb!buckshot` plays the dealer; `kb!buckshot @name 50` challenges a player, who
answers `kb!accept` or `kb!decline`. 3 ❤️ each. The shotgun holds 2 to 6
shells, live and blank, in a random order; the counts are announced at every
load. On your turn:

- `kb!shoot them`: a live shell takes a ❤️. Then it's their turn.
- `kb!shoot me`: a blank lets you go again; a live shell costs you a ❤️.

The dealer only knows the announced counts, like you. Beat him and the house
pays your bet. 60 seconds per move, or you forfeit. `kb!duel` still works.

## Manners

The bot only answers `kb!` commands and the answers to a running round, one
command per person every 2 seconds, and never posts more often than every
1.5 seconds. It does no moderation.


## Crime (v3)
- `kb!grow herb` (60 coins, 20m, 4 units) · `kb!grow shrooms` (120, 40m, 3) · `kb!cook lsd` (300, 30m, 5). Up to 3 batches at once.
- `kb!tend` at least every 15 minutes. Neglected batches get rolled for a police raid every minute (25%): batches seized, 10m jail.
- `kb!harvest`, `kb!plants`, `kb!sell herb 3` (street price ±30%, bust chance 12% + 1.5% per unit, 8m jail).
- `kb!deal @name herb 3 200`, answered with `kb!buy` / `kb!nodeal` (90s). 6% chance both get 5m jail.
- `kb!use herb|shrooms|lsd`: +5/10/15% luck for 10/10/15m. Using again while high: 35% bad trip, passed out 5m.
- Luck raises theft odds, lowers bust and raid odds, and gives losing casino spins a second chance.
- `kb!steal @name`: once a minute. Odds shrink the richer the target is (about 50% vs 100 coins, 15% vs 5000). Takes 10-30% (max 2000). Fail: 6m jail.
- Jail blocks everything except help, bal, top, jail and bail. `kb!bail` costs 40 coins per minute left.

## Casino additions
`kb!blackjack [bet]` (kb!hit / kb!stand / kb!double, 3:2 blackjack, auto-stand after 2m) · `kb!roulette <red|black|odd|even|low|high|green|0-36> [bet]` · `kb!crash <multiplier> [bet]` · `kb!wheel [bet]`
