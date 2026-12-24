//! The structures of the systems whose menu or card was opened, for the
//! map: EVE is asked for a system's when it opens, not before. Screens
//! observe the entity.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity};

use super::logins::Logins;
use crate::eve_login::{Known, Use};
use crate::structures::{self, Esi, Structure};

/// How long EVE's search is good for, and how soon it's asked again if it
/// didn't answer it all.
const GOOD: Duration = Duration::from_secs(3600);
const AGAIN: Duration = Duration::from_secs(60);

struct Found {
    there: Rc<Vec<Structure>>,
    until: Instant,
}

pub struct Structures {
    found: HashMap<usize, Found>,
    asking: HashSet<usize>,
    logins: Entity<Logins>,
    /// Who it's of.
    logged: Known,
}

impl Structures {
    pub fn new(logins: &Entity<Logins>, cx: &mut App) -> Entity<Structures> {
        cx.new(|cx| {
            cx.observe(logins, |this: &mut Structures, _, cx| {
                this.logins_changed(cx)
            })
            .detach();
            Structures {
                found: HashMap::new(),
                asking: HashSet::new(),
                logins: logins.clone(),
                logged: Known::Unread,
            }
        })
    }

    /// What was found in a system, if it was looked for.
    pub fn of(&self, system: usize) -> Rc<Vec<Structure>> {
        let found = self.found.get(&system).map(|f| f.there.clone());
        found.unwrap_or_default()
    }

    /// Whether EVE is still to answer for a system.
    pub fn is_asked(&self, system: usize) -> bool {
        self.asking.contains(&system)
    }

    /// Someone logged out may be the only one who saw some.
    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let logged = self.logins.read(cx).known.clone();
        if logged != self.logged {
            self.logged = logged;
            self.found.clear();
            self.asking.clear();
            cx.notify();
        }
    }

    /// A system's menu or card opens: ask EVE, unless it said lately.
    pub fn look(&mut self, system: usize, cx: &mut Context<Self>) {
        let good = |f: &Found| Instant::now() < f.until;
        if self.asking.contains(&system) || self.found.get(&system).is_some_and(good) {
            return;
        }
        let logins = self.logged.logins().to_vec();
        if !logins.iter().any(|l| l.allows(Use::Search)) {
            return;
        }
        self.asking.insert(system);
        let logged = self.logged.clone();
        let found = cx.background_spawn(async move { structures::find(&Esi, &logins, system) });
        cx.spawn(async move |this, cx| {
            let (there, all) = found.await;
            let _ = this.update(cx, |s, cx| {
                // EVE may have told that a login was taken back.
                s.logins.update(cx, |logins, cx| logins.sync(cx));
                // Else it's of those who were logged in before.
                if s.logged != logged {
                    return;
                }
                s.asking.remove(&system);
                let until = Instant::now() + if all { GOOD } else { AGAIN };
                // Some of it is no better than what was found before.
                let before = s.of(system);
                let there = match all || before.is_empty() {
                    true => Rc::new(there),
                    false => before,
                };
                s.found.insert(system, Found { there, until });
                cx.notify();
            });
        })
        .detach();
    }
}
