//! John Kordus's underworld and extra casino games: growing and cooking,
//! dealing, getting high (luck), theft, jail, blackjack, roulette, crash and
//! the wheel. A child of `games`, so it shares its private state.

use super::*;

/// How long untended plants are safe; after that the police may raid.
pub(super) const NEGLECT: f64 = 15.0 * 60.0;
/// How often a raid is rolled for each neglected grower.
const RAID_EVERY: f64 = 60.0;
const RAID_CHANCE: f64 = 0.25;
const PLOTS: usize = 3;
const STEAL_EVERY: f64 = 60.0;
const BJ_TIMEOUT: f64 = 120.0;
const DEAL_TIMEOUT: f64 = 90.0;

/// What can be grown or cooked.
pub(super) struct Item {
    pub key: &'static str,
    pub name: &'static str,
    pub emoji: &'static str,
    /// Seconds until ready.
    pub grow: f64,
    pub cost: i64,
    pub yield_: u32,
    /// Street price per unit, before haggling.
    pub price: i64,
    /// Luck while high.
    pub luck: f64,
    pub high: f64,
    pub cooked: bool,
}

pub(super) const ITEMS: [Item; 3] = [
    Item { key: "herb", name: "herb", emoji: "🌿", grow: 20.0 * 60.0, cost: 60, yield_: 4, price: 45, luck: 0.05, high: 10.0 * 60.0, cooked: false },
    Item { key: "shrooms", name: "shrooms", emoji: "🍄", grow: 40.0 * 60.0, cost: 120, yield_: 3, price: 110, luck: 0.10, high: 10.0 * 60.0, cooked: false },
    Item { key: "lsd", name: "LSD", emoji: "🧪", grow: 30.0 * 60.0, cost: 300, yield_: 5, price: 140, luck: 0.15, high: 15.0 * 60.0, cooked: true },
];

pub(super) fn item(word: &str) -> Option<&'static Item> {
    let w = word.to_lowercase();
    let w = match w.as_str() {
        "weed" | "plant" | "herbs" => "herb",
        "shroom" | "mushroom" | "mushrooms" => "shrooms",
        "acid" | "tabs" | "tab" => "lsd",
        x => x,
    };
    ITEMS.iter().find(|i| i.key == w)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plant {
    pub kind: String,
    pub ready_at: f64,
    pub tended: f64,
}

/// A deal offered to `buyer`.
#[derive(Debug, Clone)]
pub(super) struct Offer {
    pub seller: (Uid, String),
    pub item: &'static str,
    pub qty: u32,
    pub price: i64,
    pub expires: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Blackjack {
    pub room: Room,
    pub name: String,
    pub bet: i64,
    pub deck: Vec<u8>,
    pub me: Vec<u8>,
    pub dealer: Vec<u8>,
    pub deadline: f64,
}

fn card(c: u8) -> String {
    let r = c % 13;
    let face = match r {
        0 => "A".to_owned(),
        10 => "J".to_owned(),
        11 => "Q".to_owned(),
        12 => "K".to_owned(),
        n => (n + 1).to_string(),
    };
    let suit = ["♠", "♥", "♦", "♣"][(c / 13) as usize % 4];
    format!("{face}{suit}")
}

pub(super) fn hand_value(h: &[u8]) -> u32 {
    let mut total = 0;
    let mut aces = 0;
    for c in h {
        let r = c % 13;
        total += match r {
            0 => {
                aces += 1;
                11
            }
            9..=12 => 10,
            n => n as u32 + 1,
        };
    }
    while total > 21 && aces > 0 {
        total -= 10;
        aces -= 1;
    }
    total
}

fn show(h: &[u8]) -> String {
    h.iter().map(|c| card(*c)).collect::<Vec<_>>().join(" ")
}

const RED: [u64; 18] = [1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36];

impl Games {
    /// The player's luck bonus right now (0 when sober).
    pub(super) fn luck(&mut self, id: Uid, name: &str, now: f64) -> f64 {
        let p = self.player(id, name);
        if now < p.high_until { p.luck } else { 0.0 }
    }

    /// While high, a loss sometimes gets a second chance.
    pub(super) fn second_chance(&mut self, c: &Ctx) -> bool {
        let l = self.luck(c.user, &c.name, c.now);
        l > 0.0 && self.rng.chance(l * 3.0)
    }

    fn jail(&mut self, id: Uid, name: &str, now: f64, secs: f64) {
        self.dirty = true;
        let p = self.player(id, name);
        p.jail_until = p.jail_until.max(now) + secs;
        p.busts += 1;
    }

    /// Some(reason) when this player can't play right now.
    pub(super) fn locked_up(&mut self, c: &Ctx, cmd: &str) -> Option<String> {
        const FREE: [&str; 9] = ["help", "commands", "bal", "balance", "jail", "bail", "top", "crime", ""];
        if FREE.contains(&cmd) {
            return None;
        }
        let p = self.player(c.user, &c.name);
        if c.now < p.jail_until {
            let left = p.jail_until - c.now;
            return Some(format!("🚔 {} is in jail for {} more. kb!bail to pay your way out.", c.name, dur(left)));
        }
        if c.now < p.knocked_until {
            let left = p.knocked_until - c.now;
            return Some(format!("😵 {} is passed out from a bad trip. Wake up in {}.", c.name, dur(left)));
        }
        None
    }

    fn bail_cost(left: f64) -> i64 {
        ((left / 60.0).ceil() as i64 * 40).max(40)
    }

    pub(super) fn jail_info(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name).clone();
        if c.now < p.jail_until {
            let left = p.jail_until - c.now;
            format!("🚔 {} has {} left. Bail: {} coins (kb!bail). Times busted: {}.", c.name, dur(left), Self::bail_cost(left), p.busts)
        } else {
            format!("🕊️ {} is free. Times busted: {}.", c.name, p.busts)
        }
    }

    pub(super) fn bail(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name);
        if c.now >= p.jail_until {
            return format!("{} isn't in jail.", c.name);
        }
        let cost = Self::bail_cost(p.jail_until - c.now);
        if p.coins < cost {
            return format!("💸 Bail is {cost} coins and you have {}. Sit tight.", p.coins);
        }
        p.coins -= cost;
        p.jail_until = 0.0;
        let bal = p.coins;
        self.dirty = true;
        format!("🔓 {} paid {cost} coins bail and walks free. Balance: {bal}.", c.name)
    }

    // ---- growing ----------------------------------------------------------

    pub(super) fn grow(&mut self, c: &Ctx, arg: Option<&str>, cook: bool) -> String {
        let Some(it) = arg.and_then(item).or(if cook { Some(&ITEMS[2]) } else { None }) else {
            return "Use kb!grow herb, kb!grow shrooms or kb!cook lsd.".into();
        };
        if it.cooked != cook {
            return if it.cooked { "LSD isn't grown, it's cooked: kb!cook lsd.".into() } else { format!("You grow {}: kb!grow {}.", it.name, it.key) };
        }
        let p = self.player(c.user, &c.name);
        if p.plants.len() >= PLOTS {
            return format!("🪴 All {PLOTS} of your spots are busy. kb!plants to check them.");
        }
        if p.coins < it.cost {
            return format!("Starting {} costs {} coins, you have {}.", it.name, it.cost, p.coins);
        }
        p.coins -= it.cost;
        p.plants.push(Plant { kind: it.key.into(), ready_at: c.now + it.grow, tended: c.now });
        self.dirty = true;
        let verb = if cook { "starts cooking" } else { "plants" };
        format!(
            "{} {} {verb} a batch of {} for {} coins. Ready in {}. Check on it with kb!tend at least every {} or the police may sniff it out.",
            it.emoji,
            c.name,
            it.name,
            it.cost,
            dur(it.grow),
            dur(NEGLECT)
        )
    }

    pub(super) fn plants(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name).clone();
        if p.plants.is_empty() && p.stash.values().all(|n| *n == 0) {
            return format!("🪴 {} has nothing going. kb!grow herb to start.", c.name);
        }
        let mut parts: Vec<String> = p
            .plants
            .iter()
            .map(|pl| {
                let it = item(&pl.kind).unwrap_or(&ITEMS[0]);
                let state = if c.now >= pl.ready_at { "ready!".to_owned() } else { format!("ready in {}", dur(pl.ready_at - c.now)) };
                let care = c.now - pl.tended;
                let warn = if care > NEGLECT { " ⚠️ neglected" } else { "" };
                format!("{} {} {state}{warn}", it.emoji, it.name)
            })
            .collect();
        let stash: Vec<String> = ITEMS.iter().filter_map(|it| p.stash.get(it.key).filter(|n| **n > 0).map(|n| format!("{n} {}", it.name))).collect();
        if !stash.is_empty() {
            parts.push(format!("stash: {}", stash.join(", ")));
        }
        format!("🪴 {}: {}", c.name, parts.join(" · "))
    }

    pub(super) fn tend(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name);
        if p.plants.is_empty() {
            return "You have nothing to tend. kb!grow herb to start.".into();
        }
        for pl in &mut p.plants {
            pl.tended = c.now;
        }
        let n = p.plants.len();
        self.dirty = true;
        format!("💧 {} checks on {n} batch{}. Safe for another {}.", c.name, if n == 1 { "" } else { "es" }, dur(NEGLECT))
    }

    pub(super) fn harvest(&mut self, c: &Ctx) -> String {
        let p = self.player(c.user, &c.name);
        let (ready, growing): (Vec<Plant>, Vec<Plant>) = p.plants.drain(..).partition(|pl| c.now >= pl.ready_at);
        p.plants = growing;
        if ready.is_empty() {
            return "Nothing is ready yet. kb!plants to see how long.".into();
        }
        let mut got: Vec<String> = Vec::new();
        for pl in &ready {
            let it = item(&pl.kind).unwrap_or(&ITEMS[0]);
            *p.stash.entry(it.key.into()).or_default() += it.yield_;
            got.push(format!("{} {} {}", it.yield_, it.emoji, it.name));
        }
        self.dirty = true;
        format!("🧺 {} harvests {}. kb!sell or kb!use them.", c.name, got.join(", "))
    }

    // ---- selling and dealing ----------------------------------------------

    fn take_stash(&mut self, id: Uid, name: &str, it: &Item, qty: u32) -> Result<(), String> {
        let p = self.player(id, name);
        let have = p.stash.get(it.key).copied().unwrap_or(0);
        if qty == 0 {
            return Err("Sell at least 1.".into());
        }
        if have < qty {
            return Err(format!("You only have {have} {}.", it.name));
        }
        p.stash.insert(it.key.into(), have - qty);
        Ok(())
    }

    pub(super) fn sell(&mut self, c: &Ctx, args: &[&str]) -> String {
        let Some(it) = args.first().and_then(|a| item(a)) else {
            return "Use kb!sell herb 3 (or shrooms / lsd). Each street sale risks a bust.".into();
        };
        let have = self.player(c.user, &c.name).stash.get(it.key).copied().unwrap_or(0);
        let qty = match args.get(1) {
            None => 1,
            Some(a) if a.eq_ignore_ascii_case("all") => have,
            Some(a) => a.parse().unwrap_or(0),
        };
        if let Err(e) = self.take_stash(c.user, &c.name, it, qty) {
            return e;
        }
        let luck = self.luck(c.user, &c.name, c.now);
        let bust = (0.12 + 0.015 * qty as f64 - luck).clamp(0.03, 0.6);
        if self.rng.chance(bust) {
            self.jail(c.user, &c.name, c.now, 8.0 * 60.0);
            return format!("🚨 BUSTED! The buyer was a cop. {} loses {qty} {} and goes to jail for 8m.", c.name, it.name);
        }
        let each = (it.price as f64 * (0.7 + self.rng.below(61) as f64 / 100.0)).round() as i64;
        let total = each * qty as i64;
        let bal = self.pay(c.user, &c.name, total);
        format!("🤝 {} sells {qty} {} {} for {total} coins ({each} each). Balance: {bal}.", c.name, it.emoji, it.name)
    }

    pub(super) fn deal(&mut self, c: &Ctx, args: &[&str], mentions: &[(Uid, String)]) -> String {
        let usage = "Use kb!deal @name herb 3 200 (item, amount, total price). They answer kb!buy or kb!nodeal.";
        let target = mentions.first().cloned().or_else(|| args.first().and_then(|a| self.find_player(a)));
        let words: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('@') && self.find_player(a).is_none_or(|_| item(a).is_some())).collect();
        let it = words.iter().find_map(|w| item(w));
        let nums: Vec<i64> = words.iter().filter_map(|w| w.parse().ok()).collect();
        let (Some((tid, tname)), Some(it), [qty, price]) = (target, it, nums.as_slice()) else { return usage.into() };
        if tid == c.user {
            return "You can't deal to yourself.".into();
        }
        if *qty <= 0 || *price < 0 {
            return usage.into();
        }
        let have = self.player(c.user, &c.name).stash.get(it.key).copied().unwrap_or(0);
        if (have as i64) < *qty {
            return format!("You only have {have} {}.", it.name);
        }
        self.offers.insert(tid, Offer { seller: (c.user, c.name.clone()), item: it.key, qty: *qty as u32, price: *price, expires: c.now + DEAL_TIMEOUT });
        format!("🕶️ {} offers {tname} {qty} {} {} for {price} coins. {tname}: kb!buy or kb!nodeal (90s).", c.name, it.emoji, it.name)
    }

    pub(super) fn buy(&mut self, c: &Ctx) -> String {
        let Some(o) = self.offers.remove(&c.user).filter(|o| c.now <= o.expires) else {
            return "Nobody is offering you anything.".into();
        };
        let it = item(o.item).unwrap_or(&ITEMS[0]);
        let coins = self.player(c.user, &c.name).coins;
        if coins < o.price {
            return format!("You need {} coins and have {coins}. Deal's off.", o.price);
        }
        if let Err(e) = self.take_stash(o.seller.0, &o.seller.1, it, o.qty) {
            return format!("Deal's off: {} doesn't have it any more ({e}).", o.seller.1);
        }
        // Hand-to-hand deals are safer than the street, not safe.
        if self.rng.chance(0.06) {
            self.jail(o.seller.0, &o.seller.1, c.now, 5.0 * 60.0);
            self.jail(c.user, &c.name, c.now, 5.0 * 60.0);
            return format!("🚨 A patrol car rolls by. {} and {} both get 5m in jail and the goods are gone.", o.seller.1, c.name);
        }
        self.pay(c.user, &c.name, -o.price);
        self.pay(o.seller.0, &o.seller.1, o.price);
        *self.player(c.user, &c.name).stash.entry(it.key.into()).or_default() += o.qty;
        format!("🤝 Deal done: {} bought {} {} {} from {} for {} coins.", c.name, o.qty, it.emoji, it.name, o.seller.1, o.price)
    }

    pub(super) fn nodeal(&mut self, c: &Ctx) -> String {
        match self.offers.remove(&c.user) {
            Some(o) => format!("{} turns down {}'s deal.", c.name, o.seller.1),
            None => "Nobody is offering you anything.".into(),
        }
    }

    // ---- using --------------------------------------------------------------

    pub(super) fn use_item(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        let Some(it) = arg.and_then(item) else {
            return "Use kb!use herb, kb!use shrooms or kb!use lsd. Better luck at everything for a while.".into();
        };
        if let Err(e) = self.take_stash(c.user, &c.name, it, 1) {
            return e;
        }
        let p = self.player(c.user, &c.name);
        let already = c.now < p.high_until;
        if already && self.rng.chance(0.35) {
            let p = self.player(c.user, &c.name);
            p.high_until = 0.0;
            p.luck = 0.0;
            p.knocked_until = c.now + 5.0 * 60.0;
            self.dirty = true;
            return format!("😵 {} overdid it. Bad trip! Passed out for 5m.", c.name);
        }
        let p = self.player(c.user, &c.name);
        p.luck = if already { p.luck.max(it.luck) } else { it.luck };
        p.high_until = p.high_until.max(c.now) + it.high;
        let (luck, left) = (p.luck, p.high_until - c.now);
        self.dirty = true;
        format!("{} {} uses {}. +{}% luck for {}. Don't push it.", it.emoji, c.name, it.name, (luck * 100.0).round(), dur(left))
    }

    // ---- theft ------------------------------------------------------------

    pub(super) fn steal(&mut self, c: &Ctx, args: &[&str], mentions: &[(Uid, String)]) -> String {
        let Some((tid, tname)) = mentions.first().cloned().or_else(|| args.first().and_then(|a| self.find_player(a))) else {
            return "Use kb!steal @name. Fail and you go to jail.".into();
        };
        if tid == c.user {
            return "You pat your own pockets. Nothing.".into();
        }
        let me = self.player(c.user, &c.name);
        let wait = me.last_steal + STEAL_EVERY - c.now;
        if me.last_steal > 0.0 && wait > 0.0 {
            return format!("🕵️ Lay low for {}s before trying again.", wait.ceil() as i64);
        }
        me.last_steal = c.now;
        self.dirty = true;
        let target = self.player(tid, &tname).coins;
        if target < 20 {
            return format!("{tname} is broke. Not worth it.");
        }
        let luck = self.luck(c.user, &c.name, c.now);
        // The richer the target, the better their security.
        let chance = (0.6 * 300.0 / (300.0 + target as f64) + 0.08 + luck).clamp(0.05, 0.75);
        if !self.rng.chance(chance) {
            self.jail(c.user, &c.name, c.now, 6.0 * 60.0);
            return format!("🚨 {} got caught with a hand in {tname}'s pocket. 6m in jail. (odds were {}%)", c.name, (chance * 100.0).round());
        }
        let pct = 10 + self.rng.below(21) as i64;
        let amount = (target * pct / 100).clamp(1, 2000);
        self.pay(tid, &tname, -amount);
        let bal = self.pay(c.user, &c.name, amount);
        format!("🦹 {} lifts {amount} coins from {tname}! Balance: {bal}. (odds were {}%)", c.name, (chance * 100.0).round())
    }

    // ---- blackjack ----------------------------------------------------------

    fn draw(&mut self, uid: Uid) -> u8 {
        let bj = self.blackjack.get_mut(&uid).expect("hand");
        if bj.deck.is_empty() {
            bj.deck = (0..52).collect();
        }
        let i = self.rng.below(bj.deck.len() as u64) as usize;
        self.blackjack.get_mut(&uid).unwrap().deck.swap_remove(i)
    }

    pub(super) fn blackjack_start(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        if self.blackjack.contains_key(&c.user) {
            return "Finish your hand first: kb!hit, kb!stand or kb!double.".into();
        }
        let bet = match self.take_bet(c, arg) {
            Ok(b) => b,
            Err(e) => return e,
        };
        self.blackjack.insert(c.user, Blackjack { room: c.room, name: c.name.clone(), bet, deck: (0..52).collect(), me: vec![], dealer: vec![], deadline: c.now + BJ_TIMEOUT });
        for _ in 0..2 {
            let a = self.draw(c.user);
            let b = self.draw(c.user);
            let bj = self.blackjack.get_mut(&c.user).unwrap();
            bj.me.push(a);
            bj.dealer.push(b);
        }
        let bj = self.blackjack[&c.user].clone();
        if hand_value(&bj.me) == 21 {
            return self.blackjack_finish(c.user, "Blackjack!");
        }
        format!("🃏 {} · you: {} ({}) · dealer: {} ?? · kb!hit, kb!stand or kb!double", c.name, show(&bj.me), hand_value(&bj.me), card(bj.dealer[0]))
    }

    pub(super) fn blackjack_move(&mut self, c: &Ctx, mv: &str) -> String {
        let Some(bj) = self.blackjack.get(&c.user).cloned() else {
            return "You're not in a hand. kb!blackjack [bet] to start.".into();
        };
        match mv {
            "hit" => {
                let x = self.draw(c.user);
                let bj = self.blackjack.get_mut(&c.user).unwrap();
                bj.me.push(x);
                bj.deadline = c.now + BJ_TIMEOUT;
                let v = hand_value(&bj.me);
                let me = show(&bj.me);
                if v > 21 {
                    return self.blackjack_finish(c.user, "Bust!");
                }
                if v == 21 {
                    return self.blackjack_finish(c.user, "21!");
                }
                format!("🃏 {} · you: {me} ({v}) · kb!hit or kb!stand", c.name)
            }
            "double" => {
                if bj.me.len() != 2 {
                    return "You can only double on your first two cards.".into();
                }
                let have = self.player(c.user, &c.name).coins;
                if have < bj.bet {
                    return format!("Doubling needs {} more coins, you have {have}.", bj.bet);
                }
                self.pay(c.user, &c.name, -bj.bet);
                let x = self.draw(c.user);
                let bj = self.blackjack.get_mut(&c.user).unwrap();
                bj.bet *= 2;
                bj.me.push(x);
                self.blackjack_finish(c.user, "Doubled down.")
            }
            _ => self.blackjack_finish(c.user, "Stand."),
        }
    }

    /// Dealer plays, then pays out.
    pub(super) fn blackjack_finish(&mut self, uid: Uid, why: &str) -> String {
        let mine = hand_value(&self.blackjack[&uid].me);
        let natural = mine == 21 && self.blackjack[&uid].me.len() == 2;
        if mine <= 21 {
            while hand_value(&self.blackjack[&uid].dealer) < 17 {
                let x = self.draw(uid);
                self.blackjack.get_mut(&uid).unwrap().dealer.push(x);
            }
        }
        let bj = self.blackjack.remove(&uid).unwrap();
        let dealer = hand_value(&bj.dealer);
        let (payout, verdict) = if mine > 21 {
            (0, "you lose")
        } else if natural && !(dealer == 21 && bj.dealer.len() == 2) {
            (bj.bet + bj.bet * 3 / 2, "blackjack pays 3:2")
        } else if dealer > 21 || mine > dealer {
            (bj.bet * 2, "you win")
        } else if mine == dealer {
            (bj.bet, "push, bet back")
        } else {
            (0, "dealer wins")
        };
        let bal = if payout > 0 { self.pay(uid, &bj.name, payout) } else { self.player(uid, &bj.name).coins };
        let net = payout - bj.bet;
        format!(
            "🃏 {why} {} · you: {} ({mine}) · dealer: {} ({dealer}) · {verdict}{} · Balance: {bal}",
            bj.name,
            show(&bj.me),
            show(&bj.dealer),
            if net > 0 { format!(" +{net}") } else if net < 0 { format!(" {net}") } else { String::new() }
        )
    }

    // ---- quick rng games ----------------------------------------------------

    pub(super) fn roulette(&mut self, c: &Ctx, args: &[&str]) -> String {
        let usage = "Use kb!roulette <red|black|odd|even|low|high|green|0-36> [bet]. Colours etc pay x2, a number or green pays x36.";
        let Some(pick) = args.first().map(|a| a.to_lowercase()) else { return usage.into() };
        let number: Option<u64> = pick.parse().ok().filter(|n| *n <= 36);
        let valid = number.is_some() || ["red", "black", "odd", "even", "low", "high", "green"].contains(&pick.as_str());
        if !valid {
            return usage.into();
        }
        let bet = match self.take_bet(c, args.get(1).copied()) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let wins = |n: u64| -> bool {
            match (number, pick.as_str()) {
                (Some(x), _) => n == x,
                (_, "green") => n == 0,
                (_, "red") => RED.contains(&n),
                (_, "black") => n != 0 && !RED.contains(&n),
                (_, "odd") => n % 2 == 1,
                (_, "even") => n != 0 && n % 2 == 0,
                (_, "low") => (1..=18).contains(&n),
                (_, "high") => (19..=36).contains(&n),
                _ => false,
            }
        };
        let mut n = self.rng.below(37);
        let mut lucky = "";
        if !wins(n) && self.second_chance(c) {
            n = self.rng.below(37);
            lucky = " (your luck spins it again)";
        }
        let colour = if n == 0 { "🟢" } else if RED.contains(&n) { "🔴" } else { "⚫" };
        if wins(n) {
            let mult = if number.is_some() || pick == "green" { 36 } else { 2 };
            let bal = self.pay(c.user, &c.name, bet * mult);
            format!("🎡 {colour} {n}{lucky}! {} wins {} (x{mult}). Balance: {bal}.", c.name, bet * mult)
        } else {
            let bal = self.player(c.user, &c.name).coins;
            format!("🎡 {colour} {n}{lucky}. {} loses {bet}. Balance: {bal}.", c.name)
        }
    }

    pub(super) fn crash(&mut self, c: &Ctx, args: &[&str]) -> String {
        let usage = "Use kb!crash <cash out at, e.g. 2.5> [bet]. If the rocket gets that high you win bet × that.";
        let Some(target) = args.first().and_then(|a| a.trim_end_matches(['x', 'X']).parse::<f64>().ok()).filter(|t| *t >= 1.1 && *t <= 50.0) else {
            return usage.into();
        };
        let bet = match self.take_bet(c, args.get(1).copied()) {
            Ok(b) => b,
            Err(e) => return e,
        };
        // 4% house edge: P(crash >= x) = 0.96 / x.
        let roll = |rng: &mut Rng| {
            let u = (rng.below(1_000_000) as f64 + 1.0) / 1_000_001.0;
            (0.96 / u).max(1.0)
        };
        let mut at = roll(&mut self.rng);
        let mut lucky = "";
        if at < target && self.second_chance(c) {
            at = roll(&mut self.rng);
            lucky = " (lucky relaunch)";
        }
        if at >= target {
            let win = (bet as f64 * target).floor() as i64;
            let bal = self.pay(c.user, &c.name, win);
            format!("🚀 The rocket reached {at:.2}x{lucky}. {} cashed out at {target:.2}x for {win}! Balance: {bal}.", c.name)
        } else {
            let bal = self.player(c.user, &c.name).coins;
            format!("💥 Crashed at {at:.2}x{lucky}. {} wanted {target:.2}x and loses {bet}. Balance: {bal}.", c.name)
        }
    }

    pub(super) fn wheel(&mut self, c: &Ctx, arg: Option<&str>) -> String {
        let bet = match self.take_bet(c, arg) {
            Ok(b) => b,
            Err(e) => return e,
        };
        // (label, multiplier ×10, weight)
        const W: [(&str, i64, u64); 7] = [("💀 0x", 0, 30), ("🥉 0.5x", 5, 25), ("➖ 1x", 10, 20), ("🥈 1.5x", 15, 12), ("🥇 2x", 20, 8), ("💎 3x", 30, 4), ("👑 10x", 100, 1)];
        let total: u64 = W.iter().map(|w| w.2).sum();
        let spin = |rng: &mut Rng| {
            let mut x = rng.below(total);
            for w in W {
                if x < w.2 {
                    return w;
                }
                x -= w.2;
            }
            W[0]
        };
        let mut w = spin(&mut self.rng);
        let mut lucky = "";
        if w.1 < 10 && self.second_chance(c) {
            w = spin(&mut self.rng);
            lucky = " (spun again on luck)";
        }
        let win = bet * w.1 / 10;
        let bal = if win > 0 { self.pay(c.user, &c.name, win) } else { self.player(c.user, &c.name).coins };
        format!("🎡 The wheel lands on {}{lucky}. {} gets {win} back from {bet}. Balance: {bal}.", w.0, c.name)
    }

    // ---- timers -------------------------------------------------------------

    pub(super) fn crime_tick(&mut self, now: f64, out: &mut Out) {
        // Blackjack hands left alone stand on their own.
        let idle: Vec<Uid> = self.blackjack.iter().filter(|(_, b)| now > b.deadline).map(|(k, _)| *k).collect();
        for uid in idle {
            let room = self.blackjack[&uid].room;
            let line = self.blackjack_finish(uid, "Took too long, standing.");
            out.push((room, line));
        }
        self.offers.retain(|_, o| now <= o.expires);
        // Police raids on neglected grows.
        if now < self.next_raid_check {
            return;
        }
        self.next_raid_check = now + RAID_EVERY;
        let neglected: Vec<(Uid, String)> =
            self.saved.players.iter().filter(|(_, p)| p.plants.iter().any(|pl| now - pl.tended > NEGLECT) && now >= p.jail_until).map(|(id, p)| (*id, p.name.clone())).collect();
        for (id, name) in neglected {
            let luck = self.luck(id, &name, now);
            if !self.rng.chance((RAID_CHANCE - luck).max(0.05)) {
                continue;
            }
            let lost = std::mem::take(&mut self.player(id, &name).plants).len();
            self.jail(id, &name, now, 10.0 * 60.0);
            if let Some(room) = self.last_room.get(&id).copied() {
                out.push((room, format!("🚔 RAID! The police found {name}'s neglected grow. {lost} batch{} seized, 10m in jail.", if lost == 1 { "" } else { "es" })));
            }
        }
    }
}

pub(super) fn crime_help() -> String {
    "🕶️ CRIME · kb!grow herb|shrooms · kb!cook lsd · kb!plants · kb!tend (every 15m or risk a raid) · kb!harvest · kb!sell herb 3 · kb!deal @name herb 3 200 (kb!buy / kb!nodeal) · kb!use herb: luck boost · kb!steal @name (1m cooldown, fail = jail) · kb!jail · kb!bail".into()
}
