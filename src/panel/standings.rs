//! Who is with my characters, for the screens: `crate::standings`, kept on
//! the UI thread for as long as the app runs, and asking EVE for it. The
//! asking is done on other threads; screens observe the entity.
//!
//! Nothing is asked before there's somebody to tell apart: an intel channel
//! to read, an alert for kills, a pilot spoken of or a list of them scanned.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;
use std::time::Duration;

use futures::channel::oneshot;
use gpui::{prelude::*, App, Context, Entity, Subscription};

use super::intel::{Intel, News};
use super::logins::Logins;
use super::store::Store;
use crate::alerts::rules::{Rule, When};
use crate::eve_api::Api;
use crate::eve_login::{Known, Problem, Use};
use crate::eve_settings::accounts::Accounts;
use crate::intel::positions::now;
use crate::intel::read::Kind;
use crate::standings::{self, load};

/// How often it's looked whether there's something to ask. A timer that ends
/// then would be late after the computer slept.
const TICK: Duration = Duration::from_secs(10);
/// After EVE didn't answer, in seconds.
const RETRY: i64 = 60;
const HOUR: i64 = 3600;
/// How often contacts are asked for. ESI has new ones every 5 minutes.
const CONTACTS: i64 = 15 * 60;
/// How often it's asked again who the pilots spoken of fly for: all those
/// who are due at once, not one by one.
const AGAIN: i64 = 10 * 60;

/// Something asked now and then, and at once when the question changes.
struct Job<Q> {
    asked: Option<Q>,
    running: bool,
    /// When to ask again, in Unix time.
    next: i64,
}

impl<Q> Default for Job<Q> {
    fn default() -> Self {
        Job {
            asked: None,
            running: false,
            next: 0,
        }
    }
}

impl<Q: PartialEq> Job<Q> {
    /// Whether to ask this now.
    fn begin(&mut self, question: &Q, now: i64) -> bool
    where
        Q: Clone,
    {
        let due = self.asked.as_ref() != Some(question) || now >= self.next;
        if self.running || !due {
            return false;
        }
        self.running = true;
        self.asked = Some(question.clone());
        true
    }

    fn end(&mut self, answered: bool, every: i64, now: i64) {
        self.running = false;
        self.next = now + if answered { every } else { RETRY };
    }
}

/// Which characters are mine.
#[derive(Clone, PartialEq)]
struct Names {
    names: BTreeSet<String>,
    logged_in: Vec<u64>,
    main: Option<String>,
}

/// Whose contacts there are to ask for: those logged in, and who they and
/// the others fly for.
type Whose = (Vec<u64>, Vec<(u64, u64, Option<u64>)>);

pub struct Standings {
    known: Rc<standings::Standings>,
    store: Entity<Store>,
    intel: Entity<Intel>,
    logins: Entity<Logins>,
    mine: Job<Names>,
    /// The main character, as it was last found.
    main: Option<load::Main>,
    contacts: Job<Whose>,
    /// When they were last all read, in Unix time.
    read: Option<i64>,
    /// EVE didn't answer for all of them, the last time.
    incomplete: bool,
    /// Pilots being asked about.
    asking: HashSet<u64>,
    /// When to ask about those EVE didn't answer for, and about all.
    retry: i64,
    again: i64,
    /// When the keyring was last looked in, in Unix time.
    looked: Option<i64>,
    /// Somebody shows pilots whom nobody spoke of.
    needed: bool,
    _subs: Vec<Subscription>,
}

impl Standings {
    pub fn start(
        store: &Entity<Store>,
        intel: &Entity<Intel>,
        logins: &Entity<Logins>,
        cx: &mut App,
    ) -> Entity<Standings> {
        cx.new(|cx| {
            cx.spawn(async move |this, cx| loop {
                if this.update(cx, |s: &mut Self, cx| s.tick(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            })
            .detach();
            Standings {
                known: Rc::default(),
                store: store.clone(),
                intel: intel.clone(),
                logins: logins.clone(),
                mine: Job::default(),
                main: None,
                contacts: Job::default(),
                read: None,
                incomplete: false,
                asking: HashSet::new(),
                retry: 0,
                again: now() + AGAIN,
                looked: None,
                needed: false,
                _subs: vec![
                    cx.observe(store, |s: &mut Self, _, cx| s.ask(cx)),
                    cx.observe(intel, |s, _, cx| s.ask(cx)),
                    cx.observe(logins, |s, _, cx| s.logins_changed(cx)),
                    cx.subscribe(intel, |s, _, news: &News, cx| s.came(news, cx)),
                ],
            }
        })
    }

    /// What's known now.
    pub fn known(&self) -> Rc<standings::Standings> {
        self.known.clone()
    }

    /// When my contacts were last read, in Unix time.
    pub fn read(&self) -> Option<i64> {
        self.read
    }

    /// Whether EVE didn't answer for all my contacts, the last time.
    pub fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    /// These pilots are shown, and weren't in a report.
    pub fn want(&mut self, pilots: impl IntoIterator<Item = u64>, cx: &mut Context<Self>) {
        Rc::make_mut(&mut self.known).speak_of(pilots, now());
        self.ask_pilots(false, None, cx);
        self.ask(cx);
    }

    /// The same, told once EVE answered who those it was asked about fly
    /// for, or didn't: at once if nobody's asked about. Those already asked
    /// about aren't waited for.
    pub fn want_answered(
        &mut self,
        pilots: impl IntoIterator<Item = u64>,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<()> {
        let (answered, told) = oneshot::channel();
        Rc::make_mut(&mut self.known).speak_of(pilots, now());
        self.ask_pilots(false, Some(answered), cx);
        self.ask(cx);
        told
    }

    /// Who flies for whom is known already, and shown.
    pub fn need(&mut self, cx: &mut Context<Self>) {
        self.needed = true;
        self.ask(cx);
    }

    /// Change what's known, with whether that's news.
    fn change(
        &mut self,
        change: impl FnOnce(&mut standings::Standings) -> bool,
        cx: &mut Context<Self>,
    ) {
        if change(Rc::make_mut(&mut self.known)) {
            cx.notify();
        }
    }

    fn came(&mut self, news: &News, cx: &mut Context<Self>) {
        let tokens = news.heard.iter().flat_map(|h| &h.report.tokens);
        let pilots: Vec<u64> = tokens
            .filter_map(|t| match t.kind {
                Some(Kind::Pilot(id)) => Some(id),
                _ => None,
            })
            .collect();
        let now = now();
        // Often that was asked to make sure of their names: then a friend
        // sets no alert off, not even when first spoken of.
        let flying = Api::shared().known_affiliations(&pilots);
        self.change(
            |known| {
                known.speak_of(pilots, now);
                let mut is_news = known.learn(flying, now);
                // zKillboard says who they fly for.
                for kill in &news.kills {
                    let all = kill.attackers.iter().chain(&kill.victim);
                    is_news |= known.learn(all.filter_map(|p| p.who()), kill.time);
                }
                is_news
            },
            cx,
        );
        self.ask_pilots(false, None, cx);
        self.ask(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = now();
        if now >= self.again {
            self.again = now + AGAIN;
            Rc::make_mut(&mut self.known).forget_old(now);
            self.ask_pilots(true, None, cx);
        } else if now >= self.retry {
            self.ask_pilots(false, None, cx);
        }
        self.look_again(now, cx);
        self.ask(cx);
    }

    /// The keyring may be unlocked, or there, only a while after Dopamisk.
    fn look_again(&mut self, now: i64, cx: &mut Context<Self>) {
        let every = match &self.logins.read(cx).known {
            Known::Trouble(Problem::Locked) => RETRY,
            Known::Trouble(_) => AGAIN,
            _ => return,
        };
        if self.looked.is_some_and(|at| now - at >= every) {
            self.looked = Some(now);
            self.logins.update(cx, |l, cx| l.look(cx));
        }
    }

    /// Ask who pilots fly for: those not known, or also those who may fly
    /// for another by now.
    fn ask_pilots(
        &mut self,
        also_old: bool,
        answered: Option<oneshot::Sender<()>>,
        cx: &mut Context<Self>,
    ) {
        let mut pilots = self.known.unknown(now(), also_old);
        pilots.retain(|id| !self.asking.contains(id));
        if pilots.is_empty() {
            return;
        }
        self.asking.extend(&pilots);
        let asked = cx.background_spawn(async move {
            let who = Api::shared().affiliations(&pilots);
            (pilots, who)
        });
        cx.spawn(async move |this, cx| {
            let (pilots, who) = asked.await;
            let _ = this.update(cx, |s, cx| {
                let now = now();
                for id in &pilots {
                    s.asking.remove(id);
                }
                if who.len() < pilots.len() {
                    s.retry = now + RETRY;
                }
                s.change(|known| known.learn(who.into_values(), now), cx);
            });
            if let Some(answered) = answered {
                let _ = answered.send(());
            }
        })
        .detach();
    }

    /// Ask about my characters, and for their contacts, if it's time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let config = self.store.read(cx).config();
        // Those by my own side set off no alert.
        let kills = |r: &Rule| matches!(&r.when, When::Intel(i) if i.kills);
        let kills = config.intel.kills && config.alerts.active().any(kills);
        let used = self.needed || self.known.is_used();
        if config.intel.channels.is_empty() && !kills && !used {
            return;
        }
        if self.looked.is_none() {
            self.looked = Some(now());
            self.logins.update(cx, |l, cx| l.look(cx));
        }
        self.ask_mine(cx);
        self.ask_contacts(cx);
    }

    /// Those logged in, and those of them who allowed their contacts. None
    /// before the keyring was looked in: one that doesn't say has nobody.
    fn logged_in(&self, cx: &App) -> Option<(Vec<u64>, Vec<u64>)> {
        let logins = match &self.logins.read(cx).known {
            Known::Read(logins) => &logins[..],
            Known::Trouble(_) => &[],
            Known::Unread => return None,
        };
        let able = logins.iter().filter(|l| l.allows(Use::Contacts));
        Some((
            logins.iter().map(|l| l.id).collect(),
            able.map(|l| l.id).collect(),
        ))
    }

    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let before = self.known.contacts().len();
        self.drop_logged_out(cx);
        if self.known.contacts().len() < before {
            // Who logs in again has them read again, not only when it's time.
            self.contacts.asked = None;
            if self.known.contacts().is_empty() {
                (self.read, self.incomplete) = (None, false);
            }
        }
        self.ask(cx);
    }

    /// The contacts of who logged out go at once.
    fn drop_logged_out(&mut self, cx: &mut Context<Self>) {
        let Some((_, able)) = self.logged_in(cx) else {
            return;
        };
        let kept = load::keep_only(self.known.contacts(), self.known.mine(), &able);
        if kept.len() < self.known.contacts().len() {
            self.change(|known| known.set_contacts(kept), cx);
        }
    }

    fn ask_mine(&mut self, cx: &mut Context<Self>) {
        let config = self.store.read(cx).config();
        let mut names: BTreeSet<String> = config.characters.iter().cloned().collect();
        names.extend(config.main_character.clone());
        let positions = &self.intel.read(cx).positions;
        names.extend(positions.iter().map(|(name, _)| name.clone()));
        let question = Names {
            names,
            logged_in: self.logged_in(cx).map(|(all, _)| all).unwrap_or_default(),
            main: config.main_character.clone(),
        };
        if !self.mine.begin(&question, now()) {
            return;
        }
        let accounts = self.store.read(cx).accounts_path();
        let main = question.main.clone().unwrap_or_default();
        let asked = cx.background_spawn(async move {
            let mut names = question.names;
            let accounts = Accounts::load_from(&accounts).unwrap_or_default();
            names.extend(accounts.list.into_iter().flat_map(|a| a.characters));
            let names: Vec<String> = names.into_iter().collect();
            load::mine(&names, &question.logged_in, question.main.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let mine = asked.await;
            let _ = this.update(cx, |s, cx| {
                s.mine.end(mine.complete, HOUR, now());
                let mine = mine.or_last(s.known.mine(), s.main.as_ref(), &main);
                s.main = mine.main.map(|id| (main, id));
                s.change(|known| known.set_mine(mine.all, mine.main), cx);
                // It may be another question by now.
                s.ask(cx);
            });
        })
        .detach();
    }

    fn ask_contacts(&mut self, cx: &mut Context<Self>) {
        let Some((_, able)) = self.logged_in(cx) else {
            return;
        };
        let mine = self.known.mine().to_vec();
        if able.is_empty() || mine.is_empty() {
            return;
        }
        let who = mine.iter().map(|m| (m.pilot, m.corporation, m.alliance));
        let question = (able.clone(), who.collect());
        if !self.contacts.begin(&question, now()) {
            return;
        }
        let before = self.known.contacts().clone();
        let asked =
            cx.background_spawn(async move { load::contacts(&load::Esi, &mine, &able, &before) });
        cx.spawn(async move |this, cx| {
            let (contacts, complete) = asked.await;
            let _ = this.update(cx, |s, cx| {
                s.contacts.end(complete, CONTACTS, now());
                s.incomplete = !complete;
                if complete {
                    s.read = Some(now());
                }
                cx.notify();
                s.change(|known| known.set_contacts(contacts), cx);
                // Somebody may have logged out meanwhile.
                s.drop_logged_out(cx);
                s.ask(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_now_and_then_and_when_the_question_changes() {
        let mut job = Job::default();
        assert!(job.begin(&1, 100));
        assert!(!job.begin(&1, 100) && !job.begin(&2, 100), "one at a time");
        job.end(true, HOUR, 101);
        assert!(!job.begin(&1, 200));
        assert!(job.begin(&2, 200));
        job.end(false, HOUR, 201);
        assert!(!job.begin(&2, 202));
        assert!(job.begin(&2, 201 + RETRY));
        job.end(true, HOUR, 300);
        assert!(job.begin(&2, 300 + HOUR));
    }
}
