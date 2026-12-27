//! My characters in the game: what they fly, and who they are for their
//! portraits. Those who show them have it from here (the tackled alert).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, Subscription, Task};

use super::logins::Logins;
use super::store::Store;
use crate::eve_api::in_parallel;
use crate::eve_focus;
use crate::eve_login::{Logins as Kept, Problem};
use crate::eve_settings::layout::Layout;
use crate::intel::positions::now;
use crate::tackled::ships::{self, Ships};

/// How far back the logs are read for who somebody is.
const PLAYED: Duration = Duration::from_secs(7 * 24 * 3600);
/// How often EVE is asked what ship those with a client fly.
const ROUND: Duration = Duration::from_secs(60);

pub struct Crew {
    store: Entity<Store>,
    logins: Entity<Logins>,
    /// What my characters fly.
    ships: Ships,
    /// Asks about it now and then, while something needs it.
    round: Option<Task<()>>,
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
                logins: logins.clone(),
                ships: Ships::default(),
                round: None,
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

    /// Whose portrait it is, if that's known.
    pub fn id_of(&self, who: &str) -> Option<u64> {
        self.ids.get(who).copied()
    }

    // ---- what they need ---------------------------------------------------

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
            self.ships.told(pilot, answer, now());
        }
        cx.notify();
    }

    /// While something needs it, know what those with a client fly, before one
    /// is held.
    fn keep_asking(&mut self, cx: &mut Context<Self>) {
        let wanted = self.store.read(cx).config().alerts.tackled.on;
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
