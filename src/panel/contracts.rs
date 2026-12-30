//! The contracts of the player's characters, for the Contracts window:
//! `crate::contracts::window`, on the UI thread. The asking is done on others,
//! while the window is open and not at all without it. In memory only, until
//! ten minutes after the window closed, and nothing of it is logged.
//!
//! Notifications asks for the same by itself, for what happened to them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, EventEmitter, Subscription, Task};

use super::logins::Logins;
use crate::contracts::load::Esi;
use crate::contracts::window::{self, Book, Deal, Told, Wanted};
use crate::contracts::{forget_answers, Bid, Contract};
use crate::eve_login::{Known, Login, Logins as Kept, Problem, Use};
use crate::eve_notifications::load::Who;
use crate::eve_notifications::personal::Learned;
use crate::intel::positions::now;

/// How often it's looked whether it's time to ask, or to forget. A timer that
/// ends then would be late after the computer slept.
const TICK: Duration = Duration::from_secs(1);
/// The same without the window.
const SLOW_TICK: Duration = Duration::from_secs(10);
/// EVE keeps its answers for five minutes.
const EVERY: i64 = 305;
/// The same after it didn't answer.
const RETRY: i64 = 60;
/// All of it is forgotten so many seconds after the window closed.
const OLD: i64 = 10 * 60;
/// How often the keyring is looked in again when it can't be read.
const LOOK: i64 = 60;

/// All that EVE told, as long as it's kept.
#[derive(Default)]
struct Held {
    book: Book,
    deals: Rc<Vec<Deal>>,
    learned: Rc<Learned>,
    /// The bids in the auctions whose pages were open, and when EVE told of
    /// them.
    bids: HashMap<u64, (i64, Vec<Bid>)>,
    /// EVE has said what contracts there are.
    answered: bool,
    /// It didn't for somebody, the last time.
    silent: bool,
    /// What's in some contract wasn't answered, the last time.
    stuck: bool,
    /// It's being asked.
    asking: bool,
    /// Who it was last asked for.
    asked: HashSet<u64>,
    /// When to ask for all of them again, in Unix time.
    next: i64,
    /// When the window closed, in Unix time. None while it's open.
    closed: Option<i64>,
    /// How often something was forgotten: an answer to what was asked before
    /// that comes too late.
    round: usize,
}

impl Held {
    /// The window has been closed for long. The clock may have been set back,
    /// too.
    fn is_over(&self, now: i64) -> bool {
        let old = |at: i64| !(0..OLD).contains(&(now - at));
        self.closed.is_some_and(old)
    }

    fn forget(&mut self) {
        *self = Held {
            asking: self.asking,
            round: self.round + 1,
            ..Held::default()
        };
    }

    /// What EVE told of them.
    fn take(&mut self, told: Told, now: i64) {
        let silent = told
            .iter()
            .any(|(_, t)| matches!(t, Err(Problem::NoAnswer)));
        self.answered |= told.iter().any(|(_, t)| t.is_ok()) || !silent;
        self.silent = silent;
        self.next = now + if silent { RETRY } else { EVERY };
        self.book.take(told, now);
        self.deals = Rc::new(self.book.deals());
    }

    /// Whether it's time to ask for the contracts of these.
    fn is_due(&self, who: &[Who], now: i64) -> bool {
        let new = who.iter().any(|w| !self.asked.contains(&w.id));
        // Not hours later because the clock was set back.
        new || now >= self.next || self.next - now > EVERY
    }

    /// Forget what only others than `left` were told. Whether there was any.
    fn keep_only(&mut self, left: &HashSet<u64>) -> Vec<u64> {
        let gone = |id: &u64| !left.contains(id);
        let told = self.deals.iter().flat_map(|d| &d.told);
        let all: HashSet<u64> = self.asked.iter().chain(told).copied().collect();
        let gone: Vec<u64> = all.into_iter().filter(gone).collect();
        if gone.is_empty() {
            return gone;
        }
        self.asked.retain(|id| left.contains(id));
        self.book.keep_only(left);
        self.deals = Rc::new(self.book.deals());
        // Whose the rest is isn't known: it's asked again.
        (self.learned, self.bids) = (Rc::default(), HashMap::new());
        self.next = 0;
        self.round += 1;
        if self.book.is_empty() {
            self.answered = false;
        }
        gone
    }
}

/// Some of it was forgotten: nobody may keep the ID of a contract either.
pub struct Forgotten;

impl EventEmitter<Forgotten> for Contracts {}

pub struct Contracts {
    logins: Entity<Logins>,
    held: Held,
    wanted: Wanted,
    /// The one whose page is open: an auction's bids are asked for too.
    open: Option<u64>,
    /// While the window is open.
    watch: Option<Task<()>>,
    /// Once it closed, until all is forgotten.
    leaving: Option<Task<()>>,
    /// When the keyring was last looked in, in Unix time.
    looked: Option<i64>,
    _subs: Vec<Subscription>,
}

impl Contracts {
    pub fn new(logins: &Entity<Logins>, cx: &mut App) -> Entity<Contracts> {
        cx.new(|cx| Contracts {
            logins: logins.clone(),
            held: Held::default(),
            wanted: Wanted::default(),
            open: None,
            watch: None,
            leaving: None,
            looked: None,
            _subs: vec![cx.observe(logins, |s: &mut Self, _, cx| s.logins_changed(cx))],
        })
    }

    pub fn all(&self) -> &Rc<Vec<Deal>> {
        &self.held.deals
    }

    pub fn learned(&self) -> &Rc<Learned> {
        &self.held.learned
    }

    /// The bids in an auction, the highest first. None: they aren't known yet.
    pub fn bids(&self, id: u64) -> Option<&[Bid]> {
        self.held.bids.get(&id).map(|(_, bids)| &bids[..])
    }

    /// Whether EVE has said what contracts there are, also that there are
    /// none.
    pub fn is_answered(&self) -> bool {
        self.held.answered
    }

    /// EVE didn't answer for somebody, the last time.
    pub fn is_silent(&self) -> bool {
        self.held.silent
    }

    /// The same for what's in some contract.
    pub fn is_stuck(&self) -> bool {
        self.held.stuck
    }

    /// The window opens, or closed.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if !shown {
            self.watch = None;
            (self.wanted, self.open) = (Wanted::default(), None);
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
            while this.update(cx, |s, cx| s.ask(cx)).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        }));
    }

    /// Forget all, if the window has been closed for too long. Whether it was.
    pub fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        let over = self.held.is_over(now());
        if over {
            self.held.forget();
            self.forgot(cx);
        }
        over
    }

    fn forgot(&mut self, cx: &mut Context<Self>) {
        (self.wanted, self.open) = (Wanted::default(), None);
        forget_answers(Kept::shared());
        cx.emit(Forgotten);
        cx.notify();
    }

    /// Ask what's in these. It takes a while with many. `open` is the one
    /// whose page is.
    pub fn want(&mut self, wanted: Wanted, open: Option<u64>, cx: &mut Context<Self>) {
        if self.wanted != wanted || self.open != open {
            (self.wanted, self.open) = (wanted, open);
            self.ask(cx);
        }
    }

    /// Ask EVE, if somebody looks and it's time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.watch.is_none() || self.held.asking {
            return;
        }
        let time = now();
        self.look(time, cx);
        let who = able(&self.logins.read(cx).known);
        if who.is_empty() {
            return;
        }
        let round = self.held.round;
        if self.held.is_due(&who, time) {
            let mut learned = Learned::clone(&self.held.learned);
            self.held.asking = true;
            self.held.asked = who.iter().map(|w| w.id).collect();
            cx.spawn(async move |this, cx| {
                let (told, who) = cx
                    .background_spawn(async move { (window::ask(&Esi, &who), who) })
                    .await;
                // What there is shows at once: the names come after it.
                let deals = this.update(cx, |s, cx| s.take(told, round, cx));
                let Ok(Some(deals)) = deals else {
                    let _ = this.update(cx, |s, cx| s.asked(None, round, cx));
                    return;
                };
                let learned = cx.background_spawn(async move {
                    window::learn(&Esi, &who, &deals, &mut learned);
                    learned
                });
                let learned = learned.await;
                let _ = this.update(cx, |s, cx| s.asked(Some(learned), round, cx));
            })
            .detach();
            return;
        }
        let held = &mut self.held;
        let next = (held.book).next_inside(&self.wanted, &held.deals, &held.learned, time);
        if next.is_empty() {
            return self.ask_bids(time, cx);
        }
        let mut learned = Learned::clone(&held.learned);
        held.asking = true;
        cx.spawn(async move |this, cx| {
            let told = cx.background_spawn(async move {
                let silent = window::look_inside(&Esi, &next, &mut learned);
                (learned, silent)
            });
            let (learned, silent) = told.await;
            let _ = this.update(cx, |s, cx| {
                if s.held.round == round {
                    s.held.stuck = !silent.is_empty();
                    if s.held.stuck {
                        s.held.book.pause(&silent, now());
                    }
                }
                s.asked(Some(learned), round, cx);
            });
        })
        .detach();
    }

    /// Ask for the bids in the auction whose page is open.
    fn ask_bids(&mut self, time: i64, cx: &mut Context<Self>) {
        let held = &mut self.held;
        let is_new = |at: i64| (0..EVERY).contains(&(time - at));
        let due = |id: &u64| held.bids.get(id).is_none_or(|(at, _)| !is_new(*at));
        let Some(id) = self.open.filter(due) else {
            return;
        };
        let Some(one) = held.book.next_bids(id, &held.deals, time) else {
            return;
        };
        held.asking = true;
        let (round, mut learned) = (held.round, Learned::clone(&held.learned));
        cx.spawn(async move |this, cx| {
            let told = cx.background_spawn(async move {
                let bids = window::ask_bids(&Esi, one, &mut learned);
                (learned, bids)
            });
            let (learned, bids) = told.await;
            let _ = this.update(cx, |s, cx| {
                if s.held.round == round {
                    s.held.stuck = bids.is_none();
                    match bids {
                        Some(bids) => {
                            s.held.bids.insert(id, (now(), bids));
                        }
                        None => s.held.book.pause(&[], now()),
                    }
                }
                s.asked(Some(learned), round, cx);
            });
        })
        .detach();
    }

    /// The contracts came. None if they came too late.
    fn take(&mut self, told: Told, round: usize, cx: &mut Context<Self>) -> Option<Vec<Deal>> {
        // The computer may have slept meanwhile.
        self.leave(cx);
        let refused = |t: &Result<Vec<Contract>, Problem>| {
            t.as_ref()
                .err()
                .is_some_and(|problem| *problem != Problem::NoAnswer)
        };
        if told.iter().any(|(_, t)| refused(t)) {
            // EVE may not accept a login any more, or the keyring is locked.
            self.logins.update(cx, |l, cx| l.look(cx));
        }
        if self.held.round != round {
            return None;
        }
        self.held.take(told, now());
        // Somebody may have logged out meanwhile.
        self.drop_logged_out(cx);
        cx.notify();
        (self.held.round == round).then(|| self.held.deals.to_vec())
    }

    /// All that was asked came. What the client keeps of the answers goes at
    /// once: all that matters of them is here.
    fn asked(&mut self, learned: Option<Learned>, round: usize, cx: &mut Context<Self>) {
        self.leave(cx);
        forget_answers(Kept::shared());
        self.held.asking = false;
        if let Some(learned) = learned.filter(|_| self.held.round == round) {
            self.held.learned = Rc::new(learned);
        }
        cx.notify();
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
        self.drop_logged_out(cx);
        cx.notify();
        self.ask(cx);
    }

    /// What only those were told who logged out, or whose login doesn't allow
    /// it any more, goes at once.
    fn drop_logged_out(&mut self, cx: &mut Context<Self>) {
        let known = &self.logins.read(cx).known;
        // A keyring that's locked again doesn't log anybody out.
        if !matches!(known, Known::Read(_)) {
            return;
        }
        let left = able(known).into_iter().map(|w| w.id).collect();
        let gone = self.held.keep_only(&left);
        if gone.is_empty() {
            return;
        }
        // They needn't have logged out here, which forgets it as well.
        for id in gone {
            Kept::shared().api().forget(id);
        }
        self.forgot(cx);
    }
}

/// Those whose login allows it.
pub fn able(known: &Known) -> Vec<Who> {
    let able = known.logins().iter().filter(|l| l.allows(Use::Contracts));
    let who = able.map(|l| Who {
        id: l.id,
        name: l.name.clone(),
        structures: l.allows(Use::Structures),
    });
    who.collect()
}

/// What keeps the contracts from being read.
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
    /// Nobody's can be read.
    pub fn is_all(&self) -> bool {
        !matches!(self, Lacks::LeaveOf(_))
    }

    pub fn of(known: &Known) -> Option<Lacks> {
        let logins = match known {
            Known::Unread => return None,
            Known::Trouble(problem) => return Some(Lacks::Keyring(problem.clone())),
            Known::Read(logins) if logins.is_empty() => return Some(Lacks::Login),
            Known::Read(logins) => logins,
        };
        let without = |l: &&Login| l.taken_back || !l.allows(Use::Contracts);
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
    use crate::contracts::tests::contract;
    use serde_json::json;

    const START: i64 = 1_800_000_000;

    fn told(who: u64, ids: &[u64]) -> (u64, Result<Vec<Contract>, Problem>) {
        let one = |id: &u64| {
            let one = contract(*id, "item_exchange", "outstanding", json!({}));
            serde_json::from_value(one).unwrap()
        };
        (who, Ok(ids.iter().map(one).collect()))
    }

    fn full() -> Held {
        let mut held = Held {
            asked: [1, 2].into(),
            ..Held::default()
        };
        held.take(vec![told(1, &[10, 11]), told(2, &[11, 12])], START);
        let mut learned = Learned::default();
        learned.contents.insert(10, None);
        held.learned = Rc::new(learned);
        held.bids.insert(10, (START, Vec::new()));
        held
    }

    fn is_empty(held: &Held) -> bool {
        held.deals.is_empty()
            && held.book.is_empty()
            && held.asked.is_empty()
            && held.learned.contents.is_empty()
            && held.bids.is_empty()
            && !held.answered
    }

    #[test]
    fn all_is_forgotten_ten_minutes_after_the_window_closed() {
        let mut held = full();
        assert!(!held.is_over(START + OLD * 9), "it's open");
        held.closed = Some(START);
        assert!(!held.is_over(START + OLD - 1));
        // Also if the computer slept, or its clock was set back.
        for later in [OLD, 8 * 3600, -3600] {
            assert!(held.is_over(START + later));
        }
        let round = held.round;
        held.forget();
        assert!(is_empty(&held) && held.round != round);
        assert!(!held.is_over(START + OLD), "once is enough");
    }

    #[test]
    fn what_only_somebody_who_logged_out_saw_goes() {
        let mut held = full();
        let round = held.round;
        assert!(held.keep_only(&[1, 2, 3].into()).is_empty());
        assert_eq!((held.round, held.deals.len()), (round, 3));
        assert_eq!(held.keep_only(&[2].into()), [1]);
        let left: Vec<u64> = held.deals.iter().map(|d| d.contract.id).collect();
        assert_eq!(left, [11, 12]);
        assert!(held.deals.iter().all(|d| d.told == [2]));
        assert!(held.learned.contents.is_empty() && held.round != round);
        held.keep_only(&HashSet::new());
        assert!(is_empty(&held));
    }

    #[test]
    fn when_it_is_asked_again() {
        let who = |id| Who {
            id,
            name: String::new(),
            structures: true,
        };
        let mut held = full();
        assert!(!held.is_due(&[who(1)], START + 1));
        assert!(held.is_due(&[who(1), who(3)], START + 1), "somebody new");
        assert!(held.is_due(&[who(1)], START + EVERY));
        assert!(held.is_due(&[who(1)], START - 3600), "set back");
        held.take(vec![(1, Err(Problem::NoAnswer))], START);
        assert!(held.silent && held.deals.len() == 3);
        assert!(held.is_due(&[who(1)], START + RETRY));
        // Refused is an answer too.
        let mut held = Held::default();
        held.take(vec![(1, Err(Problem::NoAnswer))], START);
        assert!(!held.answered);
        held.take(vec![(1, Err(Problem::Forbidden))], START);
        assert!(held.answered && !held.silent);
    }

    #[test]
    fn says_whose_login_does_not_allow_it() {
        let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
        let ben = Login::made_up(2, "Ben Sample", &[Use::Notifications]);
        let read = |logins: &[&Login]| Known::Read(logins.iter().map(|l| (*l).clone()).collect());
        assert_eq!(Lacks::of(&Known::Unread), None);
        assert_eq!(Lacks::of(&read(&[])), Some(Lacks::Login));
        assert_eq!(Lacks::of(&read(&[&ana])), None);
        assert_eq!(Lacks::of(&read(&[&ben])), Some(Lacks::Leave));
        let some = Lacks::of(&read(&[&ana, &ben]));
        assert_eq!(some, Some(Lacks::LeaveOf(vec!["Ben Sample".into()])));
        assert_eq!(able(&read(&[&ana, &ben])).len(), 1);
    }
}
