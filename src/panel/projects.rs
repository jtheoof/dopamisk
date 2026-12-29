//! The projects of the corporations, for the Opportunities window:
//! `crate::projects`, on the UI thread. The asking is done on others, once a
//! minute while the window is open and not at all without it. In memory only,
//! until ten minutes after the window closed, and nothing of it is logged: see
//! there.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity, EventEmitter, Subscription, Task};

use super::logins::Logins;
use crate::eve_login::{Known, Login, Logins as Kept, Problem, Use};
use crate::intel::positions::now;
use crate::projects::load::{forget_answers, is_theirs, Esi, Projects as Book};
use crate::projects::words::Corporation;
use crate::projects::{Step, Trouble};

/// How often it's looked whether it's time to ask, or to forget. A timer that
/// ends then would be late after the computer slept.
const TICK: Duration = Duration::from_secs(1);
/// The same without the window.
const SLOW_TICK: Duration = Duration::from_secs(10);
/// EVE keeps its answers for so many seconds.
const EVERY: i64 = 60;
/// All of it is forgotten so many seconds after the window closed. What's
/// older isn't shown in one that's open either, as after the computer slept:
/// somebody may have left their corporation since.
const OLD: i64 = 10 * 60;
/// How often the keyring is looked in again when it can't be read.
const LOOK: i64 = 60;
/// A load that's done before that doesn't show: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_secs(2);

/// All that EVE told, as long as it's kept.
#[derive(Default)]
struct Held {
    book: Box<Book>,
    /// EVE is asked: the book is on another thread then, and this one empty.
    lent: bool,
    /// All that's known, by what the corporations are called.
    all: Rc<Vec<Corporation>>,
    /// EVE has said what projects there are.
    answered: bool,
    troubles: Vec<Trouble>,
    /// The corporations whose projects EVE doesn't show.
    refused: Rc<Vec<String>>,
    /// When the window closed, in Unix time. None while it's open.
    closed: Option<i64>,
    /// When EVE was last asked, in Unix time.
    at: Option<i64>,
    /// How often all was forgotten: an answer to what was asked before that
    /// comes too late.
    round: usize,
    /// How often what EVE told of some corporation was dropped.
    drops: usize,
}

/// Whether it's too long ago. The clock may have been set back, too.
fn is_old(at: i64, now: i64) -> bool {
    !(0..OLD).contains(&(now - at))
}

impl Held {
    /// The book, to ask EVE with, and the round it's of.
    fn lend(&mut self, now: i64) -> Option<(Box<Book>, usize)> {
        self.tidy(now);
        if self.lent {
            return None;
        }
        self.lent = true;
        Some((std::mem::take(&mut self.book), self.round))
    }

    /// It comes back. Whether what's in it still counts: if not, it's
    /// empty now.
    fn give_back(&mut self, mut book: Box<Book>, round: usize, now: i64) -> bool {
        self.tidy(now);
        let counts = round == self.round;
        if !counts {
            book.forget();
        }
        (self.book, self.lent) = (book, false);
        counts
    }

    fn forget(&mut self) {
        (self.all, self.answered) = (Rc::default(), false);
        (self.troubles, self.refused, self.at) = (Vec::new(), Rc::default(), None);
        self.book.forget();
        self.round += 1;
    }

    /// What there is now, and what went wrong.
    fn take(
        &mut self,
        (mut all, refused): (Vec<Corporation>, Vec<String>),
        troubles: Vec<Trouble>,
        now: i64,
    ) {
        all.sort_by_cached_key(|c| (c.name.as_ref().map(|n| n.to_lowercase()), c.id));
        (self.all, self.answered) = (Rc::new(all), true);
        (self.refused, self.troubles) = (Rc::new(refused), troubles);
        self.drop_old(now);
    }

    /// Whether the window has been closed for so long that all has to go, or
    /// it's as old in one that's open: EVE wasn't asked, or didn't answer.
    fn is_over(&self, now: i64) -> bool {
        let old = |at: i64| is_old(at, now);
        let mut told = self.all.iter().filter_map(|c| c.told).peekable();
        self.closed.is_some_and(old)
            || self.at.is_some_and(old)
            || (told.peek().is_some() && told.all(old))
    }

    /// Forget all, if it's time to, or what's too old of it.
    fn tidy(&mut self, now: i64) {
        match self.is_over(now) {
            true => self.forget(),
            false => self.drop_old(now),
        }
    }

    /// EVE told of one corporation, and has no answer for another.
    fn drop_old(&mut self, now: i64) {
        let old = |at: i64| is_old(at, now);
        let mut dropped = self.book.drop_old(old);
        if self.all.iter().any(|c| c.told.is_some_and(old)) {
            for corporation in Rc::make_mut(&mut self.all) {
                if corporation.told.is_some_and(old) {
                    (corporation.told, corporation.projects) = (None, Vec::new());
                }
            }
            dropped = true;
        }
        self.drops += usize::from(dropped);
    }

    /// Whether to wait before EVE is asked again.
    fn waits(&self, now: i64) -> bool {
        self.at.is_some_and(|at| (0..EVERY).contains(&(now - at)))
    }
}

/// All was forgotten, or all of some corporation: nobody may keep the ID of a
/// project either.
pub struct Forgotten;

impl EventEmitter<Forgotten> for Projects {}

pub struct Projects {
    logins: Entity<Logins>,
    held: Held,
    /// While the window is open.
    watch: Option<Task<()>>,
    /// Once it closed, until all is forgotten.
    leaving: Option<Task<()>>,
    /// Who was asked for the last time.
    asked: Vec<u64>,
    /// It's been asking for long enough to show it.
    busy_shown: bool,
    /// When the keyring was last looked in, in Unix time.
    looked: Option<i64>,
    _subs: Vec<Subscription>,
}

impl Projects {
    pub fn new(logins: &Entity<Logins>, cx: &mut App) -> Entity<Projects> {
        cx.new(|cx| Projects {
            logins: logins.clone(),
            held: Held::default(),
            watch: None,
            leaving: None,
            asked: Vec::new(),
            busy_shown: false,
            looked: None,
            _subs: vec![cx.observe(logins, |s: &mut Self, _, cx| s.logins_changed(cx))],
        })
    }

    pub fn all(&self) -> &Rc<Vec<Corporation>> {
        &self.held.all
    }

    /// Whether EVE has said what projects there are, also that there are
    /// none.
    pub fn is_answered(&self) -> bool {
        self.held.answered
    }

    /// Whether what's missing of the projects doesn't just take a moment.
    pub fn is_slow(&self) -> bool {
        self.busy_shown || !self.held.lent
    }

    /// EVE didn't tell of the projects of some corporation, the last time.
    pub fn is_silent(&self) -> bool {
        let of_lists = |t: &Trouble| matches!(t.step, Step::Corporation | Step::List);
        let mut troubles = self.held.troubles.iter();
        troubles.any(|t| of_lists(t) && t.why == Problem::NoAnswer)
    }

    /// Some corporation's projects aren't for the character that asked.
    pub fn is_refused(&self) -> bool {
        let refused = |t: &Trouble| t.step == Step::List && is_theirs(&t.why);
        self.held.troubles.iter().any(refused)
    }

    /// What those corporations are called.
    pub fn refused(&self) -> &Rc<Vec<String>> {
        &self.held.refused
    }

    /// The window opens, or closed.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if !shown {
            self.watch = None;
            self.held.closed = Some(now());
            self.leaving = Some(cx.spawn(async move |this, cx| {
                while let Ok(false) = this.update(cx, |s, cx| s.leave(cx)) {
                    cx.background_executor().timer(SLOW_TICK).await;
                }
            }));
            return;
        }
        // Before anything of it is shown.
        self.leave(cx);
        (self.held.closed, self.leaving) = (None, None);
        self.watch = Some(cx.spawn(async move |this, cx| {
            let look = |s: &mut Self, cx: &mut Context<Self>| {
                s.leave(cx);
                s.ask(cx);
            };
            while this.update(cx, look).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        }));
    }

    /// Forget what's too old. Whether that was all.
    pub fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        let before = self.held.round;
        self.with_held(cx, Held::tidy);
        self.held.round != before
    }

    /// Do something with what's held, now. If some of it was forgotten then,
    /// nobody else keeps it.
    fn with_held<R>(
        &mut self,
        cx: &mut Context<Self>,
        does: impl FnOnce(&mut Held, i64) -> R,
    ) -> R {
        let (round, drops) = (self.held.round, self.held.drops);
        let done = does(&mut self.held, now());
        if self.held.round != round {
            self.asked = Vec::new();
        }
        if (self.held.round, self.held.drops) != (round, drops) {
            forget_answers(Kept::shared());
            cx.emit(Forgotten);
            cx.notify();
        }
        done
    }

    /// Ask EVE, if somebody looks and it's time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.watch.is_none() {
            return;
        }
        let time = now();
        self.look(time, cx);
        let who = able(&self.logins.read(cx).known);
        let new = who.iter().any(|id| !self.asked.contains(id));
        if who.is_empty() || (self.held.waits(time) && !new) {
            return;
        }
        let Some((mut book, round)) = self.with_held(cx, Held::lend) else {
            return;
        };
        (self.asked, self.held.at) = (who, Some(time));
        let now = Instant::now();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |s, cx| {
                if s.held.lent && s.held.round == round && s.held.at == Some(time) {
                    s.busy_shown = true;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            // What there is shows at once: the rest takes a question for each.
            let lists = cx.background_spawn(async move {
                let troubles = book.refresh_lists(&Esi(Kept::shared()), now, time);
                let shown = (book.shown(), book.refused());
                (book, troubles, shown)
            });
            let (mut book, mut troubles, shown) = lists.await;
            let told = troubles.clone();
            let counts = this.update(cx, |s, cx| {
                // The computer may have slept meanwhile.
                s.leave(cx);
                let counts = round == s.held.round;
                if counts {
                    s.take(shown, told, cx);
                }
                counts
            });
            let each = cx.background_spawn(async move {
                if let Ok(true) = counts {
                    troubles.extend(book.refresh_each(&Esi(Kept::shared()), now));
                }
                let shown = (book.shown(), book.refused());
                (book, troubles, shown)
            });
            let (book, troubles, shown) = each.await;
            let _ = this.update(cx, |s, cx| {
                s.busy_shown = false;
                match s.with_held(cx, |held, now| held.give_back(book, round, now)) {
                    true => s.take(shown, troubles, cx),
                    // What came in since is kept there again.
                    false => forget_answers(Kept::shared()),
                }
                // EVE may not accept a login any more.
                s.logins.update(cx, |l, cx| l.sync(cx));
                // Somebody may have logged in meanwhile.
                s.ask(cx);
            });
        })
        .detach();
    }

    fn take(
        &mut self,
        shown: (Vec<Corporation>, Vec<String>),
        troubles: Vec<Trouble>,
        cx: &mut Context<Self>,
    ) {
        // One that's locked meanwhile, or gone.
        let of_keyring = |t: &Trouble| {
            matches!(
                t.why,
                Problem::Locked | Problem::NoKeyring | Problem::Keyring(_)
            )
        };
        if troubles.iter().any(of_keyring) {
            self.logins.update(cx, |l, cx| l.look(cx));
        }
        self.with_held(cx, |held, now| held.take(shown, troubles, now));
        // Somebody may have logged out meanwhile.
        self.drop_logged_out(cx);
        cx.notify();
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
        self.drop_logged_out(cx);
        cx.notify();
        self.ask(cx);
    }

    /// What only those could see who logged out, or whose login doesn't allow
    /// it any more, goes at once.
    fn drop_logged_out(&mut self, cx: &App) {
        let known = &self.logins.read(cx).known;
        // A keyring that's locked again doesn't log anybody out.
        if !matches!(known, Known::Read(_)) {
            return;
        }
        let left = able(known);
        let members = self.held.all.iter().flat_map(|c| &c.members);
        let asked = self.asked.iter().chain(members).copied();
        let mut gone: BTreeSet<u64> = asked.filter(|id| !left.contains(id)).collect();
        gone.extend(self.held.book.keep_only(&left));
        self.asked.retain(|id| left.contains(id));
        if !gone.is_empty() {
            self.held.refused = Rc::default();
        }
        // They needn't have logged out here, which forgets it as well.
        for id in gone {
            Kept::shared().api().forget(id);
        }
        let mut members = self.held.all.iter().flat_map(|c| &c.members);
        if members.any(|id| !left.contains(id)) {
            let mut all = self.held.all.to_vec();
            all.retain_mut(|c| c.keep_only(&left));
            self.held.all = Rc::new(all);
        }
    }
}

/// Those whose login allows it.
fn able(known: &Known) -> Vec<u64> {
    let able = known.logins().iter().filter(|l| l.allows(Use::Projects));
    able.map(|l| l.id).collect()
}

/// What keeps the projects from being read.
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
        let without = |l: &&Login| l.taken_back || !l.allows(Use::Projects);
        let names = logins.iter().filter(without).map(|l| l.name.clone());
        let names: Vec<String> = names.collect();
        match names.len() {
            0 => None,
            n if n == logins.len() => Some(Lacks::Leave),
            _ => Some(Lacks::LeaveOf(names)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(held: &mut Held) {
        held.all = Rc::new(vec![Corporation {
            id: 98_000_001,
            name: Some("Example Corp".into()),
            members: vec![1],
            told: None,
            projects: Vec::new(),
        }]);
        held.answered = true;
        held.refused = Rc::new(vec!["Sample Holdings".into()]);
        held.troubles = vec![Trouble {
            step: Step::List,
            why: Problem::NoAnswer,
        }];
    }

    fn is_empty(held: &Held) -> bool {
        held.all.is_empty()
            && !held.answered
            && held.troubles.is_empty()
            && held.refused.is_empty()
            && held.book.is_empty()
    }

    #[test]
    fn all_is_forgotten_ten_minutes_after_the_window_closed() {
        let now = 1_800_000_000;
        let mut held = Held::default();
        full(&mut held);
        assert!(!held.is_over(now + OLD * 9), "it's open");
        held.closed = Some(now);
        assert!(!held.is_over(now + OLD - 1));
        assert!(held.is_over(now + OLD));
        held.forget();
        assert!(is_empty(&held));
        // It opened again before that.
        held.closed = None;
        assert!(!held.is_over(now + OLD));
    }

    /// The clock goes on while the computer sleeps, and nothing else does.
    #[test]
    fn a_night_of_sleep_leaves_nothing() {
        let evening = 1_800_000_000;
        let morning = evening + 8 * 3600;
        for closed in [None, Some(evening)] {
            let mut held = Held::default();
            full(&mut held);
            (held.at, held.closed) = (Some(evening), closed);
            assert!(!held.is_over(evening + 5) && held.waits(evening + 5));
            assert!(held.is_over(morning), "{closed:?}");
            held.forget();
            assert!(is_empty(&held) && !held.waits(morning));
        }
        // Set back, it doesn't keep it for longer either.
        let held = Held {
            at: Some(morning),
            ..Held::default()
        };
        assert!(held.is_over(evening) && !held.waits(evening));
    }

    #[test]
    fn an_answer_that_comes_too_late_brings_nothing_back() {
        let now = 1_800_000_000;
        let mut held = Held::default();
        let (book, round) = held.lend(now).unwrap();
        assert!(held.lend(now).is_none(), "one at a time");
        assert!(held.give_back(book, round, now));
        full(&mut held);
        let (_, round) = held.lend(now).unwrap();
        held.forget();
        // Its book was elsewhere, with all that's in it.
        let late = Box::new(Book::made_up());
        assert!(!late.is_empty());
        assert!(!held.give_back(late, round, now));
        assert!(is_empty(&held));
        // And the next one counts again.
        let (book, round) = held.lend(now).unwrap();
        assert!(held.give_back(book, round, now));
    }

    /// A load that was under way when the computer went to sleep, and one that
    /// begins before anybody looked at the clock again.
    #[test]
    fn a_load_after_a_night_of_sleep_revives_nothing() {
        let evening = 1_800_000_000;
        let morning = evening + 8 * 3600;
        let mut held = Held::default();
        full(&mut held);
        let (_, round) = held.lend(evening).unwrap();
        held.at = Some(evening);
        assert!(!held.give_back(Box::new(Book::made_up()), round, morning));
        assert!(is_empty(&held));

        let mut held = Held::default();
        full(&mut held);
        (held.book, held.at) = (Box::new(Book::made_up()), Some(evening));
        let (book, round) = held.lend(morning).unwrap();
        assert!(book.is_empty() && round == held.round);
        held.lent = false;
        assert!(is_empty(&held));
    }

    #[test]
    fn what_eve_last_told_too_long_ago_goes_from_an_open_window() {
        let start = 1_800_000_000;
        let corporation = |id, told| Corporation {
            id,
            name: None,
            members: vec![1],
            told,
            projects: Vec::new(),
        };
        let told = |held: &Held| held.all.iter().map(|c| c.told).collect::<Vec<_>>();
        let mut held = Held::default();
        let all = vec![
            corporation(1, Some(start)),
            corporation(2, Some(start + 60)),
        ];
        held.take((all, Vec::new()), Vec::new(), start + 60);
        for minute in 2..10 {
            // It's asked each minute, and doesn't answer.
            let now = start + minute * 60;
            held.at = Some(now);
            held.tidy(now);
            assert_eq!(told(&held), [Some(start), Some(start + 60)]);
        }
        held.at = Some(start + OLD);
        held.tidy(start + OLD);
        assert_eq!(told(&held), [None, Some(start + 60)], "each by itself");
        assert_eq!((held.round, held.drops), (0, 1));
        held.tidy(start + OLD + 60);
        assert!(is_empty(&held) && held.round == 1);
        // What a load comes back with may be as old.
        let all = vec![corporation(1, Some(start)), corporation(2, None)];
        held.take((all, Vec::new()), Vec::new(), start + OLD);
        assert_eq!(told(&held), [None, None]);
        held.tidy(start + OLD);
        assert!(held.answered, "that none is told isn't over");
    }

    #[test]
    fn says_whose_login_does_not_allow_it() {
        let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
        let ben = Login::made_up(2, "Ben Sample", &[Use::Assets]);
        let read = |logins: &[&Login]| Known::Read(logins.iter().map(|l| (*l).clone()).collect());
        assert_eq!(Lacks::of(&Known::Unread), None);
        assert_eq!(Lacks::of(&read(&[])), Some(Lacks::Login));
        assert_eq!(Lacks::of(&read(&[&ana])), None);
        assert_eq!(Lacks::of(&read(&[&ben])), Some(Lacks::Leave));
        let some = Lacks::of(&read(&[&ana, &ben]));
        assert_eq!(some, Some(Lacks::LeaveOf(vec!["Ben Sample".into()])));
        assert_eq!(able(&read(&[&ana, &ben])), [1]);
    }
}
