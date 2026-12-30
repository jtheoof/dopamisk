//! What EVE notifies my characters of, for the Notifications window, the
//! alerts and the Intel window:
//! `crate::eve_notifications`, kept on the UI thread for as long as the app
//! runs. Their contracts and mail are asked for as well, each at its own
//! pace, and listed with the rest. The asking is done on other threads. Those who show them observe
//! the entity, and what's new is an [`Event`].
//!
//! EVE is asked all the time, for the count of new ones on the window's icon.
//! In the process of a window that runs by itself it's only asked for what
//! that shows. Not more often than it has new ones. A character
//! whose login doesn't allow it isn't asked for.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, EventEmitter, Subscription};

use super::logins::Logins;
use super::store::Store;
use crate::alerts::rules::{Rule, When};
use crate::config::{Config, IntelKind, IntelWindow, Near};
use crate::eve_login::{Known, Login, Logins as Kept, Problem, Use};
use crate::eve_notifications::book::{self, Book, News};
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::load::{self, Who};
use crate::eve_notifications::message::Message;
use crate::eve_notifications::personal::Learned;
use crate::eve_notifications::seen::Seen;
use crate::intel::positions::now;
use crate::waypoint::listed;
use crate::{contracts, mail};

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
const SILENT_FOR: u32 = 12;
/// What's said once it didn't answer for anybody.
pub const SILENT: &str = "EVE didn't answer. Dopamisk asks again in a few minutes.";
/// A question that's answered before that doesn't show: it would only
/// flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// Contracts, or mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    Contracts,
    Mail,
}

impl Of {
    const ALL: [Of; 2] = [Of::Contracts, Of::Mail];

    fn needs(self) -> Use {
        match self {
            Of::Contracts => Use::Contracts,
            Of::Mail => Use::Mail,
        }
    }

    /// How often to ask, in seconds.
    fn every(self) -> i64 {
        match self {
            // ESI keeps an answer for 5 minutes.
            Of::Contracts => 305,
            Of::Mail => mail::EVERY.as_secs() as i64,
        }
    }

    /// Ask EVE. What the client keeps of its answers goes at once: all that
    /// matters of them is here.
    fn ask(self, who: &[Who], known: &HashSet<u64>, learned: &mut Learned) -> load::Answer {
        match self {
            Of::Contracts => {
                let answer =
                    contracts::load::ask(&contracts::load::Esi, who, known, learned, now());
                contracts::forget_answers(Kept::shared());
                answer
            }
            Of::Mail => {
                let answer = mail::load::ask(&mail::load::Esi, who, known, learned, now());
                mail::forget_answers(Kept::shared());
                answer
            }
        }
    }
}

/// What EVE told of one of them.
struct Personal {
    book: Book,
    seen: Seen,
    /// It's on another thread while EVE is asked, and this one empty.
    learned: Learned,
    asking: bool,
    asked: Vec<Who>,
    /// Somebody logged out before EVE answered.
    forget: bool,
    /// When to ask again, in Unix time.
    next: i64,
}

impl Personal {
    fn new(of: Of) -> Personal {
        let file = match of {
            Of::Contracts => "contracts-seen.json",
            Of::Mail => "mail-seen.json",
        };
        Personal {
            book: Book::default(),
            seen: Seen::read(crate::paths::log_dir().join(file)),
            learned: Learned::default(),
            asking: false,
            asked: Vec::new(),
            forget: false,
            next: 0,
        }
    }
}

pub enum Event {
    /// These are of the last day, and some of them for the alerts. The oldest
    /// first.
    Came(Rc<Vec<News>>),
    /// These characters logged out: what only they were told goes.
    LoggedOut(Rc<HashSet<u64>>),
    /// EVE hasn't answered for an hour, and an alert waits for it.
    Silent,
}

/// Where they're shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shown {
    Window,
    Form,
}

pub struct EveNotifications {
    store: Entity<Store>,
    logins: Entity<Logins>,
    book: Book,
    seen: Seen,
    contracts: Personal,
    mail: Personal,
    /// All of them, the newest first.
    all: Vec<Rc<Message>>,
    /// It counts the new ones. The process of one feature leaves that to the
    /// panel's.
    counts: bool,
    /// The Notifications window, and the form for an alert, show them.
    shown: HashSet<Shown>,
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
        counts: bool,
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
                seen: Seen::read(crate::paths::log_dir().join("notifications-seen.json")),
                contracts: Personal::new(Of::Contracts),
                mail: Personal::new(Of::Mail),
                all: Vec::new(),
                counts,
                shown: HashSet::new(),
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

    /// The last ones that are asked for, or else the last of any, and whether
    /// they were asked for.
    pub fn latest(&self, asks: impl Fn(&Message) -> bool) -> (Vec<Rc<Message>>, bool) {
        book::latest(&self.all, asks)
    }

    /// Whether EVE has told anything yet, also that there's nothing.
    pub fn has_answers(&self) -> bool {
        let mut each = [&self.contracts, &self.mail].into_iter();
        self.book.has_answers() || each.any(|p| p.book.has_answers())
    }

    /// EVE didn't answer, the last time.
    pub fn is_silent(&self) -> bool {
        self.silent > 0
    }

    /// All that EVE has told, the newest first.
    pub fn all(&self) -> &[Rc<Message>] {
        &self.all
    }

    fn sort(&mut self) {
        let books = [&self.book, &self.contracts.book, &self.mail.book];
        self.all = (books.iter().flat_map(|book| book.all()).cloned()).collect();
        self.all.sort_by_key(|m| std::cmp::Reverse(m.time));
    }

    fn personal(&mut self, of: Of) -> &mut Personal {
        match of {
            Of::Contracts => &mut self.contracts,
            Of::Mail => &mut self.mail,
        }
    }

    /// What was seen of those it's one of: each has its own.
    fn seen_of(&self, group: Group) -> &Seen {
        match group {
            Group::Contracts => &self.contracts.seen,
            Group::Mail => &self.mail.seen,
            _ => &self.seen,
        }
    }

    /// Whether the player hasn't seen it, here or in the game.
    pub fn is_new(&self, message: &Message) -> bool {
        !message.is_read && self.seen_of(message.group).is_new(message)
    }

    /// The player saw these.
    pub fn see<'a>(
        &mut self,
        messages: impl IntoIterator<Item = &'a Message>,
        cx: &mut Context<Self>,
    ) {
        let mut news = false;
        for message in messages {
            let seen = match message.group {
                Group::Contracts => &mut self.contracts.seen,
                Group::Mail => &mut self.mail.seen,
                _ => &mut self.seen,
            };
            news |= seen.see([message]);
        }
        if news {
            cx.notify();
        }
    }

    /// They're shown there, or not any more.
    pub fn show(&mut self, there: Shown, shown: bool, cx: &mut Context<Self>) {
        let changed = match shown {
            true => self.shown.insert(there),
            false => self.shown.remove(&there),
        };
        if changed {
            self.ask(cx);
        }
    }

    /// Ask EVE, if somebody wants to know and it's time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        for of in Of::ALL {
            self.ask_personal(of, cx);
        }
        let config = self.store.read(cx).config();
        if !self.counts && self.shown.is_empty() && !is_in_intel(config) {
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

    /// The same for contracts, or mail. Only the window and the form show
    /// them.
    fn ask_personal(&mut self, of: Of, cx: &mut Context<Self>) {
        if !self.counts && self.shown.is_empty() {
            let personal = self.personal(of);
            if personal.next != 0 && !personal.asking {
                personal.book.pause();
                personal.next = 0;
            }
            return;
        }
        let now = now();
        self.look(now, cx);
        let who = able_to(&self.logins.read(cx).known, of.needs());
        let personal = self.personal(of);
        let new = who.iter().any(|w| !personal.asked.contains(w));
        if personal.asking || who.is_empty() || (now < personal.next && !new) {
            return;
        }
        personal.asking = true;
        personal.asked.clone_from(&who);
        let known = personal.book.before().known;
        let mut learned = std::mem::take(&mut personal.learned);
        let asked = cx.background_spawn(async move {
            let answer = of.ask(&who, &known, &mut learned);
            (answer, learned)
        });
        cx.spawn(async move |this, cx| {
            let (answer, learned) = asked.await;
            let _ = this.update(cx, |s, cx| s.take_personal(of, answer, learned, cx));
        })
        .detach();
    }

    fn take_personal(
        &mut self,
        of: Of,
        answer: load::Answer,
        learned: Learned,
        cx: &mut Context<Self>,
    ) {
        let now = now();
        let problems = || answer.problems.values();
        let silent = problems().any(|p| *p == Problem::NoAnswer);
        let refused = problems().any(|p| *p != Problem::NoAnswer);
        let answered = answer.answered.clone();
        let personal = self.personal(of);
        personal.asking = false;
        personal.next = now
            + if silent {
                RETRY.max(of.every())
            } else {
                of.every()
            };
        if !std::mem::take(&mut personal.forget) {
            personal.learned = learned;
        }
        let news = personal.book.take(answer, now);
        for id in answered {
            personal.seen.begin(id, personal.book.all(), now);
        }
        // Somebody may have logged out meanwhile: before it's told.
        let gone = self.drop_logged_out(cx);
        self.sort();
        let here = |n: &News| n.message.to.iter().any(|(id, _)| !gone.contains(id));
        let is_new = |n: &News| !n.message.is_read;
        let news: Vec<News> = news.into_iter().filter(here).filter(is_new).collect();
        if !news.is_empty() {
            cx.emit(Event::Came(Rc::new(news)));
        }
        if !gone.is_empty() {
            cx.emit(Event::LoggedOut(Rc::new(gone)));
        }
        if refused {
            // EVE may not accept a login any more.
            self.logins.update(cx, |l, cx| l.sync(cx));
        }
        cx.notify();
        // Somebody may have logged in meanwhile.
        self.ask(cx);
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
        let answered = answer.answered.clone();
        let refused = answer.problems.values().any(|p| *p != Problem::NoAnswer);
        let news = self.book.take(answer, now);
        for id in answered {
            self.seen.begin(id, self.book.all(), now);
        }
        if std::mem::take(&mut self.forget) {
            self.book.forget_names();
        }
        // Somebody may have logged out meanwhile: before it's told.
        let gone = self.drop_logged_out(cx);
        self.sort();
        let here = |n: &News| n.message.to.iter().any(|(id, _)| !gone.contains(id));
        let news: Vec<News> = news.into_iter().filter(here).collect();
        if !news.is_empty() {
            cx.emit(Event::Came(Rc::new(news)));
        }
        if !gone.is_empty() {
            cx.emit(Event::LoggedOut(Rc::new(gone)));
        }
        let config = self.store.read(cx).config();
        if self.silent == SILENT_FOR && self.counts && has_alert(config) {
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
            self.sort();
            cx.emit(Event::LoggedOut(Rc::new(gone)));
            cx.notify();
        }
        self.ask(cx);
    }

    /// What was told to who logged out goes at once. Returns who they were.
    fn drop_logged_out(&mut self, cx: &App) -> HashSet<u64> {
        let known = &self.logins.read(cx).known;
        // A keyring that's locked again doesn't log anybody out.
        let Known::Read(logins) = known else {
            return HashSet::new();
        };
        self.seen.keep_only(&logins.iter().map(|l| l.id).collect());
        let left: HashSet<u64> = able(known).into_iter().map(|w| w.id).collect();
        let before = self.asked.len();
        self.asked.retain(|w| left.contains(&w.id));
        if self.asked.len() < before {
            self.book.forget_names();
            self.forget |= self.asking;
        }
        let mut gone = self.book.keep_only(&left);
        let logged_in: HashSet<u64> = logins.iter().map(|l| l.id).collect();
        let able = Of::ALL.map(|of| (of, able_to(known, of.needs())));
        for (of, left) in able {
            let left: HashSet<u64> = left.into_iter().map(|w| w.id).collect();
            let personal = self.personal(of);
            personal.seen.keep_only(&logged_in);
            let mut theirs = personal.book.keep_only(&left);
            theirs.extend(
                personal
                    .asked
                    .iter()
                    .map(|w| w.id)
                    .filter(|id| !left.contains(id)),
            );
            personal.asked.retain(|w| left.contains(&w.id));
            if theirs.is_empty() {
                continue;
            }
            // Whose the rest is isn't known. Asking again costs little.
            personal.learned = Learned::default();
            personal.forget |= personal.asking;
            // They needn't have logged out here, which forgets it as well.
            for id in &theirs {
                Kept::shared().api().forget(*id);
            }
            gone.extend(theirs);
        }
        gone
    }
}

fn has_alert(config: &Config) -> bool {
    let eve = |r: &Rule| matches!(&r.when, When::Eve(_)) && r.when.problem().is_none();
    config.alerts.active().any(eve)
}

/// Whether an Intel window lists the attacks among them.
fn is_in_intel(config: &Config) -> bool {
    let in_a_window = |w: &IntelWindow| {
        w.near != Near::Alerts && !w.left_out.contains(&IntelKind::EveNotifications)
    };
    config.intel.windows.iter().any(in_a_window)
}

/// Those whose login allows it.
pub fn able(known: &Known) -> Vec<Who> {
    able_to(known, Use::Notifications)
}

fn able_to(known: &Known, what: Use) -> Vec<Who> {
    let logins = match known {
        Known::Read(logins) => &logins[..],
        _ => &[],
    };
    let able = logins.iter().filter(|l| l.allows(what));
    let who = able.map(|l| Who {
        id: l.id,
        name: l.name.clone(),
        structures: l.allows(Use::Structures),
    });
    who.collect()
}

/// Who has to log in again for their contracts and mail, if somebody does:
/// they logged in before there was this to allow.
pub fn lacks_personal(known: &Known) -> Option<String> {
    let logins = known.logins().iter();
    let without =
        |l: &&Login| l.allows(Use::Notifications) && !Of::ALL.iter().all(|of| l.allows(of.needs()));
    let names: Vec<&str> = logins.filter(without).map(|l| l.name.as_str()).collect();
    let all = names.len() == known.logins().len();
    match names.len() {
        0 => None,
        _ if all => Some("Contracts and mail can't be read: log in again.".into()),
        _ => {
            let names = listed(&names);
            Some(format!(
                "Contracts and mail can't be read for {names}: log in again."
            ))
        }
    }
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

    #[test]
    fn a_map_by_itself_asks_for_what_it_lists() {
        let mut config = Config::build_default(1920, 1080);
        assert!(is_in_intel(&config));
        config.intel.windows[0].near = Near::Alerts;
        assert!(!is_in_intel(&config));
        config.intel.windows[0].near = Near::Everywhere;
        config.intel.windows[0].left_out = vec![IntelKind::EveNotifications];
        assert!(!is_in_intel(&config));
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
