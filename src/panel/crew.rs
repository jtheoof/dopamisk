//! My characters in the game: what they fly, how full their holds are, who
//! they are for their portraits, and EVE's prices for what they mine. Those
//! who show them have it from here (the Mining window, the tackled alert).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task};

use super::logins::Logins;
use super::mining::Mining;
use super::store::Store;
use crate::assets::load::{self, Disk, Esi, Prices};
use crate::eve_api::in_parallel;
use crate::eve_data::types;
use crate::eve_focus;
use crate::eve_login::{Logins as Kept, Problem};
use crate::eve_settings::layout::Layout;
use crate::intel::positions::now;
use crate::mining::holds::{Holds, Inside, Not, Stacks};
use crate::mining::log::Mined;
use crate::mining::price::{self, Terms};
use crate::mining::tally::Summary;
use crate::tackled::ships::{self, Ships};

/// Seconds before EVE is asked for prices again if it didn't answer.
const PRICES_AGAIN: i64 = 60;
/// How far back the logs are read for who a miner is.
const PLAYED: Duration = Duration::from_secs(7 * 24 * 3600);
/// How often EVE is asked what ship those with a client fly.
const ROUND: Duration = Duration::from_secs(60);
/// How long the Mining window offers to undo what was done to a hold.
const HOLD_SAID: i64 = 600;

/// What was done to a hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldSaid {
    pub says: String,
    pub is_problem: bool,
}

/// Something that was copied was taken.
pub struct Took;

impl EventEmitter<Took> for Crew {}

pub struct Crew {
    store: Entity<Store>,
    mining: Entity<Mining>,
    logins: Entity<Logins>,
    /// How full the holds are.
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
    /// Not in a map that runs by itself, next to a Dopamisk.
    enabled: bool,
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
                _store: cx.observe(store, |c, _, cx| c.settings_changed(cx)),
            };
            crew.settings_changed(cx);
            crew
        })
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        self.keep_asking(cx);
        cx.notify();
    }

    /// What was mined in the session that goes on and what's left, for all
    /// who show it.
    pub fn summary(&self, now: i64, cx: &App) -> Summary {
        let sessions = &self.mining.read(cx).sessions;
        let prices = self.prices(sessions.terms(sessions.current()));
        sessions.summary(now, prices)
    }

    pub fn hold(&self, who: &str) -> Option<Inside> {
        self.holds.inside(who)
    }

    /// Whose holds something is known of.
    pub fn holders(&self) -> Vec<String> {
        self.holds.known().cloned().collect()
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

    // ---- what's in the holds ----------------------------------------------

    /// All of a hold was copied, in `who`'s client if that's known.
    pub fn hold_copied(&mut self, stacks: Stacks, who: Option<String>, cx: &mut Context<Self>) {
        let Some(who) = who else {
            cx.emit(Took);
            self.asking = Some(stacks);
            // The window asks for itself.
            self.said = None;
            self.show_holds(cx);
            return cx.notify();
        };
        self.asking = None;
        match self.holds.set(&who, stacks, now()) {
            Ok(()) => {
                cx.emit(Took);
                let says = format!("{who}'s hold set from what you copied");
                self.tell(says);
                self.show_holds(cx);
            }
            // Ore in a hangar, most likely: nobody asked for it to be taken.
            Err(_) if !self.watched => return,
            Err(not) => {
                let ship = self.ship(&who).unwrap_or("ship");
                let says = match not {
                    Not::NoHold => format!("Not taken: {who}'s {ship} has no mining hold"),
                    Not::TooMuch => format!("Not taken: it's more than {who}'s {ship} holds"),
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
            [who] => format!("{who}'s hold counts from empty"),
            _ => format!("{} holds count from empty", who.len()),
        };
        self.tell(says);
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

    fn tell(&mut self, says: String) {
        let is_problem = false;
        self.said = Some((HoldSaid { says, is_problem }, now()));
    }

    fn holds_changed(&mut self, cx: &mut Context<Self>) {
        self.save_holds();
        cx.notify();
    }

    fn holds_file() -> PathBuf {
        crate::paths::log_dir().join("holds.json")
    }

    /// Something was mined just now, or compressed.
    pub fn mined(&mut self, mined: &Mined) {
        if !self.enabled {
            return;
        }
        self.holds.add(mined);
    }

    /// What was mined before Dopamisk started, by time.
    pub fn mined_earlier(&mut self, lines: &[Mined]) {
        if !self.enabled {
            return;
        }
        self.holds.restart();
        lines.iter().for_each(|line| self.holds.add(line));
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
        cx.notify();
    }

    /// While something needs it, know what those with a client fly: before one
    /// is held, and how much their holds take.
    fn keep_asking(&mut self, cx: &mut Context<Self>) {
        let warns = self.store.read(cx).config().alerts.tackled.on;
        let wanted = self.watched || warns;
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
