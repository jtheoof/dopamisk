//! The places of my characters, for the screens: what's kept on disk of
//! their assets and clones, read while a map shows it, and asked of EVE if
//! its icons are on. Screens observe the entity.

use std::rc::Rc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, Task};

use super::lineup::Lineup;
use super::logins::Logins;
use crate::assets::load::{self, Disk, Esi};
use crate::assets::tree::Tree;
use crate::clones;
use crate::eve_login::{Known as Logged, Login, Use};
use crate::intel::positions::now;
use crate::places::Places as Known;

/// How often it's looked whether EVE has something new. It says itself how
/// long an answer is good for: an hour for assets.
const TICK: Duration = Duration::from_secs(60);
/// Seconds before EVE is asked again, also for what it didn't answer.
const AGAIN: i64 = 300;

/// What to keep up to date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    pub assets: bool,
    pub clones: bool,
}

pub struct Places {
    pub known: Rc<Known>,
    logins: Entity<Logins>,
    lineup: Entity<Lineup>,
    /// Who there was when last looked.
    logged: Logged,
    /// None while no map is shown.
    wanted: Option<Wanted>,
    reading: bool,
    /// Something changed meanwhile.
    again: bool,
    /// Nothing is asked before then, in Unix time.
    next: i64,
    /// What was asked for last.
    asked: Wanted,
    ticking: Option<Task<()>>,
}

impl Places {
    pub fn new(logins: &Entity<Logins>, lineup: &Entity<Lineup>, cx: &mut App) -> Entity<Places> {
        cx.new(|cx| {
            cx.observe(logins, |this: &mut Places, _, cx| this.logins_changed(cx))
                .detach();
            cx.observe(lineup, |this: &mut Places, _, cx| {
                this.learn((*this.known).clone(), cx)
            })
            .detach();
            Places {
                known: Rc::default(),
                logins: logins.clone(),
                lineup: lineup.clone(),
                logged: Logged::Unread,
                wanted: None,
                reading: false,
                again: false,
                next: 0,
                asked: Wanted::default(),
                ticking: None,
            }
        })
    }

    /// A map shows them, with these to keep up to date, or none does.
    pub fn show(&mut self, wanted: Option<Wanted>, cx: &mut Context<Self>) {
        if self.wanted == wanted {
            return;
        }
        self.wanted = wanted;
        let Some(new) = wanted else {
            self.ticking = None;
            return;
        };
        // Switched on since: it doesn't wait for the others' turn.
        if (new.assets && !self.asked.assets) || (new.clones && !self.asked.clones) {
            self.next = 0;
        }
        self.check(cx);
        self.ticking = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |s, cx| s.check(cx)).is_err() {
                break;
            }
        }));
    }

    /// Someone logged in, or out: what's kept of them goes at once, with no
    /// map open as well.
    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let logged = self.logins.read(cx).known.clone();
        if logged.same_as(&self.logged) {
            // Maybe in another order.
            self.logged = logged;
            return;
        }
        let before = std::mem::replace(&mut self.logged, logged);
        self.next = 0;
        let stays = |l: &Login| self.logged.logins().iter().any(|now| now.id == l.id);
        let read = matches!(self.logged, Logged::Read(_));
        // What's shown of them goes now: EVE may be long to answer for others.
        if read && !(matches!(before, Logged::Read(_)) && before.logins().iter().all(stays)) {
            self.learn(Known::default(), cx);
        }
        if let Logged::Read(logins) = &self.logged {
            let ids: Vec<u64> = logins.iter().map(|l| l.id).collect();
            cx.background_spawn(async move { clones::Disk::shared().keep_only(&ids) })
                .detach();
        }
        if self.wanted.is_some() {
            self.check(cx);
        }
    }

    /// Read what's kept, after asking EVE for what may be new.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.again = true;
            return;
        }
        self.reading = true;
        let logins = match &self.logged {
            Logged::Read(logins) => Some(logins.clone()),
            _ => None,
        };
        // At once what's known, then what's new.
        let asked = self.wanted.filter(|_| now() >= self.next);
        let asked = asked.zip(logins.clone());
        if let Some((wanted, _)) = &asked {
            self.asked = *wanted;
        }
        let first = cx.background_spawn({
            let logins = logins.clone();
            async move { read(logins.as_deref()) }
        });
        cx.spawn(async move |this, cx| {
            let known = first.await;
            // If someone logged out meanwhile, it's of them too.
            let learnt = this.update(cx, |s, cx| {
                if !s.again {
                    s.learn(known, cx);
                }
            });
            if learnt.is_err() {
                return;
            }
            if let Some((wanted, logins)) = asked {
                let asking = cx.background_spawn(async move {
                    ask(wanted, &logins);
                    read(Some(&logins))
                });
                let known = asking.await;
                let _ = this.update(cx, |s, cx| {
                    // Else it's of those who were logged in before.
                    if !s.again {
                        s.next = now() + AGAIN;
                        s.learn(known, cx);
                    }
                    // EVE, or the keyring, may have said that one is gone.
                    s.logins.update(cx, |logins, cx| logins.sync(cx));
                });
            }
            let _ = this.update(cx, |s, cx| {
                s.reading = false;
                if std::mem::take(&mut s.again) {
                    s.check(cx);
                }
            });
        })
        .detach();
    }

    fn learn(&mut self, mut known: Known, cx: &mut Context<Self>) {
        let order = &self.lineup.read(cx).order;
        known.arrange(|names| order.sort(names, |n| n));
        if *self.known != known {
            self.known = Rc::new(known);
            cx.notify();
        }
    }
}

/// Of those logged in, or everyone it's kept of while the keyring doesn't
/// say.
fn read(logins: Option<&[Login]>) -> Known {
    let there = |id: u64| logins.is_none_or(|all| all.iter().any(|l| l.id == id));
    let disk = Disk::shared();
    let mut assets = disk.kept();
    assets.holdings.retain(|h| there(h.id));
    let mut clones = clones::Disk::shared().kept();
    clones.retain(|c| there(c.id));
    Known::new(&Tree::of(&assets), &disk.choices().hidden, &clones)
}

/// What's still good of EVE's answers isn't asked for again.
fn ask(wanted: Wanted, logins: &[Login]) {
    let who = |l: &Login| (l.id, l.name.clone());
    if wanted.assets && logins.iter().any(|l| l.allows(Use::Assets)) {
        let everyone: Vec<_> = logins.iter().map(who).collect();
        let disk = Disk::shared();
        load::refresh(&Esi, &disk, disk.kept(), &everyone, |_| {});
    }
    if wanted.clones {
        let able = logins.iter().filter(|l| l.allows(Use::Clones));
        let able: Vec<_> = able.map(who).collect();
        clones::refresh(&clones::Esi, &clones::Disk::shared(), &able);
    }
}
