//! The structures of the systems whose menu or card was opened, for the
//! map: what's kept on disk is there at once, and EVE is asked behind it
//! when that's old. The same for the Ansiblexes everywhere, while the map
//! shows them. Screens observe the entity.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{prelude::*, App, Context, Entity};

use super::logins::Logins;
use crate::eve_login::Known;
use crate::intel::positions::now;
use crate::structures::kept::{Disk, Kept};
use crate::structures::{self, Esi, Structure, What};

struct Found {
    kept: Kept,
    /// Of it, what those logged in may see.
    there: Rc<Vec<Structure>>,
}

/// The Ansiblexes that those logged in may see.
#[derive(Default, Clone)]
pub struct Bridges {
    /// The systems (indexes) they link, each pair once.
    pub links: Rc<Vec<(usize, usize)>>,
    /// When EVE told all of them, in Unix time, if it did the last time.
    pub read: Option<i64>,
}

pub struct Structures {
    found: HashMap<usize, Found>,
    bridges: Bridges,
    /// All that's known of them.
    kept_bridges: Option<Kept>,
    asking: HashSet<What>,
    logins: Entity<Logins>,
    /// Who it's of.
    logged: Known,
    /// One that was looked for before it was known who's logged in.
    waits: HashSet<What>,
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
                bridges: Bridges::default(),
                kept_bridges: None,
                asking: HashSet::new(),
                logins: logins.clone(),
                logged: Known::Unread,
                waits: HashSet::new(),
            }
        })
    }

    /// What was found in a system, if it was looked for.
    pub fn of(&self, system: usize) -> Rc<Vec<Structure>> {
        let found = self.found.get(&system).map(|f| f.there.clone());
        found.unwrap_or_default()
    }

    pub fn bridges(&self) -> Bridges {
        self.bridges.clone()
    }

    /// Whether EVE is still to answer for a system.
    pub fn is_asked(&self, system: usize) -> bool {
        self.asking.contains(&What::System(system))
    }

    /// Someone logged out may be the only one who saw some: what's kept of
    /// them goes at once.
    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let logged = self.logins.read(cx).known.clone();
        if logged.same_as(&self.logged) {
            // Maybe in another order.
            self.logged = logged;
            return;
        }
        self.logged = logged;
        self.found.clear();
        (self.bridges, self.kept_bridges) = (Bridges::default(), None);
        self.asking.clear();
        if let Known::Read(logins) = &self.logged {
            let ids: Vec<u64> = logins.iter().map(|l| l.id).collect();
            cx.background_spawn(async move { Disk::shared().keep_only(&ids) })
                .detach();
            for what in std::mem::take(&mut self.waits) {
                self.look_for(what, cx);
            }
        }
        cx.notify();
    }

    fn learn(&mut self, what: What, kept: Kept, able: &[u64]) {
        match what {
            What::System(system) => {
                let there = Rc::new(kept.there(able, system));
                self.found.insert(system, Found { kept, there });
            }
            What::Bridges => {
                self.bridges = Bridges {
                    links: Rc::new(kept.bridges(able)),
                    read: kept.read(),
                };
                self.kept_bridges = Some(kept);
            }
        }
    }

    fn known(&self, what: What) -> Option<&Kept> {
        match what {
            What::System(system) => self.found.get(&system).map(|f| &f.kept),
            What::Bridges => self.kept_bridges.as_ref(),
        }
    }

    /// A system's menu or card opens: read what's kept, and ask EVE unless
    /// it said lately.
    pub fn look(&mut self, system: usize, cx: &mut Context<Self>) {
        self.look_for(What::System(system), cx);
    }

    /// The same for the Ansiblexes, while they're on the map.
    pub fn look_for_bridges(&mut self, cx: &mut Context<Self>) {
        self.look_for(What::Bridges, cx);
    }

    fn look_for(&mut self, what: What, cx: &mut Context<Self>) {
        if self.logged == Known::Unread {
            self.waits.insert(what);
        }
        let able = structures::able(self.logged.logins());
        if self.asking.contains(&what) || able.is_empty() {
            return;
        }
        if self.known(what).is_none() {
            // A few KB: the menu that opens has it at once.
            if let Some(kept) = Disk::shared().read(what.id(), &able) {
                self.learn(what, kept, &able);
                cx.notify();
            }
        }
        let before = self.known(what).cloned().unwrap_or_default();
        if before.is_good(&able, now()) {
            return;
        }
        self.asking.insert(what);
        let logged = self.logged.clone();
        let found = cx.background_spawn(async move {
            let kept = structures::refresh(&Esi, &Disk::shared(), &able, what, &before);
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
                s.asking.remove(&what);
                s.learn(what, kept, &able);
                cx.notify();
            });
        })
        .detach();
    }
}
