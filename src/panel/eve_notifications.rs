//! What EVE notifies my characters of, for the alerts and the Feed:
//! `crate::eve_notifications`, kept on the UI thread for as long as the app
//! runs. The asking is done on other threads. Those who show them observe
//! the entity, and what's new is an [`Event`].
//!
//! EVE is asked only while somebody wants to know: an alert that's on, the
//! Feed, or the form where one is made. Not more often than it has new ones.
//! A character whose login doesn't allow it isn't asked for.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, EventEmitter, Subscription};

use super::logins::Logins;
use super::store::Store;
use crate::alerts::rules::{Rule, When};
use crate::config::{Config, FeedIntel, IntelKind, IntelWindow, Near};
use crate::eve_login::{Known, Login, Problem, Use};
use crate::eve_notifications::book::{Book, News};
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::load::{self, Who};
use crate::eve_notifications::message::Message;
use crate::intel::positions::now;
use crate::waypoint::listed;

/// How often it's looked whether there's something to ask. A timer that ends
/// then would be late after the computer slept.
const TICK: Duration = Duration::from_secs(10);
/// How often EVE is asked, in seconds: ESI keeps an answer for 10 minutes.
const EVERY: i64 = 605;
/// After it didn't answer for somebody.
const RETRY: i64 = 300;
/// How often the keyring is looked in again when it can't be read.
const LOOK: i64 = 60;
/// So many times in a row without any answer is an hour.
const SILENT: u32 = 12;
/// A question that's answered before that doesn't show: it would only
/// flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);

pub enum Event {
    /// These are for the Feed, and some of them for the alerts. The oldest
    /// first.
    Came(Rc<Vec<News>>),
    /// These characters logged out: what only they were told goes.
    LoggedOut(Rc<HashSet<u64>>),
    /// EVE hasn't answered for an hour, and an alert waits for it.
    Silent,
}

pub struct EveNotifications {
    store: Entity<Store>,
    logins: Entity<Logins>,
    book: Book,
    /// The process of one feature leaves the alerts to the panel's.
    has_alerts: bool,
    /// The form for an alert shows them.
    shown: bool,
    /// Somebody wanted them, the last time it was looked.
    wanted: bool,
    asking: bool,
    /// It's been asking for long enough to show it.
    pub busy_shown: bool,
    /// Who was last asked about.
    asked: Vec<Who>,
    /// One of them logged out before EVE answered: the names in the answer
    /// may be of their structures.
    forget: bool,
    /// When to ask again, in Unix time.
    next: i64,
    /// Nobody was answered for, the last so many times.
    silent: u32,
    /// When the keyring was last looked in, in Unix time.
    looked: Option<i64>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Event> for EveNotifications {}

impl EveNotifications {
    pub fn start(
        store: &Entity<Store>,
        logins: &Entity<Logins>,
        has_alerts: bool,
        cx: &mut App,
    ) -> Entity<EveNotifications> {
        cx.new(|cx| {
            cx.spawn(async move |this, cx| loop {
                // Those who are told are there by then.
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |s: &mut Self, cx| s.ask(cx)).is_err() {
                    break;
                }
            })
            .detach();
            EveNotifications {
                store: store.clone(),
                logins: logins.clone(),
                book: Book::default(),
                has_alerts,
                shown: false,
                wanted: false,
                asking: false,
                busy_shown: false,
                asked: Vec::new(),
                forget: false,
                next: 0,
                silent: 0,
                looked: None,
                _subs: vec![
                    cx.observe(store, |s: &mut Self, _, cx| s.ask(cx)),
                    cx.observe(logins, |s, _, cx| s.logins_changed(cx)),
                ],
            }
        })
    }

    /// The last ones of these groups, or else the last of any, and whether
    /// they're of these.
    pub fn latest(&self, of: &[Group]) -> (Vec<Rc<Message>>, bool) {
        self.book.latest(of)
    }

    /// Whether EVE has told anything yet, also that there's nothing.
    pub fn has_answers(&self) -> bool {
        self.book.has_answers()
    }

    /// EVE didn't answer, the last time.
    pub fn is_silent(&self) -> bool {
        self.silent > 0
    }

    /// A form that shows them is open, or it isn't any more.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.ask(cx);
        }
    }

    /// Ask EVE, if somebody wants to know and it's time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let config = self.store.read(cx).config();
        let wanted = self.shown || is_wanted(config, self.has_alerts);
        if !wanted {
            if std::mem::take(&mut self.wanted) {
                // What comes after this isn't news either.
                self.book.pause();
                (self.next, self.silent) = (0, 0);
            }
            return;
        }
        self.wanted = true;
        let now = now();
        self.look(now, cx);
        let who = able(&self.logins.read(cx).known);
        let new = who.iter().any(|w| !self.asked.contains(w));
        if self.asking || who.is_empty() || (now < self.next && !new) {
            return;
        }
        self.asking = true;
        self.asked.clone_from(&who);
        let before = self.book.before();
        let asked = cx.background_spawn(async move { load::ask(&load::Esi, &who, before, now) });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |s, cx| s.take(answer, cx));
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |s, cx| {
                if s.asking {
                    s.busy_shown = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn take(&mut self, answer: load::Answer, cx: &mut Context<Self>) {
        let now = now();
        (self.asking, self.busy_shown) = (false, false);
        let failed = answer.problems.values().any(|p| *p == Problem::NoAnswer);
        self.next = now + if failed { RETRY } else { EVERY };
        self.silent = match failed && answer.answered.is_empty() {
            true => self.silent + 1,
            false => 0,
        };
        let refused = answer.problems.values().any(|p| *p != Problem::NoAnswer);
        let news = self.book.take(answer, now);
        if std::mem::take(&mut self.forget) {
            self.book.forget_names();
        }
        // Somebody may have logged out meanwhile: before it's told.
        let gone = self.drop_logged_out(cx);
        let here = |n: &News| n.message.to.iter().any(|(id, _)| !gone.contains(id));
        let news: Vec<News> = news.into_iter().filter(here).collect();
        if !news.is_empty() {
            cx.emit(Event::Came(Rc::new(news)));
        }
        if !gone.is_empty() {
            cx.emit(Event::LoggedOut(Rc::new(gone)));
        }
        let config = self.store.read(cx).config();
        if self.silent == SILENT && self.has_alerts && has_alert(config) {
            cx.emit(Event::Silent);
        }
        if refused {
            // EVE may not accept a login any more.
            self.logins.update(cx, |l, cx| l.sync(cx));
        }
        cx.notify();
        // Somebody may have logged in meanwhile.
        self.ask(cx);
    }

    /// The keyring may be unlocked, or there, only a while after Dopamisk.
    fn look(&mut self, now: i64, cx: &mut Context<Self>) {
        let again = match &self.logins.read(cx).known {
            Known::Unread => self.looked.is_none(),
            Known::Trouble(_) => self.looked.is_none_or(|at| now - at >= LOOK),
            Known::Read(_) => false,
        };
        if again {
            self.looked = Some(now);
            self.logins.update(cx, |l, cx| l.look(cx));
        }
    }

    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let gone = self.drop_logged_out(cx);
        if !gone.is_empty() {
            cx.emit(Event::LoggedOut(Rc::new(gone)));
            cx.notify();
        }
        self.ask(cx);
    }

    /// What was told to who logged out goes at once. Returns who they were.
    fn drop_logged_out(&mut self, cx: &App) -> HashSet<u64> {
        let known = &self.logins.read(cx).known;
        // A keyring that's locked again doesn't log anybody out.
        let Known::Read(_) = known else {
            return HashSet::new();
        };
        let left: HashSet<u64> = able(known).into_iter().map(|w| w.id).collect();
        let before = self.asked.len();
        self.asked.retain(|w| left.contains(&w.id));
        if self.asked.len() < before {
            self.book.forget_names();
            self.forget |= self.asking;
        }
        self.book.keep_only(&left)
    }
}

fn has_alert(config: &Config) -> bool {
    let eve = |r: &Rule| matches!(&r.when, When::Eve(_)) && r.when.problem().is_none();
    config.alerts.active().any(eve)
}

/// Whether an alert or the Feed wants them.
fn is_wanted(config: &Config, has_alerts: bool) -> bool {
    let in_a_window = |w: &IntelWindow| {
        w.near != Near::Alerts && !w.left_out.contains(&IntelKind::EveNotifications)
    };
    let listed = (config.feed.show_eve && config.feed.intel != FeedIntel::Alerts)
        || config.intel.windows.iter().any(in_a_window);
    listed || (has_alerts && has_alert(config))
}

/// Those whose login allows it.
fn able(known: &Known) -> Vec<Who> {
    let logins = match known {
        Known::Read(logins) => &logins[..],
        _ => &[],
    };
    let able = logins.iter().filter(|l| l.allows(Use::Notifications));
    let who = able.map(|l| Who {
        id: l.id,
        name: l.name.clone(),
        structures: l.allows(Use::Structures),
    });
    who.collect()
}

/// What keeps EVE's notifications from being read.
#[derive(Debug, Clone, PartialEq)]
pub enum Lacks {
    /// The keyring doesn't say who's logged in.
    Keyring(Problem),
    /// No character is logged in.
    Login,
    /// Those logged in did so before there was this to allow.
    Leave,
    /// The same for some: the others' are read.
    LeaveOf(Vec<String>),
}

impl Lacks {
    pub fn of(known: &Known) -> Option<Lacks> {
        let logins = match known {
            Known::Unread => return None,
            Known::Trouble(problem) => return Some(Lacks::Keyring(problem.clone())),
            Known::Read(logins) if logins.is_empty() => return Some(Lacks::Login),
            Known::Read(logins) => logins,
        };
        let without = |l: &&Login| !l.allows(Use::Notifications);
        let names: Vec<String> = logins
            .iter()
            .filter(without)
            .map(|l| l.name.clone())
            .collect();
        match names.len() {
            0 => None,
            n if n == logins.len() => Some(Lacks::Leave),
            _ => Some(Lacks::LeaveOf(names)),
        }
    }

    /// Nothing can be read: an alert for it can't go off.
    pub fn is_all(&self) -> bool {
        !matches!(self, Lacks::LeaveOf(_))
    }

    /// The link to where it's put right.
    pub fn link(&self) -> &'static str {
        match self {
            Lacks::Keyring(Problem::Locked) => "Unlock on Characters",
            Lacks::Keyring(_) => "Open Characters",
            _ => "Log In on Characters",
        }
    }

    /// Where there's a button, or a link, to help.
    pub fn says(&self) -> String {
        match self {
            Lacks::Keyring(problem) => {
                format!("{problem} Without it, EVE's notifications can't be read.")
            }
            Lacks::Login => "No character is logged in with EVE, so this can't go off.".into(),
            Lacks::Leave => "EVE's notifications can't be read: log in again.".into(),
            Lacks::LeaveOf(names) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let names = listed(&names);
                format!("EVE's notifications can't be read for {names}: log in again.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{BuiltIn, Eve};

    #[test]
    fn asks_only_for_who_wants_to_know() {
        let mut config = Config::build_default(1920, 1080);
        config.feed.show_eve = false;
        assert!(is_wanted(&config, true), "the Intel window lists them");
        config.intel.windows[0].left_out = vec![IntelKind::EveNotifications];
        assert!(!is_wanted(&config, true));
        config.feed.show_eve = true;
        assert!(is_wanted(&config, true), "the dock lists them");
        config.feed.show_eve = false;
        assert!(!is_wanted(&config, true));
        let of = vec![Group::Attacked];
        let rule = Rule::new(When::Eve(Eve { of }), BuiltIn::Bell);
        config.alerts.rules.push(rule);
        assert!(is_wanted(&config, true));
        assert!(!is_wanted(&config, false), "another process has the alerts");
        config.alerts.rules[0].enabled = false;
        assert!(!is_wanted(&config, true));
        config.feed.show_eve = true;
        config.feed.intel = FeedIntel::Alerts;
        assert!(!is_wanted(&config, true));
    }

    #[test]
    fn says_what_keeps_them_from_being_read() {
        let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
        let old = Login::made_up(2, "Ryn Solace", &[Use::Docked]);
        let of = |logins: &[&Login]| {
            let logins = logins.iter().map(|l| (*l).clone()).collect();
            Lacks::of(&Known::Read(logins))
        };
        assert_eq!(Lacks::of(&Known::Unread), None);
        assert_eq!(of(&[&ana]), None);
        assert_eq!(of(&[]), Some(Lacks::Login));
        assert_eq!(of(&[&old]), Some(Lacks::Leave));
        let some = of(&[&ana, &old]).unwrap();
        assert!(!some.is_all());
        assert_eq!(
            some.says(),
            "EVE's notifications can't be read for Ryn Solace: log in again."
        );
        let locked = Lacks::of(&Known::Trouble(Problem::Locked)).unwrap();
        assert!(locked.is_all() && locked.says().starts_with("The keyring is locked."));
        let who = able(&Known::Read(vec![ana, old]));
        let names: Vec<&str> = who.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Ana Prime"]);
    }
}
