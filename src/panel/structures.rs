//! The structures of the systems whose menu or card was opened, for the
//! map: what's kept on disk is there at once, and EVE is asked behind it
//! when that's old. Screens observe the entity.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{prelude::*, App, Context, Entity};

use super::logins::Logins;
use crate::eve_data;
use crate::eve_login::Known;
use crate::intel::positions::now;
use crate::structures::kept::{Disk, Kept};
use crate::structures::{self, Esi, Structure};

struct Found {
    kept: Kept,
    /// Of it, what those logged in may see.
    there: Rc<Vec<Structure>>,
}

pub struct Structures {
    found: HashMap<usize, Found>,
    asking: HashSet<usize>,
    logins: Entity<Logins>,
    /// Who it's of.
    logged: Known,
    /// One that was looked for before it was known who's logged in.
    waits: Option<usize>,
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
                waits: None,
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

    /// Someone logged out may be the only one who saw some: what's kept of
    /// them goes at once.
    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let logged = self.logins.read(cx).known.clone();
        if logged == self.logged {
            return;
        }
        self.logged = logged;
        self.found.clear();
        self.asking.clear();
        if let Known::Read(logins) = &self.logged {
            let ids: Vec<u64> = logins.iter().map(|l| l.id).collect();
            cx.background_spawn(async move { Disk::shared().keep_only(&ids) })
                .detach();
            if let Some(system) = self.waits.take() {
                self.look(system, cx);
            }
        }
        cx.notify();
    }

    fn learn(&mut self, system: usize, kept: Kept, able: &[u64]) {
        let there = Rc::new(kept.there(able, system));
        self.found.insert(system, Found { kept, there });
    }

    /// A system's menu or card opens: read what's kept, and ask EVE unless
    /// it said lately.
    pub fn look(&mut self, system: usize, cx: &mut Context<Self>) {
        if self.logged == Known::Unread {
            self.waits = Some(system);
        }
        let able = structures::able(self.logged.logins());
        if self.asking.contains(&system) || able.is_empty() {
            return;
        }
        if !self.found.contains_key(&system) {
            // A few KB: the menu that opens has it at once.
            let id = eve_data::universe().systems[system].id;
            if let Some(kept) = Disk::shared().read(id, &able) {
                self.learn(system, kept, &able);
            }
        }
        let before = self.found.get(&system).map(|f| f.kept.clone());
        let before = before.unwrap_or_default();
        if before.is_good(&able, now()) {
            return;
        }
        self.asking.insert(system);
        let logged = self.logged.clone();
        let found = cx.background_spawn(async move {
            let kept = structures::refresh(&Esi, &Disk::shared(), &able, system, &before);
            (kept, able)
        });
        cx.spawn(async move |this, cx| {
            let (kept, able) = found.await;
            let _ = this.update(cx, |s, cx| {
                // EVE may have told that a login was taken back.
                s.logins.update(cx, |logins, cx| logins.sync(cx));
                // Else it's of those who were logged in before.
                if s.logged != logged {
                    return;
                }
                s.asking.remove(&system);
                s.learn(system, kept, &able);
                cx.notify();
            });
        })
        .detach();
    }
}
