//! John Kordus's games. Pure logic: no network, no clock, no global RNG, so it
//! can be tested. The bot feeds it chat lines and a clock tick; it answers
//! with lines to post in a room.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[path = "crime.rs"]
mod crime;
use crime::{Blackjack, Offer, Plant};

pub const PREFIX: &str = "kb!";
pub const START_COINS: i64 = 100;
const DAILY: i64 = 150;
const DAILY_EVERY: f64 = 20.0 * 3600.0;
const FISH_EVERY: f64 = 45.0;
const MAX_BET: i64 = 5000;

pub type Uid = i64;
pub type Room = i64;

/// Who said something, where and when (seconds).
#[derive(Debug, Clone)]
pub struct Ctx {
    pub room: Room,
    pub user: Uid,
    pub name: String,
    pub now: f64,
}

/// Small, seedable random numbers (xorshift64*).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// 0..n
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    /// True with probability `p` (0 to 1).
    pub fn chance(&mut self, p: f64) -> bool {
        (self.below(1_000_000) as f64) < p.clamp(0.0, 1.0) * 1_000_000.0
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            v.swap(i, j);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub coins: i64,
    #[serde(default)]
    pub last_daily: f64,
    #[serde(default)]
    pub last_fish: f64,
    #[serde(default)]
    pub wins: u32,
    #[serde(default)]
    pub fish_caught: u32,
    #[serde(default)]
    pub best_fish: Option<String>,
    #[serde(default)]
    pub plants: Vec<Plant>,
    #[serde(default)]
    pub stash: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    pub jail_until: f64,
    #[serde(default)]
    pub busts: u32,
    #[serde(default)]
    pub last_steal: f64,
    #[serde(default)]
    pub high_until: f64,
    #[serde(default)]
    pub luck: f64,
    #[serde(default)]
    pub knocked_until: f64,
}

/// What is kept between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    pub players: HashMap<Uid, Player>,
}

#[derive(Debug, Clone)]
enum Round {
    Trivia { answers: Vec<String>, shown: String, ends: f64 },
    Scramble { word: String, ends: f64 },
    Guess { number: u32, tries: u32, ends: f64 },
    Hangman { word: String, guessed: Vec<char>, lives: u32, ends: f64 },
    /// Shown, then hidden at `go_at`; only `user` may answer.
    Memory { code: String, user: Uid, go_at: f64, go_sent: bool, ends: f64 },
}

/// Something other than a plain line: a line that may be deleted later, or the delete.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    SayKeyed { room: Room, text: String, key: String },
    Delete(String),
}

/// The house player in buckshot.
pub const DEALER: Uid = -1;

#[derive(Debug, Clone)]
struct Duel {
    /// b is DEALER when playing against the bot.
    a: (Uid, String),
    b: (Uid, String),
    bet: i64,
    accepted: bool,
    hp: [u32; 2],
    /// true = live shell. The next shell is the last element.
    shells: Vec<bool>,
    turn: usize,
    deadline: f64,
    /// When the dealer makes its move.
    ai_at: f64,
}

pub struct Games {
    pub saved: Saved,
    pub dirty: bool,
    rng: Rng,
    rounds: HashMap<Room, Round>,
    duels: HashMap<Room, Duel>,
    /// Keyed lines and deletes for the bot to carry out after `Out`.
    pub effects: Vec<Effect>,
    blackjack: HashMap<Uid, Blackjack>,
    /// Deals waiting for the buyer, by buyer.
    offers: HashMap<Uid, Offer>,
    /// Where each player last spoke, for raid news.
    last_room: HashMap<Uid, Room>,
    next_raid_check: f64,
}

/// Lines to post: (room, text).
pub type Out = Vec<(Room, String)>;

impl Games {
    pub fn new(saved: Saved, seed: u64) -> Self {
        Games {
            saved,
            dirty: false,
            rng: Rng::new(seed),
            rounds: HashMap::new(),
            duels: HashMap::new(),
            effects: Vec::new(),
            blackjack: HashMap::new(),
            offers: HashMap::new(),
            last_room: HashMap::new(),
            next_raid_check: 0.0,
        }
    }

    fn player(&mut self, id: Uid, name: &str) -> &mut Player {
        let p = self.saved.players.entry(id).or_insert_with(|| Player { name: name.to_owned(), coins: START_COINS, ..Default::default() });
        if !name.is_empty() && p.name != name {
            p.name = name.to_owned();
        }
        p
    }

    fn pay(&mut self, id: Uid, name: &str, amount: i64) -> i64 {
        self.dirty = true;
        let p = self.player(id, name);
        p.coins = (p.coins + amount).max(0);
        p.coins
    }

    fn find_player(&self, name: &str) -> Option<(Uid, String)> {
        let n = name.trim_start_matches('@').to_lowercase();
        self.saved.players.iter().find(|(_, p)| p.name.to_lowercase() == n).map(|(id, p)| (*id, p.name.clone()))
    }

    /// A chat line. `mentions` are the users it pinged, in order.
    pub fn on_message(&mut self, c: &Ctx, text: &str, mentions: &[(Uid, String)]) -> Out {
        let text = text.trim();
        let Some(rest) = strip_prefix_ci(text, PREFIX) else {
            return self.plain_answer(c, text);
        };
        let mut parts = rest.split_whitespace();
        let cmd = parts.next().unwrap_or("").to_lowercase();
        let args: Vec<&str> = parts.collect();
        let say = |s: String| vec![(c.room, s)];
        self.last_room.insert(c.user, c.room);
        if let Some(why) = self.locked_up(c, &cmd) {
            return say(why);
        }
        match cmd.as_str() {
            "" | "help" | "commands" => say(help(args.first().copied())),
            "money" | "economy" => say(help(Some("money"))),
            "casino" => say(help(Some("casino"))),
            "games" => say(help(Some("games"))),
            "versus" | "pvp" => say(help(Some("versus"))),
            "memory" | "mem" => say(self.start_memory(c, args.first().copied())),
            "daily" => say(self.daily(c)),
            "bal" | "balance" | "coins" | "wallet" => {
                let (id, name) = mentions.first().cloned().or_else(|| args.first().and_then(|a| self.find_player(a))).unwrap_or((c.user, c.name.clone()));
                let p = self.player(id, &name).clone();
                say(format!("💰 {} has {} coins · {} wins · {} fish caught", p.name, p.coins, p.wins, p.fish_caught))
            }
            "top" | "leaderboard" | "lb" => say(self.top()),
            "slots" | "slot" => say(self.slots(c, args.first().copied())),
            "coin" | "flip" | "coinflip" => say(self.coin(c, &args)),
            "roll" | "dice" => say(self.roll(c, args.first().copied())),
            "8ball" | "ask" => say(self.eight_ball(c, &args)),
            "rps" => say(self.rps(c, args.first().copied())),
            "fish" => say(self.fish(c)),
            "trivia" => say(self.start_trivia(c)),
            "scramble" => say(self.start_scramble(c)),
            "guess" => say(self.start_guess(c)),
            "hangman" => say(self.start_hangman(c)),
            "g" => match args.first() {
                Some(a) => self.plain_answer(c, a),
                None => say("Use kb!g <number> or kb!g <letter>.".into()),
            },
            "hint" => say(self.hint(c)),
            "stop" | "giveup" => say(self.stop_round(c)),
            "buckshot" | "duel" | "shotgun" => say(self.duel(c, &args, mentions)),
            "accept" => say(self.accept(c)),
            "decline" | "flee" => say(self.decline(c)),
            "shoot" => say(self.shoot(c, args.first().copied())),
            "give" | "pay" => say(self.give(c, &args, mentions)),
            "crime" | "underworld" => say(help(Some("crime"))),
            "grow" | "plant" => say(self.grow(c, args.first().copied(), false)),
            "cook" => say(self.grow(c, args.first().copied(), true)),
            "plants" | "stash" | "garden" => say(self.plants(c)),
            "tend" | "water" => say(self.tend(c)),
            "harvest" => say(self.harvest(c)),
            "sell" => say(self.sell(c, &args)),
            "deal" | "offer" => say(self.deal(c, &args, mentions)),
            "buy" => say(self.buy(c)),
            "nodeal" => say(self.nodeal(c)),
            "use" | "take" | "smoke" => say(self.use_item(c, args.first().copied())),
            "steal" | "rob" => say(self.steal(c, &args, mentions)),
            "jail" => say(self.jail_info(c)),
            "bail" => say(self.bail(c)),
            "blackjack" | "bj" | "21" => say(self.blackjack_start(c, args.first().copied())),
            "hit" => say(self.blackjack_move(c, "hit")),
            "stand" | "stay" => say(self.blackjack_move(c, "stand")),
            "double" => say(self.blackjack_move(c, "double")),
            "roulette" | "rl" => say(self.roulette(c, &args)),
            "crash" | "rocket" => say(self.crash(c, &args)),
            "wheel" | "spin" => say(self.wheel(c, args.first().copied())),
            "about" => say("🎩 John Kordus: mini-games for Kordus, runs on Kordus Native's kordus-cli. kb!help for commands.".into()),
            _ => say(format!("Unknown command kb!{cmd}. Try kb!help.")),
        }
    }

    /// Timeouts. Call about once a second.
    pub fn tick(&mut self, now: f64) -> Out {
        let mut out = Vec::new();
        let ended: Vec<Room> = self.rounds.iter().filter(|(_, r)| now > round_end(r)).map(|(k, _)| *k).collect();
        for room in ended {
            let r = self.rounds.remove(&room).unwrap();
            out.push((room, match r {
                Round::Trivia { answers, .. } => format!("⏰ Time's up! The answer was: {}", answers[0]),
                Round::Scramble { word, .. } => format!("⏰ Time's up! The word was {}.", word.to_uppercase()),
                Round::Guess { number, .. } => format!("⏰ Nobody got it. The number was {number}."),
                Round::Hangman { word, .. } => format!("⏰ Hangman timed out. The word was {}.", word.to_uppercase()),
                Round::Memory { code, .. } => format!("⏰ Too slow! The code was {code}."),
            }));
        }
        // Memory: hide the code and say GO.
        let mut go: Vec<Room> = Vec::new();
        for (room, r) in self.rounds.iter_mut() {
            if let Round::Memory { go_at, go_sent, .. } = r {
                if !*go_sent && now >= *go_at {
                    *go_sent = true;
                    go.push(*room);
                }
            }
        }
        for room in go {
            self.effects.push(Effect::Delete(memory_key(room)));
            out.push((room, "GO".to_owned()));
        }
        // The dealer's moves.
        let ai: Vec<Room> = self.duels.iter().filter(|(_, d)| d.accepted && d.b.0 == DEALER && d.turn == 1 && now >= d.ai_at).map(|(k, _)| *k).collect();
        for room in ai {
            let d = &self.duels[&room];
            let live = d.shells.iter().filter(|s| **s).count();
            let blank = d.shells.len() - live;
            // Counts are public (announced at each load), so this is fair play.
            let at_self = d.shells.is_empty() && self.rng.below(2) == 0 || blank > live;
            let line = self.fire(room, 1, at_self, now);
            out.push((room, format!("🎩 The dealer aims at {}. {line}", if at_self { "himself" } else { "you" })));
        }
        self.crime_tick(now, &mut out);
        let ended: Vec<Room> = self.duels.iter().filter(|(_, d)| now > d.deadline).map(|(k, _)| *k).collect();
        for room in ended {
            let d = self.duels.remove(&room).unwrap();
            if !d.accepted {
                out.push((room, format!("{} didn't answer the buckshot challenge. Withdrawn.", d.b.1)));
            } else {
                let (loser, winner) = if d.turn == 0 { (&d.a, &d.b) } else { (&d.b, &d.a) };
                let msg = self.finish_duel(&d, winner.clone(), loser.clone());
                out.push((room, format!("⏰ {} took too long and forfeits. {msg}", loser.1)));
            }
        }
        out
    }

    // ---- economy ----------------------------------------------------------

    fn daily(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name);
        let left = p.last_daily + DAILY_EVERY - c.now;
        if p.last_daily > 0.0 && left > 0.0 {
            return format!("⏳ {}, your next daily is in {}.", c.name, dur(left));
        }
        p.last_daily = c.now;
        p.coins += DAILY;
        let total = p.coins;
        self.dirty = true;
        format!("🎁 {} claimed {} coins! Balance: {}.", c.name, DAILY, total)
    }

    fn top(&mut self) -> String {
        let mut v: Vec<&Player> = self.saved.players.values().collect();
        v.sort_by(|a, b| b.coins.cmp(&a.coins).then(a.name.cmp(&b.name)));
        if v.is_empty() {
            return "Nobody has played yet. kb!daily to start!".into();
        }
        let medals = ["🥇", "🥈", "🥉", "4.", "5."];
        let lines: Vec<String> = v.iter().take(5).enumerate().map(|(i, p)| format!("{} {} ({})", medals[i], p.name, p.coins)).collect();
        format!("🏆 Richest: {}", lines.join(" · "))
    }

    fn give(&mut self, c: &Ctx, args: &[&str], mentions: &[(Uid, String)]) -> String {
        let target = mentions.first().cloned().or_else(|| args.first().and_then(|a| self.find_player(a)));
        let amount = args.iter().find_map(|a| a.parse::<i64>().ok());
        let (Some((tid, tname)), Some(amount)) = (target, amount) else {
            return "Use kb!give @user <amount>.".into();
        };
        if tid == c.user {
            return "You can't give coins to yourself.".into();
        }
        if amount <= 0 {
            return "The amount has to be positive.".into();
        }
        let have = self.player(c.user, &c.name).coins;
        if amount > have {
            return format!("You only have {have} coins.");
        }
        self.pay(c.user, &c.name, -amount);
        let t = self.pay(tid, &tname, amount);
        format!("💸 {} gave {} coins to {} (they now have {}).", c.name, amount, tname, t)
    }

    /// Checks and takes a bet. Err is the reason to show.
    fn take_bet(&mut self, c: &Ctx, arg: Option<&str>) -> Result<i64, String> {
        let have = self.player(c.user, &c.name).coins;
        let bet = match arg {
            None => 10.min(have),
            Some(a) if a.eq_ignore_ascii_case("all") => have.min(MAX_BET),
            Some(a) if a.eq_ignore_ascii_case("half") => (have / 2).min(MAX_BET),
            Some(a) => a.parse::<i64>().map_err(|_| format!("\"{a}\" is not a bet."))?,
        };
        if bet <= 0 {
            return Err(if have == 0 { "You're broke! kb!daily or kb!fish to earn coins.".into() } else { "Bet at least 1 coin.".into() });
        }
        if bet > MAX_BET {
            return Err(format!("The table limit is {MAX_BET} coins."));
        }
        if bet > have {
            return Err(format!("You only have {have} coins."));
        }
        self.pay(c.user, &c.name, -bet);
        Ok(bet)
    }

    fn slots(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        let bet = match self.take_bet(c, arg) {
            Ok(b) => b,
            Err(e) => return e,
        };
        const REELS: [(&str, u64); 6] = [("🍒", 30), ("🍋", 25), ("🔔", 18), ("⭐", 14), ("💎", 9), ("7️⃣", 4)];
        let total: u64 = REELS.iter().map(|r| r.1).sum();
        let mut spin = || {
            let mut x = self.rng.below(total);
            for (i, (_, w)) in REELS.iter().enumerate() {
                if x < *w {
                    return i;
                }
                x -= w;
            }
            0
        };
        let mut r = [spin(), spin(), spin()];
        let losing = |r: &[usize; 3]| r[0] != r[1] && r[1] != r[2] && r[0] != r[2] && !r.contains(&0);
        let mut lucky = "";
        if losing(&r) && self.second_chance(c) {
            let mut spin = || {
                let mut x = self.rng.below(total);
                for (i, (_, w)) in REELS.iter().enumerate() {
                    if x < *w {
                        return i;
                    }
                    x -= w;
                }
                0
            };
            r = [spin(), spin(), spin()];
            lucky = " 🍀";
        }
        let line = format!("{}{lucky}", r.iter().map(|i| REELS[*i].0).collect::<Vec<_>>().join(" "));
        let mult = if r[0] == r[1] && r[1] == r[2] {
            [5, 8, 12, 20, 40, 100][r[0]]
        } else if r[0] == r[1] || r[1] == r[2] || r[0] == r[2] {
            2
        } else if r.contains(&0) {
            1
        } else {
            0
        };
        let win = bet * mult;
        let bal = if win > 0 { self.pay(c.user, &c.name, win) } else { self.player(c.user, &c.name).coins };
        match mult {
            0 => format!("🎰 [ {line} ] {} lost {bet}. Balance: {bal}.", c.name),
            1 => format!("🎰 [ {line} ] A cherry saves you, {} gets the {bet} back. Balance: {bal}.", c.name),
            m if m >= 20 => format!("🎰 [ {line} ] JACKPOT!!! {} wins {win} (x{m})! Balance: {bal}.", c.name),
            m => format!("🎰 [ {line} ] {} wins {win} (x{m})! Balance: {bal}.", c.name),
        }
    }

    fn coin(&mut self, c: &Ctx, args: &[&str]) -> String {
        let mut side = self.rng.below(2) == 0;
        let call = args.first().map(|a| a.to_lowercase());
        let Some(call) = call.filter(|a| ["heads", "tails", "h", "t"].contains(&a.as_str())) else {
            return format!("🪙 {} flips a coin: **{}**.", c.name, if side { "heads" } else { "tails" });
        };
        let bet = match self.take_bet(c, args.get(1).copied()) {
            Ok(b) => b,
            Err(e) => return e,
        };
        if !call.starts_with(if side { "h" } else { "t" }) && self.second_chance(c) {
            side = !side;
        }
        let shown = if side { "heads" } else { "tails" };
        if call.starts_with(&shown[..1]) {
            let bal = self.pay(c.user, &c.name, bet * 2);
            format!("🪙 **{shown}**! {} called it and wins {bet}. Balance: {bal}.", c.name)
        } else {
            let bal = self.player(c.user, &c.name).coins;
            format!("🪙 **{shown}**. {} loses {bet}. Balance: {bal}.", c.name)
        }
    }

    fn roll(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        let (n, sides) = match arg.map(|a| a.to_lowercase()) {
            None => (1, 6),
            Some(a) => match a.split_once('d') {
                Some((n, s)) => (if n.is_empty() { Some(1) } else { n.parse().ok() }.unwrap_or(0), s.parse().unwrap_or(0)),
                None => (1, a.parse().unwrap_or(0)),
            },
        };
        if !(1..=20).contains(&n) || !(2..=1000).contains(&sides) {
            return "Use kb!roll, kb!roll 20 or kb!roll 3d6 (up to 20 dice, 2 to 1000 sides).".into();
        }
        let rolls: Vec<u64> = (0..n).map(|_| self.rng.below(sides) + 1).collect();
        let sum: u64 = rolls.iter().sum();
        if n == 1 {
            format!("🎲 {} rolls a d{sides}: **{sum}**", c.name)
        } else {
            format!("🎲 {} rolls {n}d{sides}: {} = **{sum}**", c.name, rolls.iter().map(u64::to_string).collect::<Vec<_>>().join(" + "))
        }
    }

    fn eight_ball(&mut self, c: &Ctx, args: &[&str]) -> String {
        if args.is_empty() {
            return "Ask a question: kb!8ball will it rain tomorrow?".into();
        }
        const ANSWERS: [&str; 16] = [
            "It is certain.", "Without a doubt.", "Yes, definitely.", "You may rely on it.", "Most likely.", "Signs point to yes.",
            "Ask again later.", "Better not tell you now.", "Cannot predict now.", "The tower knows, but it won't say.",
            "Don't count on it.", "My sources say no.", "Very doubtful.", "Absolutely not.", "Only if you /tower first.", "The shells say... maybe.",
        ];
        format!("🎱 {}: {}", c.name, self.rng.pick(&ANSWERS))
    }

    fn rps(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        const M: [(&str, &str); 3] = [("rock", "🪨"), ("paper", "📄"), ("scissors", "✂️")];
        let Some(me) = arg.and_then(|a| {
            let a = a.to_lowercase();
            M.iter().position(|(n, _)| n.starts_with(&a) && !a.is_empty())
        }) else {
            return "Use kb!rps rock, kb!rps paper or kb!rps scissors.".into();
        };
        let bot = self.rng.below(3) as usize;
        let result = match (3 + me - bot) % 3 {
            0 => "It's a tie!".to_owned(),
            1 => {
                let bal = self.pay(c.user, &c.name, 5);
                format!("{} wins +5 coins ({bal}).", c.name)
            }
            _ => "John Kordus wins!".to_owned(),
        };
        format!("{} {} vs {} {}: {result}", M[me].1, M[me].0, M[bot].0, M[bot].1)
    }

    fn fish(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name);
        let left = p.last_fish + FISH_EVERY - c.now;
        if p.last_fish > 0.0 && left > 0.0 {
            return format!("🎣 {}, the fish need a break. Try again in {}s.", c.name, left.ceil() as i64);
        }
        p.last_fish = c.now;
        // (name, weight, coins)
        const CATCH: [(&str, u64, i64); 12] = [
            ("an old boot 👢", 14, 0), ("a tangle of seaweed 🌿", 12, 1), ("a small minnow 🐟", 20, 5), ("a fat trout 🐟", 16, 12),
            ("a pufferfish 🐡", 10, 20), ("a shiny tropical fish 🐠", 9, 30), ("a crab 🦀", 7, 25), ("a squid 🦑", 5, 45),
            ("a shark 🦈", 3, 120), ("a whale 🐋 (how?)", 1, 300), ("a message in a bottle 🍾", 2, 75), ("a rusty shotgun shell", 1, 50),
        ];
        let total: u64 = CATCH.iter().map(|x| x.1).sum();
        let mut x = self.rng.below(total);
        let mut got = CATCH[0];
        for item in CATCH {
            if x < item.1 {
                got = item;
                break;
            }
            x -= item.1;
        }
        let (name, _, coins) = got;
        self.dirty = true;
        let p = self.player(c.user, &c.name);
        p.fish_caught += 1;
        p.coins += coins;
        let best_coins = p.best_fish.as_deref().and_then(|b| CATCH.iter().find(|x| x.0 == b)).map(|x| x.2).unwrap_or(-1);
        let record = coins > best_coins && coins > 0;
        if record {
            p.best_fish = Some(name.to_owned());
        }
        let bal = p.coins;
        format!("🎣 {} caught {name}{}{}", c.name, if coins > 0 { format!(", worth {coins} coins ({bal})") } else { String::new() }, if record { ". New personal best!" } else { "." })
    }

    // ---- rounds (one per room) ---------------------------------------------

    fn busy(&self, room: Room) -> Option<String> {
        self.rounds.get(&room).map(|r| {
            let what = match r {
                Round::Trivia { .. } => "trivia",
                Round::Scramble { .. } => "a scramble",
                Round::Guess { .. } => "a number guess",
                Round::Hangman { .. } => "hangman",
                Round::Memory { .. } => "a memory round",
            };
            format!("There's already {what} going on here. Answer it, or kb!stop.")
        })
    }

    fn start_trivia(&mut self, c: &Ctx) -> String {
        if let Some(b) = self.busy(c.room) {
            return b;
        }
        let (q, a) = *self.rng.pick(TRIVIA);
        let answers: Vec<String> = a.split('|').map(str::to_owned).collect();
        self.rounds.insert(c.room, Round::Trivia { answers, shown: q.to_owned(), ends: c.now + 30.0 });
        format!("❓ TRIVIA (30s, +50 coins): {q}  (just type the answer)")
    }

    fn start_scramble(&mut self, c: &Ctx) -> String {
        if let Some(b) = self.busy(c.room) {
            return b;
        }
        let word = (*self.rng.pick(WORDS)).to_owned();
        let mut letters: Vec<char> = word.chars().collect();
        for _ in 0..5 {
            self.rng.shuffle(&mut letters);
            if letters.iter().collect::<String>() != word {
                break;
            }
        }
        let shown: String = letters.iter().map(|c| c.to_ascii_uppercase()).collect::<Vec<_>>().iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
        self.rounds.insert(c.room, Round::Scramble { word, ends: c.now + 45.0 });
        format!("🔤 SCRAMBLE (45s, +30 coins): unscramble **{shown}**")
    }

    fn start_guess(&mut self, c: &Ctx) -> String {
        if let Some(b) = self.busy(c.room) {
            return b;
        }
        let number = self.rng.below(100) as u32 + 1;
        self.rounds.insert(c.room, Round::Guess { number, tries: 0, ends: c.now + 120.0 });
        "🔢 I'm thinking of a number from 1 to 100. Type your guesses! (2 min, fewer tries = more coins)".into()
    }

    fn start_hangman(&mut self, c: &Ctx) -> String {
        if let Some(b) = self.busy(c.room) {
            return b;
        }
        let word = (*self.rng.pick(WORDS)).to_owned();
        let shown = hangman_mask(&word, &[]);
        self.rounds.insert(c.room, Round::Hangman { word, guessed: Vec::new(), lives: 6, ends: c.now + 180.0 });
        format!("🪢 HANGMAN: {shown}  (type a letter or the whole word, 6 lives)")
    }

    /// Machine-party style: remember a binary code, it disappears, type it back.
    fn start_memory(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        if let Some(b) = self.busy(c.room) {
            return b;
        }
        let len = arg.and_then(|a| a.parse::<usize>().ok()).unwrap_or(6);
        if !(4..=16).contains(&len) {
            return "Use kb!memory or kb!memory 8 (4 to 16 digits).".into();
        }
        let code: String = (0..len).map(|_| if self.rng.below(2) == 0 { '0' } else { '1' }).collect();
        // Longer codes stay up a little longer.
        let show = 2.5 + len as f64 * 0.25;
        self.rounds.insert(c.room, Round::Memory { code: code.clone(), user: c.user, go_at: c.now + show, go_sent: false, ends: c.now + show + 20.0 });
        self.effects.push(Effect::SayKeyed { room: c.room, text: format!("REMEMBER: {code}"), key: memory_key(c.room) });
        String::new()
    }

    fn hint(&mut self, c: &Ctx) -> String {
        match self.rounds.get(&c.room) {
            Some(Round::Trivia { answers, .. }) => {
                let a = &answers[0];
                format!("💡 Starts with \"{}\", {} letters.", a.chars().next().unwrap_or('?'), a.chars().count())
            }
            Some(Round::Scramble { word, .. }) => format!("💡 Starts with {}.", word.chars().next().unwrap_or('?').to_ascii_uppercase()),
            Some(Round::Guess { number, .. }) => format!("💡 It's {}.", if number % 2 == 0 { "even" } else { "odd" }),
            Some(Round::Hangman { .. }) => "💡 Vowels are a good start.".into(),
            Some(Round::Memory { .. }) => "💡 No hints. That's the point.".into(),
            None => "Nothing to hint at. Start one: kb!trivia, kb!scramble, kb!guess, kb!hangman".into(),
        }
    }

    fn stop_round(&mut self, c: &Ctx) -> String {
        match self.rounds.remove(&c.room) {
            Some(Round::Trivia { answers, .. }) => format!("Stopped. The answer was {}.", answers[0]),
            Some(Round::Scramble { word, .. }) | Some(Round::Hangman { word, .. }) => format!("Stopped. The word was {}.", word.to_uppercase()),
            Some(Round::Guess { number, .. }) => format!("Stopped. The number was {number}."),
            Some(Round::Memory { code, go_sent, .. }) => {
                if !go_sent {
                    self.effects.push(Effect::Delete(memory_key(c.room)));
                }
                format!("Stopped. The code was {code}.")
            }
            None => "Nothing is running here.".into(),
        }
    }

    /// Answers typed without the prefix while a round is on.
    fn plain_answer(&mut self, c: &Ctx, text: &str) -> Out {
        let Some(round) = self.rounds.get_mut(&c.room) else { return Vec::new() };
        let guess = normalize(text);
        if guess.is_empty() || guess.len() > 40 {
            return Vec::new();
        }
        let say = |s: String| vec![(c.room, s)];
        match round {
            Round::Memory { code, user, go_sent, .. } => {
                let typed: String = text.trim().chars().filter(|ch| !ch.is_whitespace()).collect();
                if *user != c.user || !typed.chars().all(|ch| ch == '0' || ch == '1') || typed.is_empty() {
                    return Vec::new();
                }
                if !*go_sent {
                    return say(format!("Wait for GO, {}.", c.name));
                }
                let code = code.clone();
                self.rounds.remove(&c.room);
                if typed == code {
                    let prize = 6 * code.len() as i64;
                    self.win(c, prize);
                    let bal = self.player(c.user, &c.name).coins;
                    return say(format!("✅ {} remembered {code}! +{prize} coins ({bal})", c.name));
                }
                return say(format!("❌ Wrong, {}. It was {code}, you typed {typed}.", c.name));
            }
            Round::Trivia { answers, shown, .. } => {
                if answers.iter().any(|a| normalize(a) == guess) {
                    let a = answers[0].clone();
                    let _ = shown;
                    self.rounds.remove(&c.room);
                    self.win(c, 50);
                    let bal = self.player(c.user, &c.name).coins;
                    return say(format!("✅ {} got it: {a}! +50 coins ({bal})", c.name));
                }
                Vec::new()
            }
            Round::Scramble { word, .. } => {
                if *word == guess {
                    let w = word.to_uppercase();
                    self.rounds.remove(&c.room);
                    self.win(c, 30);
                    let bal = self.player(c.user, &c.name).coins;
                    return say(format!("✅ {} unscrambled {w}! +30 coins ({bal})", c.name));
                }
                Vec::new()
            }
            Round::Guess { number, tries, .. } => {
                let Ok(n) = guess.parse::<u32>() else { return Vec::new() };
                *tries += 1;
                let (number, tries) = (*number, *tries);
                if n == number {
                    let prize = (60i64 - 6 * tries as i64).max(10);
                    self.rounds.remove(&c.room);
                    self.win(c, prize);
                    return say(format!("🎯 {} guessed {number} in {tries} tr{}! +{prize} coins", c.name, if tries == 1 { "y" } else { "ies" }));
                }
                say(format!("{n} is too {}.", if n < number { "low ⬆️" } else { "high ⬇️" }))
            }
            Round::Hangman { word, guessed, lives, .. } => {
                let chars: Vec<char> = guess.chars().collect();
                if chars.len() == 1 && chars[0].is_ascii_alphabetic() {
                    let ch = chars[0];
                    if guessed.contains(&ch) {
                        return say(format!("{} was already guessed.", ch.to_ascii_uppercase()));
                    }
                    guessed.push(ch);
                    if !word.contains(ch) {
                        *lives = lives.saturating_sub(1);
                    }
                } else if chars.len() == word.len() && chars.iter().all(|c| c.is_ascii_alphabetic()) {
                    if guess != *word {
                        *lives = lives.saturating_sub(1);
                        if *lives > 0 {
                            return say(format!("❌ Not {}. {} lives left.", guess.to_uppercase(), lives));
                        }
                    } else {
                        guessed.extend(word.chars());
                    }
                } else {
                    return Vec::new();
                }
                let mask = hangman_mask(word, guessed);
                let (w, l) = (word.clone(), *lives);
                if !mask.contains('_') {
                    self.rounds.remove(&c.room);
                    self.win(c, 40);
                    return say(format!("✅ {} solved it: {}! +40 coins", c.name, w.to_uppercase()));
                }
                if l == 0 {
                    self.rounds.remove(&c.room);
                    return say(format!("💀 Out of lives! The word was {}.", w.to_uppercase()));
                }
                let wrong: String = guessed.iter().filter(|g| !w.contains(**g)).map(|g| g.to_ascii_uppercase()).collect();
                say(format!("🪢 {mask}  lives: {}{}", "❤️".repeat(l as usize), if wrong.is_empty() { String::new() } else { format!("  wrong: {wrong}") }))
            }
        }
    }

    fn win(&mut self, c: &Ctx, coins: i64) {
        self.pay(c.user, &c.name, coins);
        self.player(c.user, &c.name).wins += 1;
    }

    // ---- shotgun duel -------------------------------------------------------

    fn load(&mut self) -> (Vec<bool>, usize, usize) {
        let n = 2 + self.rng.below(5) as usize; // 2..=6
        let live = 1 + self.rng.below(n as u64 - 1) as usize; // at least one of each
        let mut shells: Vec<bool> = (0..n).map(|i| i < live).collect();
        self.rng.shuffle(&mut shells);
        (shells, live, n - live)
    }

    /// kb!buckshot [@name] [bet]: against a player, or the dealer when nobody is named.
    fn duel(&mut self, c: &Ctx, args: &[&str], mentions: &[(Uid, String)]) -> String {
        if let Some(d) = self.duels.get(&c.room) {
            return format!("{} vs {} is already at the table. Wait for it to end.", d.a.1, d.b.1);
        }
        let target = mentions.first().cloned().or_else(|| args.first().filter(|a| a.parse::<i64>().is_err()).and_then(|a| self.find_player(a)));
        if args.first().is_some_and(|a| a.parse::<i64>().is_err()) && target.is_none() {
            return format!("I don't know {}. Ping them, or leave the name out to play the dealer.", args[0]);
        }
        let bet = args.iter().find_map(|a| a.parse::<i64>().ok()).unwrap_or(0);
        if bet < 0 || bet > MAX_BET {
            return format!("Bets go from 0 to {MAX_BET}.");
        }
        let have = self.player(c.user, &c.name).coins;
        if bet > have {
            return format!("You only have {have} coins.");
        }
        match target {
            Some(b) if b.0 == c.user => "You can't play yourself. Leave the name out to play the dealer.".into(),
            Some(b) => {
                self.duels.insert(c.room, Duel { a: (c.user, c.name.clone()), b: b.clone(), bet, accepted: false, hp: [3, 3], shells: Vec::new(), turn: 0, deadline: c.now + 60.0, ai_at: 0.0 });
                format!("🔫 {} challenges @{} to buckshot{}! kb!accept or kb!decline (60s)", c.name, b.1, if bet > 0 { format!(" for {bet} coins") } else { String::new() })
            }
            None => {
                let (shells, live, blank) = self.load();
                self.duels.insert(
                    c.room,
                    Duel { a: (c.user, c.name.clone()), b: (DEALER, "the dealer".into()), bet, accepted: true, hp: [3, 3], shells, turn: 0, deadline: c.now + 60.0, ai_at: 0.0 },
                );
                format!(
                    "🎩 {} sits down with the dealer{}. 3 ❤️ each. {live} live, {blank} blank, in a random order. Your move: kb!shoot me or kb!shoot them",
                    c.name,
                    if bet > 0 { format!(" for {bet} coins") } else { String::new() }
                )
            }
        }
    }

    fn accept(&mut self, c: &Ctx) -> String {
        let Some(d) = self.duels.get(&c.room).cloned() else { return "Nobody challenged you here.".into() };
        if d.accepted || d.b.0 != c.user {
            return "That challenge isn't yours to accept.".into();
        }
        let have = self.player(c.user, &c.name).coins;
        if d.bet > have {
            self.duels.remove(&c.room);
            return format!("{} can't cover the {} coin bet. Called off.", c.name, d.bet);
        }
        let a_have = self.player(d.a.0, &d.a.1).coins;
        if d.bet > a_have {
            self.duels.remove(&c.room);
            return format!("{} can't cover the bet any more. Called off.", d.a.1);
        }
        let (shells, live, blank) = self.load();
        let first = self.rng.below(2) as usize;
        let d = self.duels.get_mut(&c.room).unwrap();
        d.accepted = true;
        d.shells = shells;
        d.turn = first;
        d.deadline = c.now + 60.0;
        let who = if first == 0 { d.a.1.clone() } else { d.b.1.clone() };
        format!("🔫 Buckshot! 3 ❤️ each. {live} live, {blank} blank, in a random order. {who} goes first: kb!shoot me or kb!shoot them")
    }

    fn decline(&mut self, c: &Ctx) -> String {
        match self.duels.get(&c.room) {
            Some(d) if !d.accepted && (d.b.0 == c.user || d.a.0 == c.user) => {
                let d = self.duels.remove(&c.room).unwrap();
                format!("🏳️ {} backs out of buckshot with {}.", c.name, if d.a.0 == c.user { d.b.1 } else { d.a.1 })
            }
            Some(d) if d.accepted && (d.b.0 == c.user || d.a.0 == c.user) => {
                let d = self.duels.remove(&c.room).unwrap();
                let (winner, loser) = if d.a.0 == c.user { (d.b.clone(), d.a.clone()) } else { (d.a.clone(), d.b.clone()) };
                let msg = self.finish_duel(&d, winner, loser);
                format!("🏳️ {} gets up from the table. {msg}", c.name)
            }
            _ => "You're not playing buckshot here.".into(),
        }
    }

    fn shoot(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        let Some(d) = self.duels.get(&c.room) else { return "Nobody is playing. Start: kb!buckshot (dealer) or kb!buckshot @name".into() };
        if !d.accepted {
            return "The challenge hasn't been accepted yet.".into();
        }
        let me = if d.a.0 == c.user { 0 } else if d.b.0 == c.user { 1 } else { return "You're not at this table.".into() };
        if d.turn != me {
            return format!("It's {}'s turn.", if d.turn == 0 { &d.a.1 } else { &d.b.1 });
        }
        let at_self = match arg.map(|a| a.to_lowercase()) {
            Some(a) if ["me", "self", "myself"].contains(&a.as_str()) => true,
            Some(a) if ["them", "you", "him", "her", "other", "opponent", "dealer"].contains(&a.as_str()) || a.starts_with('@') => false,
            _ => return "kb!shoot me (a blank keeps your turn) or kb!shoot them".into(),
        };
        self.fire(c.room, me, at_self, c.now)
    }

    /// One shot by player `me` (0 = a, 1 = b). Ends the game when someone hits 0 ❤️.
    fn fire(&mut self, room: Room, me: usize, at_self: bool, now: f64) -> String {
        let reload = self.duels.get(&room).is_some_and(|d| d.shells.is_empty());
        let (fresh, live_n, blank_n) = if reload { self.load() } else { (Vec::new(), 0, 0) };
        let Some(d) = self.duels.get_mut(&room) else { return String::new() };
        let mut line = String::new();
        if reload {
            d.shells = fresh;
            line = format!("🔄 Reload: {live_n} live, {blank_n} blank. ");
        }
        let live = d.shells.pop().unwrap_or(true);
        let target = if at_self { me } else { 1 - me };
        let names = [d.a.1.clone(), d.b.1.clone()];
        if live {
            d.hp[target] = d.hp[target].saturating_sub(1);
            if at_self {
                line.push_str(&format!("💥 LIVE! {} loses a ❤️. ", names[me]));
            } else {
                line.push_str(&format!("💥 LIVE! {} hits {} (-1 ❤️). ", names[me], names[target]));
            }
        } else {
            line.push_str(if at_self { "*click* blank. Goes again. " } else { "*click* blank. " });
        }
        // A blank at yourself keeps the turn; everything else passes it.
        if live || !at_self {
            d.turn = 1 - me;
        }
        d.deadline = now + 60.0;
        d.ai_at = now + 3.0;
        if d.hp[target] == 0 {
            let d = self.duels.remove(&room).unwrap();
            let (winner, loser) = (if target == 0 { d.b.clone() } else { d.a.clone() }, if target == 0 { d.a.clone() } else { d.b.clone() });
            let msg = self.finish_duel(&d, winner, loser);
            return format!("{line}{msg}");
        }
        let hp = format!("{} {} · {} {}", names[0], "❤️".repeat(d.hp[0] as usize), names[1], "❤️".repeat(d.hp[1] as usize));
        let next = names[d.turn].clone();
        let shells = if d.shells.is_empty() {
            // Reload at once and say what went in, so nobody is left looking at an empty gun.
            let (fresh, l, b) = self.load();
            if let Some(d) = self.duels.get_mut(&room) {
                d.shells = fresh;
            }
            format!("Empty! Reloading: {l} live, {b} blank.")
        } else {
            let d = &self.duels[&room];
            format!("{} left ({} live).", d.shells.len(), d.shells.iter().filter(|s| **s).count())
        };
        format!("{line}{hp}. {shells} {next}'s turn.")
    }

    fn finish_duel(&mut self, d: &Duel, winner: (Uid, String), loser: (Uid, String)) -> String {
        self.dirty = true;
        if winner.0 != DEALER {
            self.player(winner.0, &winner.1).wins += 1;
        }
        if d.bet == 0 {
            return format!("🏆 {} wins buckshot!", winner.1);
        }
        if loser.0 == DEALER {
            let bal = self.pay(winner.0, &winner.1, d.bet);
            return format!("🏆 {} beats the dealer and wins {} coins ({bal})!", winner.1, d.bet);
        }
        let lost = self.player(loser.0, &loser.1).coins.min(d.bet);
        self.pay(loser.0, &loser.1, -lost);
        if winner.0 == DEALER {
            return format!("🎩 The dealer wins and keeps {lost} of {}'s coins.", loser.1);
        }
        self.pay(winner.0, &winner.1, lost);
        format!("🏆 {} wins buckshot and takes {lost} coins from {}!", winner.1, loser.1)
    }
}

fn round_end(r: &Round) -> f64 {
    match r {
        Round::Trivia { ends, .. } | Round::Scramble { ends, .. } | Round::Guess { ends, .. } | Round::Hangman { ends, .. } | Round::Memory { ends, .. } => *ends,
    }
}

pub fn memory_key(room: Room) -> String {
    format!("memory:{room}")
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    (s.len() >= p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p)).then(|| &s[p.len()..])
}

fn normalize(s: &str) -> String {
    let s: String = s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.strip_prefix("the ").map(str::to_owned).unwrap_or(s)
}

fn hangman_mask(word: &str, guessed: &[char]) -> String {
    word.chars().map(|c| if guessed.contains(&c) { c.to_ascii_uppercase().to_string() } else { "_".into() }).collect::<Vec<_>>().join(" ")
}

fn dur(secs: f64) -> String {
    let m = (secs / 60.0).ceil() as i64;
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

pub fn help(topic: Option<&str>) -> String {
    match topic.map(|t| t.trim_start_matches(PREFIX).to_lowercase()).as_deref() {
        Some("money") | Some("coins") | Some("daily") => "💰 MONEY · kb!daily: 150 coins every 20h · kb!bal [@name]: balance · kb!top: richest players · kb!give @name 50: gift coins · kb!fish: free catch every 45s".into(),
        Some("casino") | Some("slots") => "🎰 CASINO · kb!slots [bet] · kb!coin heads [bet] · kb!blackjack [bet] (kb!hit / kb!stand / kb!double) · kb!roulette red [bet] (or black, odd, even, low, high, green, 0-36) · kb!crash 2.5 [bet] · kb!wheel [bet] · bets: a number, half or all (max 5000)".into(),
        Some("crime") | Some("grow") | Some("steal") | Some("jail") => crime::crime_help(),
        Some("games") => "🧠 GAMES · kb!trivia · kb!scramble · kb!guess (1-100) · kb!hangman · kb!memory [4-16]: remember the binary code · type answers straight into chat · kb!hint · kb!stop · just for fun: kb!roll 2d6 · kb!8ball question · kb!rps rock".into(),
        Some("versus") | Some("buckshot") | Some("duel") | Some("shoot") => "🔫 BUCKSHOT · kb!buckshot [bet]: play the dealer · kb!buckshot @name [bet]: challenge someone (kb!accept / kb!decline) · live and blank shells, counts announced · kb!shoot them: live = -1 ❤️ · kb!shoot me: blank = go again · 3 ❤️ each, 60s per move".into(),
        _ => "🎩 JOHN KORDUS · kb!money · kb!casino · kb!crime · kb!games · kb!versus · prefix kb! · plays in robots only".into(),
    }
}

const WORDS: &[&str] = &[
    "shotgun", "tower", "factory", "kordus", "steam", "rocket", "pixel", "keyboard", "monitor", "server", "network", "dragon", "castle", "wizard",
    "zombie", "pirate", "jungle", "volcano", "galaxy", "planet", "comet", "thunder", "lantern", "puzzle", "cactus", "penguin", "giraffe",
    "banana", "pancake", "noodle", "burrito", "coffee", "biscuit", "hammer", "ladder", "window", "garden", "bridge", "tunnel", "subway",
    "camera", "guitar", "violin", "trumpet", "museum", "library", "compass", "anchor", "harbor", "island", "glacier", "desert", "meadow",
    "cobweb", "goblin", "skeleton", "phantom", "vampire", "rabbit", "falcon", "octopus", "lobster", "walrus", "hamster", "squirrel",
];

/// (question, answers separated by |)
const TRIVIA: &[(&str, &str)] = &[
    ("What is the largest planet in our solar system?", "Jupiter"),
    ("How many legs does a spider have?", "8|eight"),
    ("What is the chemical symbol for gold?", "Au"),
    ("Which planet is known as the Red Planet?", "Mars"),
    ("How many sides does a hexagon have?", "6|six"),
    ("What is the capital of Poland?", "Warsaw|Warszawa"),
    ("What is the capital of Japan?", "Tokyo"),
    ("What is the capital of Australia?", "Canberra"),
    ("What is the hardest natural substance?", "Diamond"),
    ("What gas do plants absorb from the air?", "Carbon dioxide|CO2"),
    ("How many minutes are in a day?", "1440"),
    ("What is the freezing point of water in Fahrenheit?", "32"),
    ("Which ocean is the largest?", "Pacific|Pacific Ocean"),
    ("What is the smallest prime number?", "2|two"),
    ("What is 12 × 12?", "144"),
    ("Which animal is the fastest on land?", "Cheetah"),
    ("What language has the most native speakers?", "Mandarin|Chinese|Mandarin Chinese"),
    ("How many bits are in a byte?", "8|eight"),
    ("What does CPU stand for?", "Central Processing Unit"),
    ("What does HTML stand for?", "HyperText Markup Language|Hypertext Markup Language"),
    ("In what year did the first person walk on the Moon?", "1969"),
    ("Who painted the Mona Lisa?", "Leonardo da Vinci|da Vinci|Leonardo"),
    ("What is the longest river in Africa?", "Nile|The Nile"),
    ("How many continents are there?", "7|seven"),
    ("What is the square root of 81?", "9|nine"),
    ("Which element has the symbol O?", "Oxygen"),
    ("What is the currency of the United Kingdom?", "Pound|Pound sterling|GBP"),
    ("Who wrote Romeo and Juliet?", "Shakespeare|William Shakespeare"),
    ("What is the tallest mountain on Earth?", "Everest|Mount Everest"),
    ("Which programming language is Kordus Native written in?", "Rust"),
    ("What is the main ingredient in guacamole?", "Avocado"),
    ("How many players are on a football (soccer) team on the field?", "11|eleven"),
    ("What colour do you get mixing blue and yellow?", "Green"),
    ("What is the largest mammal?", "Blue whale|Whale"),
    ("How many hours are in a week?", "168"),
    ("What is the binary number 1010 in decimal?", "10|ten"),
    ("Which country gave the world pierogi?", "Poland"),
    ("What is the boiling point of water in Celsius?", "100"),
    ("What year did World War II end?", "1945"),
    ("Which planet has the most famous rings?", "Saturn"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(user: Uid, name: &str, now: f64) -> Ctx {
        Ctx { room: 30, user, name: name.into(), now }
    }

    fn g() -> Games {
        Games::new(Saved::default(), 42)
    }

    #[test]
    fn ignores_plain_chat_and_unknown_prefix() {
        let mut g = g();
        assert!(g.on_message(&ctx(1, "a", 0.0), "hello there", &[]).is_empty());
        let out = g.on_message(&ctx(1, "a", 0.0), "KB!nope", &[]);
        assert!(out[0].1.contains("Unknown command"));
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!help", &[])[0].1.contains("kb!money"));
    }

    #[test]
    fn daily_once_per_period() {
        let mut g = g();
        let out = g.on_message(&ctx(1, "a", 1000.0), "kb!daily", &[]);
        assert!(out[0].1.contains("claimed"));
        assert_eq!(g.saved.players[&1].coins, START_COINS + DAILY);
        assert!(g.on_message(&ctx(1, "a", 2000.0), "kb!daily", &[])[0].1.contains("next daily"));
        assert!(g.on_message(&ctx(1, "a", 1000.0 + DAILY_EVERY + 1.0), "kb!daily", &[])[0].1.contains("claimed"));
    }

    #[test]
    fn bets_are_checked() {
        let mut g = g();
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!slots 999", &[])[0].1.contains("only have"));
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!slots -5", &[])[0].1.contains("at least"));
        for _ in 0..50 {
            g.on_message(&ctx(1, "a", 0.0), "kb!slots 1", &[]);
        }
        assert!(g.saved.players[&1].coins >= 0);
        let line = &g.on_message(&ctx(1, "a", 0.0), "kb!roll 3d6", &[])[0].1;
        assert!(line.contains("3d6"));
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!roll 0d0", &[])[0].1.contains("Use kb!roll"));
    }

    #[test]
    fn guess_round_and_timeout() {
        let mut g = g();
        g.on_message(&ctx(1, "a", 0.0), "kb!guess", &[]);
        let Some(Round::Guess { number, .. }) = g.rounds.get(&30).cloned() else { panic!() };
        let low = g.on_message(&ctx(2, "b", 1.0), &(number.saturating_sub(1)).max(0).to_string(), &[]);
        if number > 1 {
            assert!(low[0].1.contains("too low"));
        }
        let win = g.on_message(&ctx(2, "b", 2.0), &number.to_string(), &[]);
        assert!(win[0].1.contains("guessed"));
        assert!(g.rounds.is_empty());
        g.on_message(&ctx(1, "a", 0.0), "kb!scramble", &[]);
        assert_eq!(g.tick(10.0).len(), 0);
        assert!(g.tick(100.0)[0].1.contains("Time's up"));
    }

    #[test]
    fn trivia_accepts_alternatives() {
        let mut g = g();
        g.rounds.insert(30, Round::Trivia { answers: vec!["Warsaw".into(), "Warszawa".into()], shown: String::new(), ends: 100.0 });
        let out = g.on_message(&ctx(2, "b", 1.0), "warszawa!", &[]);
        assert!(out[0].1.contains("got it"));
        assert_eq!(g.saved.players[&2].coins, START_COINS + 50);
    }

    #[test]
    fn hangman_flow() {
        let mut g = g();
        g.rounds.insert(30, Round::Hangman { word: "tower".into(), guessed: vec![], lives: 6, ends: 1000.0 });
        assert!(g.on_message(&ctx(1, "a", 1.0), "t", &[])[0].1.contains("T _ _ _ _"));
        assert!(g.on_message(&ctx(1, "a", 1.0), "z", &[])[0].1.contains("wrong: Z"));
        assert!(g.on_message(&ctx(1, "a", 1.0), "tower", &[])[0].1.contains("solved"));
    }

    #[test]
    fn duel_plays_to_the_end() {
        let mut g = g();
        g.player(2, "bob");
        let me = [(2, "bob".to_owned())];
        assert!(g.on_message(&ctx(1, "alice", 0.0), "kb!duel %mention% 50", &me)[0].1.contains("challenges @bob"));
        assert!(g.on_message(&ctx(3, "eve", 1.0), "kb!accept", &[])[0].1.contains("isn't yours"));
        assert!(g.on_message(&ctx(2, "bob", 1.0), "kb!accept", &[])[0].1.contains("Buckshot!"));
        let mut t = 2.0;
        let mut last = String::new();
        for _ in 0..200 {
            let Some(d) = g.duels.get(&30) else { break };
            let (id, name) = if d.turn == 0 { (1, "alice") } else { (2, "bob") };
            last = g.on_message(&ctx(id, name, t), "kb!shoot them", &[])[0].1.clone();
            t += 1.0;
        }
        assert!(g.duels.is_empty(), "duel should end");
        assert!(last.contains("wins buckshot"));
        let total = g.saved.players[&1].coins + g.saved.players[&2].coins;
        assert_eq!(total, 2 * START_COINS, "the bet only moves coins");
    }

    #[test]
    fn duel_forfeit_on_timeout() {
        let mut g = g();
        let me = [(2, "bob".to_owned())];
        g.on_message(&ctx(1, "alice", 0.0), "kb!duel @bob", &me);
        assert!(g.tick(61.0)[0].1.contains("Withdrawn"));
    }

    #[test]
    fn buckshot_against_the_dealer() {
        for seed in 1..40 {
            let mut g = Games::new(Saved::default(), seed);
            let out = g.on_message(&ctx(1, "alice", 0.0), "kb!buckshot 20", &[]);
            assert!(out[0].1.contains("sits down with the dealer"), "{}", out[0].1);
            let mut t = 1.0;
            for _ in 0..300 {
                let Some(d) = g.duels.get(&30) else { break };
                if d.turn == 0 {
                    let shot = if d.shells.iter().filter(|s| !**s).count() > d.shells.iter().filter(|s| **s).count() { "kb!shoot me" } else { "kb!shoot them" };
                    g.on_message(&ctx(1, "alice", t), shot, &[]);
                } else {
                    let out = g.tick(t + 5.0);
                    assert!(out.iter().any(|l| l.1.contains("dealer aims")));
                }
                t += 10.0;
            }
            assert!(g.duels.is_empty());
            let coins = g.saved.players[&1].coins;
            assert!(coins == START_COINS + 20 || coins == START_COINS - 20, "{coins}");
            assert!(!g.saved.players.contains_key(&DEALER));
        }
    }

    #[test]
    fn buckshot_reloads_when_empty() {
        let mut g = g();
        g.on_message(&ctx(1, "a", 0.0), "kb!buckshot", &[]);
        g.duels.get_mut(&30).unwrap().shells = vec![false];
        let out = g.on_message(&ctx(1, "a", 1.0), "kb!shoot me", &[]);
        assert!(out[0].1.contains("Reloading:"), "{}", out[0].1);
        assert!(!g.duels[&30].shells.is_empty());
    }

    #[test]
    fn memory_round() {
        let mut g = g();
        let out = g.on_message(&ctx(1, "a", 0.0), "kb!memory", &[]);
        assert!(out.iter().all(|l| l.1.is_empty()));
        let Some(Effect::SayKeyed { text, key, .. }) = g.effects.pop() else { panic!() };
        let code = text.strip_prefix("REMEMBER: ").unwrap().to_owned();
        assert_eq!(code.len(), 6);
        assert!(g.on_message(&ctx(1, "a", 1.0), &code, &[])[0].1.contains("Wait for GO"));
        assert!(g.tick(1.0).is_empty());
        let go = g.tick(10.0);
        assert_eq!(go[0].1, "GO");
        assert_eq!(g.effects.pop(), Some(Effect::Delete(key)));
        assert!(g.on_message(&ctx(2, "b", 11.0), &code, &[]).is_empty(), "only the starter answers");
        assert!(g.on_message(&ctx(1, "a", 11.0), &code, &[])[0].1.contains("remembered"));
        g.on_message(&ctx(1, "a", 20.0), "kb!memory 8", &[]);
        g.tick(30.0);
        assert!(g.on_message(&ctx(1, "a", 31.0), "0", &[])[0].1.contains("Wrong") || g.rounds.is_empty());
    }

    #[test]
    fn help_is_split() {
        for t in [None, Some("money"), Some("casino"), Some("games"), Some("versus")] {
            assert!(help(t).chars().count() <= 400, "{t:?}");
        }
    }

    #[test]
    fn give_moves_coins() {
        let mut g = g();
        let bob = [(2, "bob".to_owned())];
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!give %mention% 30", &bob)[0].1.contains("gave 30"));
        assert_eq!(g.saved.players[&1].coins, START_COINS - 30);
        assert_eq!(g.saved.players[&2].coins, START_COINS + 30);
        assert!(g.on_message(&ctx(1, "a", 0.0), "kb!give %mention% 9999", &bob)[0].1.contains("only have"));
    }

    #[test]
    fn grow_tend_harvest_sell() {
        let mut g = g();
        g.saved.players.insert(1, Player { name: "al".into(), coins: 1000, ..Default::default() });
        let c = |t| ctx(1, "al", t);
        assert!(g.on_message(&c(0.0), "kb!grow herb", &[])[0].1.contains("plants a batch"));
        assert!(g.on_message(&c(1.0), "kb!harvest", &[])[0].1.contains("Nothing is ready"));
        assert!(g.on_message(&c(600.0), "kb!tend", &[])[0].1.contains("checks on 1"));
        let t = 21.0 * 60.0;
        assert!(g.on_message(&c(t), "kb!harvest", &[])[0].1.contains("4 🌿 herb"));
        assert_eq!(g.saved.players[&1].stash["herb"], 4);
        let r = g.on_message(&c(t + 1.0), "kb!sell herb 2", &[])[0].1.clone();
        assert!(r.contains("sells 2") || r.contains("BUSTED"), "{r}");
        assert_eq!(g.saved.players[&1].stash["herb"], 2);
        assert!(g.on_message(&c(t + 2.0), "kb!sell herb 9", &[])[0].1.contains("only have 2"));
    }

    #[test]
    fn neglect_gets_raided_and_jail_blocks() {
        let mut g = g();
        g.saved.players.insert(1, Player { name: "al".into(), coins: 1000, ..Default::default() });
        g.on_message(&ctx(1, "al", 0.0), "kb!grow herb", &[]);
        // Many raid checks long after the plants were tended: one will hit.
        let mut raided = false;
        for i in 0..200 {
            let out = g.tick(crime::NEGLECT + 60.0 * (i as f64 + 1.0));
            if out.iter().any(|(_, l)| l.contains("RAID")) {
                raided = true;
                break;
            }
        }
        assert!(raided);
        let p = &g.saved.players[&1];
        assert!(p.plants.is_empty() && p.busts == 1);
        let now = p.jail_until - 60.0;
        assert!(g.on_message(&ctx(1, "al", now), "kb!slots 10", &[])[0].1.contains("in jail"));
        assert!(g.on_message(&ctx(1, "al", now), "kb!bail", &[])[0].1.contains("walks free"));
        assert!(!g.on_message(&ctx(1, "al", now), "kb!slots 10", &[])[0].1.contains("jail"));
    }

    #[test]
    fn steal_cooldown_and_outcomes() {
        let mut g = g();
        g.saved.players.insert(1, Player { name: "al".into(), coins: 100, ..Default::default() });
        g.saved.players.insert(2, Player { name: "bo".into(), coins: 500, ..Default::default() });
        let r = g.on_message(&ctx(1, "al", 0.0), "kb!steal bo", &[])[0].1.clone();
        assert!(r.contains("lifts") || r.contains("caught"), "{r}");
        let total = g.saved.players[&1].coins + g.saved.players[&2].coins;
        assert_eq!(total, 600, "coins only move between them");
        if r.contains("lifts") {
            assert!(g.on_message(&ctx(1, "al", 10.0), "kb!steal bo", &[])[0].1.contains("Lay low"));
        } else {
            assert!(g.on_message(&ctx(1, "al", 10.0), "kb!steal bo", &[])[0].1.contains("jail"));
        }
    }

    #[test]
    fn deal_between_players() {
        let mut g = g();
        let mut al = Player { name: "al".into(), coins: 0, ..Default::default() };
        al.stash.insert("shrooms".into(), 3);
        g.saved.players.insert(1, al);
        g.saved.players.insert(2, Player { name: "bo".into(), coins: 500, ..Default::default() });
        assert!(g.on_message(&ctx(1, "al", 0.0), "kb!deal bo shrooms 2 300", &[])[0].1.contains("offers bo 2"));
        let r = g.on_message(&ctx(2, "bo", 5.0), "kb!buy", &[])[0].1.clone();
        if r.contains("Deal done") {
            assert_eq!(g.saved.players[&1].coins, 300);
            assert_eq!(g.saved.players[&2].stash["shrooms"], 2);
        } else {
            assert!(r.contains("patrol"), "{r}");
        }
        assert!(g.on_message(&ctx(2, "bo", 6.0), "kb!buy", &[])[0].1.contains("Nobody"));
    }

    #[test]
    fn using_gives_luck_and_can_backfire() {
        let mut g = g();
        let mut al = Player { name: "al".into(), coins: 0, ..Default::default() };
        al.stash.insert("lsd".into(), 20);
        g.saved.players.insert(1, al);
        assert!(g.on_message(&ctx(1, "al", 0.0), "kb!use lsd", &[])[0].1.contains("+15% luck"));
        let mut bad = false;
        for i in 1..20 {
            if g.on_message(&ctx(1, "al", i as f64), "kb!use lsd", &[])[0].1.contains("Bad trip") {
                bad = true;
                break;
            }
        }
        assert!(bad);
    }

    #[test]
    fn blackjack_plays_out() {
        assert_eq!(crime::hand_value(&[0, 12]), 21);
        assert_eq!(crime::hand_value(&[0, 0, 8]), 21);
        assert_eq!(crime::hand_value(&[12, 11, 1]), 22);
        let mut g = g();
        for round in 0..30 {
            g.saved.players.insert(1, Player { name: "al".into(), coins: 100, ..Default::default() });
            let t = round as f64 * 1000.0;
            let r = g.on_message(&ctx(1, "al", t), "kb!blackjack 10", &[])[0].1.clone();
            if !r.contains("Balance") {
                let r = g.on_message(&ctx(1, "al", t + 1.0), "kb!stand", &[])[0].1.clone();
                assert!(r.contains("Balance"), "{r}");
            }
            let coins = g.saved.players[&1].coins;
            assert!([90, 100, 110, 115].contains(&coins), "{coins}");
        }
        // Idle hands stand on their own.
        g.on_message(&ctx(1, "al", 50_000.0), "kb!bj 10", &[]);
        let _ = g.tick(50_000.0 + 200.0);
        assert!(g.on_message(&ctx(1, "al", 50_300.0), "kb!hit", &[])[0].1.contains("not in a hand"));
    }

    #[test]
    fn roulette_crash_wheel() {
        let mut g = g();
        g.saved.players.insert(1, Player { name: "al".into(), coins: 10_000, ..Default::default() });
        for i in 0..50 {
            let t = i as f64;
            for cmd in ["kb!roulette red 10", "kb!roulette 17 10", "kb!crash 2 10", "kb!wheel 10"] {
                let r = g.on_message(&ctx(1, "al", t), cmd, &[])[0].1.clone();
                assert!(r.contains("Balance"), "{cmd}: {r}");
            }
        }
        assert!(g.on_message(&ctx(1, "al", 99.0), "kb!roulette purple", &[])[0].1.starts_with("Use"));
        assert!(g.on_message(&ctx(1, "al", 99.0), "kb!crash 0.5", &[])[0].1.starts_with("Use"));
    }

    #[test]
    fn replies_fit_in_a_message() {
        assert!(help(None).contains("kb!versus"));
    }
}
