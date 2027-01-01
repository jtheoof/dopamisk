//! My characters in the game: what they fly, how full their holds are, who
//! they are for their portraits, and EVE's prices for what they mine. Those
//! who show them have it from here (the Mining window, the tackled alert, the
//! notifications), and it reminds the player to compress.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task};

use super::logins::Logins;
use super::mining::Mining;
use super::store::Store;
use crate::alerts::rules::{Mining as Asks, MiningEvent, Rule};
use crate::assets::load::{self, Disk, Esi, Prices};
use crate::eve_api::in_parallel;
use crate::eve_data::{sites, types};
use crate::eve_focus;
use crate::eve_login::{Logins as Kept, Problem};
use crate::eve_settings::layout::Layout;
use crate::intel::positions::now;
use crate::mining::full::ungraded;
use crate::mining::holds::{self, Holds, Inside, Not, Stacks, Unloading};
use crate::mining::log::Mined;
use crate::mining::price::{self, Terms};
use crate::mining::reminder::Timer;
use crate::mining::rows::room;
use crate::mining::tally::Summary;
use crate::mining::words::{name, percent};
use crate::tackled::ships::{self, Ships};

/// How often it's seen whether it's time to compress.
const TICK: Duration = Duration::from_secs(1);
/// Seconds before EVE is asked for prices again if it didn't answer.
const PRICES_AGAIN: i64 = 60;
/// How far back the logs are read for who a miner is.
const PLAYED: Duration = Duration::from_secs(7 * 24 * 3600);
/// How often EVE is asked what ship those with a client fly.
const ROUND: Duration = Duration::from_secs(60);
/// How long the Mining window offers to undo what was done to a hold.
const HOLD_SAID: i64 = 10;
/// What an alert's card shows when it's tried: a Hulk.
const SAMPLE_SHIP: u32 = 22544;
const SAMPLE_CRYSTAL: &str = "Variegated Asteroid Mining Crystal Type A II";
const SAMPLE_MODULE: &str = "Modulated Strip Miner II";
/// From here on a hold is nearly full if no alert says so any more.
const NEARLY_FULL: u32 = 75;

/// What a small notification says, that nobody has to do something with.
#[derive(Debug, Clone, PartialEq)]
pub enum Whisper {
    Says(String),
    Hold(HoldSays),
    Crystal(CrystalSays),
    Asteroid(AsteroidSays),
}

/// A mining crystal that's destroyed.
#[derive(Debug, Clone, PartialEq)]
pub struct CrystalSays {
    pub who: String,
    pub crystal: String,
    /// Its type, for its picture.
    pub id: Option<u32>,
    /// What it was in.
    pub module: String,
    /// Only shows what one looks like.
    pub sample: bool,
}

impl CrystalSays {
    pub fn new(who: &str, crystal: &str, module: &str) -> Self {
        CrystalSays {
            who: who.to_string(),
            crystal: crystal.to_string(),
            id: types().called(crystal).map(|t| t.id),
            module: module.to_string(),
            sample: false,
        }
    }
}

/// An asteroid that somebody mined to its end, one of these for each who was on
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct AsteroidSays {
    pub who: String,
    /// What mined it.
    pub module: String,
    /// Which one it was: see `Engine::take_asteroid`.
    pub asteroid: u64,
    /// Only shows what one looks like.
    pub sample: bool,
}

/// How full a hold is.
#[derive(Debug, Clone, PartialEq)]
pub struct HoldSays {
    pub who: String,
    /// By its type.
    pub ship: Option<u32>,
    /// In percent, and in m³: "~8.7k / 11.5k m³".
    pub full: Option<(u32, String)>,
    pub is_full: bool,
    /// What takes most of its room, by its largest stack, and its name.
    pub mostly: Option<(u32, String)>,
    /// Only shows what one looks like: it stays as it is.
    pub sample: bool,
}

impl Whisper {
    /// In words alone, for the desktop's.
    pub fn says(&self) -> String {
        match self {
            Whisper::Says(says) => says.clone(),
            Whisper::Crystal(c) => format!("{}'s mining crystal is destroyed", c.who),
            Whisper::Asteroid(a) => format!("{} depleted an asteroid", a.who),
            Whisper::Hold(hold) if hold.is_full => format!("{}'s hold is full", hold.who),
            Whisper::Hold(hold) => format!("{}'s hold is nearly full", hold.who),
        }
    }

    fn time_to_compress() -> Self {
        Whisper::Says("Time to compress".into())
    }

    /// Whether it's about the same: the newer one counts.
    pub fn is_of(&self, other: &Whisper) -> bool {
        match (self, other) {
            (Whisper::Hold(a), Whisper::Hold(b)) => a.who == b.who,
            // Two miners of a ship may lose the same at once.
            (Whisper::Crystal(a), Whisper::Crystal(b)) => a.sample && b.sample,
            (Whisper::Asteroid(a), Whisper::Asteroid(b)) => a.sample && b.sample,
            _ => self == other,
        }
    }
}

/// The ore that takes most of the room, in all its grades: how many others
/// there are too, unless it's more than half.
fn mostly(inside: &Inside) -> Option<(u32, String)> {
    let mut all: Vec<(&str, u32, f64)> = Vec::new();
    for (id, units) in &inside.stacks {
        let of = ungraded(name(*id));
        let m3 = holds::volume(&Stacks::from([(*id, *units)]));
        match all.iter_mut().find(|(name, ..)| *name == of) {
            Some((.., sum)) => *sum += m3,
            // The largest stack comes first.
            None => all.push((of, *id, m3)),
        }
    }
    let (of, id, most) = *all.iter().max_by(|a, b| a.2.total_cmp(&b.2))?;
    let sum = all.iter().map(|(.., m3)| m3).sum::<f64>() + inside.other;
    let says = match all.len() - 1 {
        n if n > 0 && most < sum / 2. => format!("{of} +{n}"),
        _ => of.to_string(),
    };
    Some((id, says))
}

/// What was done to a hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldSaid {
    pub says: String,
    pub is_problem: bool,
}

/// Some came, for the notifications to show.
pub struct Whispers(pub Vec<Whisper>);

impl EventEmitter<Whispers> for Crew {}

/// What these alerts ask for is there, by the count: it's for the Alerts
/// screen to do what they say.
pub struct Due {
    pub rules: Vec<Rule>,
    pub says: Whisper,
}

impl EventEmitter<Due> for Crew {}

/// Something that was copied was taken.
pub struct Took;

impl EventEmitter<Took> for Crew {}

pub struct Crew {
    store: Entity<Store>,
    mining: Entity<Mining>,
    logins: Entity<Logins>,
    /// When so many minutes of mining are over, for each number that an alert
    /// asks for.
    timers: BTreeMap<u32, Timer>,
    holds: Holds,
    /// A copied hold nobody knows the pilot of: the player has to say.
    pub asking: Option<Stacks>,
    /// What was done to a hold last, and since when that's said.
    said: Option<(HoldSaid, i64)>,
    /// What my characters fly.
    ships: Ships,
    /// Asks about it now and then, while something needs it.
    round: Option<Task<()>>,
    prices: Arc<Prices>,
    /// The Mining window is open.
    watched: bool,
    /// None while EVE is asked.
    prices_next: Option<i64>,
    /// My characters by name, and those looked for in the logs.
    ids: HashMap<String, u64>,
    asked: HashSet<String>,
    /// Not in a map that runs by itself, next to a Dopamisk that reminds.
    enabled: bool,
    tick: Option<Task<()>>,
    _store: Subscription,
}

impl Crew {
    pub fn start(
        store: &Entity<Store>,
        mining: &Entity<Mining>,
        logins: &Entity<Logins>,
        enabled: bool,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            // For a button to the client that's in front now.
            let mut front = eve_focus::watch_front();
            cx.spawn(async move |this, cx| {
                while front.next().await.is_some() {
                    if this.update(cx, |_: &mut Self, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
            let mut crew = Crew {
                store: store.clone(),
                mining: mining.clone(),
                logins: logins.clone(),
                timers: BTreeMap::new(),
                // Small, and it has to be there before the logs are.
                holds: match enabled {
                    true => Holds::load(&Self::holds_file()),
                    false => Holds::default(),
                },
                asking: None,
                said: None,
                ships: Ships::default(),
                round: None,
                prices: Arc::default(),
                watched: false,
                prices_next: Some(0),
                ids: HashMap::new(),
                asked: HashSet::new(),
                enabled,
                tick: None,
                _store: cx.observe(store, |c, _, cx| c.settings_changed(cx)),
            };
            crew.settings_changed(cx);
            crew
        })
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        let alerts = &self.store.read(cx).config().alerts;
        let wanted: HashSet<u32> = (alerts.mining()).filter_map(|(_, m)| m.minutes()).collect();
        self.timers.retain(|every, _| wanted.contains(every));
        for every in wanted {
            self.timers.entry(every).or_default();
        }
        self.keep_asking(cx);
        self.look(cx);
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.remind(cx);
        self.keep_time(cx);
    }

    /// What was mined in the session that goes on and what's left, for all
    /// who show it.
    pub fn summary(&self, now: i64, cx: &App) -> Summary {
        let sessions = &self.mining.read(cx).sessions;
        let prices = self.prices(sessions.terms(sessions.current()));
        let mut summary = sessions.summary(now, prices);
        for miner in summary.miners.iter_mut().filter(|m| m.full) {
            // It was emptied since EVE said so.
            let hold = self.holds.inside(&miner.name);
            miner.full = !hold.is_some_and(|h| h.said.is_some() && !h.is_full);
        }
        if let Some(percent) = self.nearly_full(cx) {
            for miner in &mut summary.miners {
                miner.nearly_full = self.holds.is_nearly_full(&miner.name, share(percent));
            }
        }
        summary
    }

    pub fn hold(&self, who: &str) -> Option<Inside> {
        self.holds.inside(who)
    }

    /// Whose holds something is known of.
    pub fn holders(&self) -> Vec<String> {
        self.holds.known().cloned().collect()
    }

    /// Whose holds the Mining window lists: who mined in the session, and all
    /// whose hold something is known of.
    pub fn listed(&self, now: i64, cx: &App) -> Vec<String> {
        let mut all = self.holders();
        let miners = self.summary(now, cx).miners.into_iter();
        all.extend(miners.map(|miner| miner.name));
        all.sort_unstable();
        all.dedup();
        all
    }

    /// What `who` flies, as far as it was asked.
    pub fn ship(&self, who: &str) -> Option<&'static str> {
        let ship = self.holds.ship(who).and_then(|id| types().get(id))?;
        Some(ship.name.as_str())
    }

    /// EVE's average prices, empty before they came.
    pub fn prices(&self, terms: Terms) -> price::Prices<'_> {
        let each = &self.prices.each;
        price::Prices { each, terms }
    }

    /// Where those are from, in a sentence.
    pub fn prices_from(&self) -> String {
        format!("EVE's average prices {}.", self.prices.over(now()))
    }

    /// Whose portrait it is, if that's known.
    pub fn id_of(&self, who: &str) -> Option<u64> {
        self.ids.get(who).copied()
    }

    /// The Mining window was opened or closed: it needs prices and ships too.
    pub fn watch(&mut self, watched: bool, cx: &mut Context<Self>) {
        self.watched = watched;
        self.keep_asking(cx);
    }

    /// Get what the Mining window shows of these.
    pub fn look_up(&mut self, miners: &[String], cx: &mut Context<Self>) {
        self.ask_prices(cx);
        self.find_ids(miners.iter(), cx);
    }

    /// Look again each second: nobody tells of ore.
    fn keep_time(&mut self, cx: &mut Context<Self>) {
        let wanted = self.nearly_full(cx).is_some() || !self.timers.is_empty();
        let wanted = self.enabled && wanted;
        if !wanted {
            self.tick = None;
        } else if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |c, cx| c.look(cx)).is_err() {
                    break;
                }
            }));
        }
    }

    // ---- what's in the holds ----------------------------------------------

    /// All of a hold was copied, in `who`'s client if that's known.
    pub fn hold_copied(&mut self, stacks: Stacks, who: Option<String>, cx: &mut Context<Self>) {
        let Some(who) = who else {
            cx.emit(Took);
            self.asking = Some(stacks);
            self.tell("Whose hold is this? Answer in the Mining window", false, cx);
            // It asks for itself there.
            self.said = None;
            self.show_holds(cx);
            return cx.notify();
        };
        self.asking = None;
        match self.holds.set(&who, stacks, now()) {
            Ok(()) => {
                cx.emit(Took);
                let says = format!("{who}'s hold copied");
                self.tell(&says, false, cx);
                self.show_holds(cx);
            }
            // Ore in a hangar, most likely: nobody asked for it to be taken.
            Err(_) if !self.watched => return,
            Err(not) => {
                let ship = self.ship(&who).unwrap_or("ship");
                let says = match not {
                    Not::NoHold => format!("Not copied: {who}'s {ship} has no mining hold"),
                    Not::TooMuch => format!("Not copied: that's more than fits in {who}'s {ship}"),
                };
                self.said = Some((
                    HoldSaid {
                        says,
                        is_problem: true,
                    },
                    now(),
                ));
            }
        }
        self.holds_changed(cx);
    }

    /// The Mining window has them in the session that goes on.
    fn show_holds(&self, cx: &mut Context<Self>) {
        if self.watched {
            self.mining.update(cx, |m, cx| m.show_holds(cx));
        }
    }

    /// They moved out what was in them.
    pub fn emptied(&mut self, who: &[String], cx: &mut Context<Self>) {
        self.holds.clear(who, now());
        let says = match who {
            [who] => format!("{who}'s hold cleared"),
            _ => format!("{} holds cleared", who.len()),
        };
        self.tell(&says, false, cx);
        self.holds_changed(cx);
    }

    fn unloaded_says(&self) -> String {
        match self.holds.emptied()[..] {
            [who] => format!("{who} unloaded in a station, so the hold was cleared"),
            [a, b] => format!("{a} and {b} unloaded in a station, so their holds were cleared"),
            ref all => format!(
                "{} characters unloaded in a station, so their holds were cleared",
                all.len()
            ),
        }
    }

    /// Who unloaded, and it isn't known if that was all of the hold: what to
    /// ask, and whether it's of more than one.
    pub fn asks_unloaded(&self) -> Option<(String, bool)> {
        Some(match self.holds.asked(now())[..] {
            [] => return None,
            [who] => (
                format!("{who} unloaded in a station. Clear the hold?"),
                false,
            ),
            [a, b] => {
                let says = format!("{a} and {b} unloaded in a station. Clear their holds?");
                (says, true)
            }
            ref all => {
                let n = all.len();
                let says = format!("{n} characters unloaded in a station. Clear their holds?");
                (says, true)
            }
        })
    }

    /// It was all of it.
    pub fn clear_unloaded(&mut self, cx: &mut Context<Self>) {
        self.holds.answer(now());
        if !self.holds.emptied().is_empty() {
            let says = self.unloaded_says();
            self.tell(&says, false, cx);
        }
        self.holds_changed(cx);
    }

    pub fn undo_hold(&mut self, cx: &mut Context<Self>) {
        self.holds.undo();
        self.said = None;
        self.holds_changed(cx);
    }

    /// In m³, or what's known of the ship.
    pub fn set_hold_size(&mut self, who: &str, m3: Option<f64>, cx: &mut Context<Self>) {
        self.holds.set_size(who, m3);
        self.holds_changed(cx);
    }

    /// What was done to a hold a moment ago, and whether it can be undone.
    pub fn hold_said(&self) -> Option<(&HoldSaid, bool)> {
        let (said, at) = self.said.as_ref()?;
        let can_undo = !said.is_problem && self.holds.can_undo();
        (now() - at < HOLD_SAID).then_some((said, can_undo))
    }

    /// In the Mining window, or in a small notification.
    fn tell(&mut self, says: &str, is_problem: bool, cx: &mut Context<Self>) {
        if !self.watched {
            cx.emit(Whispers(vec![Whisper::Says(says.to_string())]));
        }
        let says = says.to_string();
        self.said = Some((HoldSaid { says, is_problem }, now()));
    }

    fn holds_changed(&mut self, cx: &mut Context<Self>) {
        self.save_holds();
        self.look(cx);
        cx.notify();
    }

    // ---- what the alerts for who mines ask --------------------------------

    /// From how many percent on a hold is nearly full, if an alert asks.
    fn nearly_full(&self, cx: &App) -> Option<u32> {
        self.store.read(cx).config().alerts.nearly_full()
    }

    fn holds_file() -> PathBuf {
        crate::paths::log_dir().join("holds.json")
    }

    /// Something was mined just now, or compressed. What it leads to is
    /// looked at with the rest, once a second.
    pub fn mined(&mut self, mined: &Mined, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        // Also without an alert: it's known once there's one.
        match self.holds.add(mined) {
            Some(Unloading::Emptied) => {
                let says = self.unloaded_says();
                self.tell(&says, false, cx);
                self.holds_changed(cx);
            }
            Some(Unloading::Asks { counted }) => {
                if counted && !self.watched {
                    let who = &mined.character;
                    let says = format!("{who} unloaded. Clear the hold in the Mining window?");
                    cx.emit(Whispers(vec![Whisper::Says(says)]));
                }
                cx.notify();
            }
            None => {}
        }
        for timer in self.timers.values_mut() {
            timer.add(mined);
        }
    }

    /// What was mined before Dopamisk started, by time.
    pub fn mined_earlier(&mut self, lines: &[Mined]) {
        if !self.enabled {
            return;
        }
        self.holds.restart();
        for line in lines {
            self.holds.add(line);
        }
        if !self.holds.emptied().is_empty() {
            let (says, is_problem) = (self.unloaded_says(), false);
            self.said = Some((HoldSaid { says, is_problem }, now()));
        }
        self.save_holds();
        for (every, timer) in &mut self.timers {
            timer.earlier(lines, *every, now());
        }
    }

    /// Tell of what the alerts ask for, if it's there.
    fn remind(&mut self, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        let now = now();
        let alerts = &self.store.read(cx).config().alerts;
        let rules: Vec<(Rule, Asks)> = (alerts.mining())
            .map(|(rule, asks)| (rule.clone(), asks.clone()))
            .collect();
        let those = |asks: &dyn Fn(&Asks) -> bool| {
            let those = rules.iter().filter(|(_, a)| asks(a));
            those.map(|(rule, _)| rule.clone()).collect::<Vec<Rule>>()
        };
        for (every, timer) in &mut self.timers {
            if timer.tick(*every, now) {
                cx.emit(Due {
                    rules: those(&|a| a.minutes() == Some(*every)),
                    says: Whisper::time_to_compress(),
                });
            }
        }
        let mut percents: Vec<u32> = rules.iter().filter_map(|(_, a)| a.nearly_full()).collect();
        percents.sort_unstable();
        percents.dedup();
        if percents.is_empty() {
            return;
        }
        // One may get past two of them at once.
        let mut full: BTreeMap<String, Vec<Rule>> = BTreeMap::new();
        for percent in percents {
            for who in self.holds.newly_nearly_full(share(percent), now) {
                let rules = those(&|a| a.nearly_full() == Some(percent));
                full.entry(who).or_default().extend(rules);
            }
        }
        self.save_holds();
        self.find_ids(full.keys(), cx);
        for (who, rules) in full {
            let says = Whisper::Hold(self.hold_says(&who));
            cx.emit(Due { rules, says });
        }
    }

    fn hold_says(&self, who: &str) -> HoldSays {
        let inside = self.hold(who);
        let full = inside.as_ref().and_then(|hold| {
            let share = percent(hold.share()?, 1.);
            Some((share, room(hold)? + " m³"))
        });
        HoldSays {
            who: who.to_string(),
            ship: self.holds.ship(who),
            full,
            is_full: inside.as_ref().is_some_and(|hold| hold.is_full),
            mostly: inside.as_ref().and_then(mostly),
            sample: false,
        }
    }

    /// What there's to say of a hold by now: nothing once there's room in it.
    pub fn still(&self, says: &HoldSays, cx: &App) -> Option<HoldSays> {
        if says.sample {
            return Some(says.clone());
        }
        let share = share(self.nearly_full(cx).unwrap_or(NEARLY_FULL));
        let now = self.hold_says(&says.who);
        (now.is_full || self.holds.is_nearly_full(&says.who, share)).then_some(now)
    }

    fn save_holds(&mut self) {
        let Some(text) = self.holds.take_new() else {
            return;
        };
        // Small, and rare: done at once, so that a later one stays later.
        if let Err(e) = Holds::save(&Self::holds_file(), &text) {
            eprintln!("Mining: what holds take can't be saved: {e}");
        }
    }

    /// A card such as an alert that `asks` shows, with the first of my
    /// characters.
    pub fn sample(&mut self, asks: &Asks, cx: &mut Context<Self>) -> Option<Whisper> {
        let who = self.store.read(cx).config().characters.first();
        let who = who.map_or("Ana Prime", |n| n.as_str()).to_string();
        self.find_ids([&who].into_iter(), cx);
        let event = MiningEvent::ALL.into_iter().find(|e| asks.of.contains(e))?;
        Some(match event {
            MiningEvent::NearlyFull => Whisper::Hold(HoldSays {
                who,
                ship: Some(SAMPLE_SHIP),
                full: Some((76, "~8.7k / 11.5k m³".to_string())),
                is_full: false,
                mostly: sites().ore("Veldspar").map(|id| (id, "Veldspar".into())),
                sample: true,
            }),
            MiningEvent::Every => Whisper::time_to_compress(),
            MiningEvent::CrystalDestroyed => Whisper::Crystal(CrystalSays {
                sample: true,
                ..CrystalSays::new(&who, SAMPLE_CRYSTAL, SAMPLE_MODULE)
            }),
            MiningEvent::AsteroidDepleted => Whisper::Asteroid(AsteroidSays {
                who,
                module: SAMPLE_MODULE.to_string(),
                asteroid: 0,
                sample: true,
            }),
        })
    }

    // ---- what they need ---------------------------------------------------

    /// EVE has other prices once an hour at most.
    fn ask_prices(&mut self, cx: &mut Context<Self>) {
        if self.prices_next.is_none_or(|next| now() < next) {
            return;
        }
        self.prices_next = None;
        let last = self.prices.clone();
        let asked = cx.background_spawn(async move { load::prices(&Esi, &Disk::shared(), last) });
        cx.spawn(async move |this, cx| {
            let prices = asked.await;
            let _ = this.update(cx, |c, cx| {
                c.prices_next = Some(prices.until().max(now() + PRICES_AGAIN));
                c.prices = prices;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ships(&self) -> &Ships {
        &self.ships
    }

    /// Ask EVE what these fly, who were caught at that time. Nothing waits
    /// for it.
    pub fn ask_ships(&mut self, held: &[(String, i64)], cx: &mut Context<Self>) {
        let (now, ships) = (now(), &mut self.ships);
        let due = held
            .iter()
            .filter(|(p, since)| ships.is_due(p, *since, now));
        let due: Vec<String> = due.map(|(pilot, _)| pilot.clone()).collect();
        if due.is_empty() {
            return;
        }
        let told = cx.background_spawn(async move { fly(due) });
        cx.spawn(async move |this, cx| {
            let told = told.await;
            let _ = this.update(cx, |c, cx| c.told_ships(told, cx));
        })
        .detach();
    }

    fn told_ships(&mut self, told: Vec<Told>, cx: &mut Context<Self>) {
        // The logins may have been looked up for it.
        self.logins.update(cx, |l, cx| l.sync(cx));
        for (pilot, answer) in told {
            if let Ok(ship) = answer {
                self.holds.flies(&pilot, ship);
            }
            self.ships.told(pilot, answer, now());
        }
        self.look(cx);
        cx.notify();
    }

    /// While something needs it, know what those with a client fly: before one
    /// is held, and how much their holds take.
    fn keep_asking(&mut self, cx: &mut Context<Self>) {
        let reminds = self.nearly_full(cx).is_some();
        let warns = self.store.read(cx).config().alerts.is_tackled_on();
        let wanted = self.watched || reminds || warns;
        if !self.enabled || !wanted {
            self.round = None;
        } else if self.round.is_none() {
            self.round = Some(cx.spawn(async move |this, cx| loop {
                let playing =
                    cx.background_spawn(async { crate::waypoint::clients().unwrap_or_default() });
                let mut playing = playing.await;
                // Those were asked about when they were caught.
                let new = this.update(cx, |c, _| {
                    playing.retain(|name| !c.ships.is_caught(name, now()));
                });
                if new.is_err() {
                    break;
                }
                let told = cx.background_spawn(async move { fly(playing) });
                let told = told.await;
                if this.update(cx, |c, cx| c.told_ships(told, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(ROUND).await;
            }));
        }
    }

    /// Find out who these are, for their portraits.
    pub fn find_ids<'a>(
        &mut self,
        names: impl Iterator<Item = &'a String>,
        cx: &mut Context<Self>,
    ) {
        let new = names.filter(|n| !self.asked.contains(*n));
        let new: Vec<String> = new.cloned().collect();
        if new.is_empty() {
            return;
        }
        self.asked.extend(new);
        for login in self.logins.read(cx).known.logins() {
            self.ids.insert(login.name.clone(), login.id);
        }
        if self.asked.iter().all(|name| self.ids.contains_key(name)) {
            return;
        }
        let dir = self.store.read(cx).config().eve_settings_dir.clone();
        let seen = cx.background_spawn(async move {
            let since = SystemTime::now().checked_sub(PLAYED);
            let layout = Layout::discover(dir.as_deref()).ok()?;
            Some(layout.seen(since?))
        });
        cx.spawn(async move |this, cx| {
            let seen = seen.await.unwrap_or_default();
            let _ = this.update(cx, |c, cx| {
                c.ids.extend(seen.into_iter().map(|s| (s.name, s.id)));
                cx.notify();
            });
        })
        .detach();
    }
}

fn share(percent: u32) -> f64 {
    f64::from(percent) / 100.
}

/// A pilot, and what EVE says they fly.
type Told = (String, Result<u32, Problem>);

/// What `pilots` fly, of those whose login allows it. Waits.
fn fly(pilots: Vec<String>) -> Vec<Told> {
    if pilots.is_empty() {
        return Vec::new();
    }
    let logins = Kept::shared();
    let known = ships::known(logins);
    let told = in_parallel(&pilots, |pilot| {
        Some((pilot.clone(), ships::ask(logins, &known, pilot)?))
    });
    told.into_iter().flatten().collect()
}
