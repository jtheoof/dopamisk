//! The timers of Sovereignty Hubs, for the map and the alerts: EVE is asked
//! while one of them needs them, and not otherwise. Whoever wants the timers
//! observes the entity; what changed comes as [`Looked`].

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity, EventEmitter, Task};

use crate::eve_api::{Api, Called, Silent};
use crate::eve_data;
use crate::intel::positions::now;
use crate::notifications::tidy;
use crate::sovereignty::book::{Book, Change};
use crate::sovereignty::timer::{Timer, PATH};

/// How often EVE is asked.
const USUAL: Duration = Duration::from_secs(60);
/// While a fight runs that somebody watches.
const CLOSE: Duration = Duration::from_secs(15);
/// The longest wait after answers that didn't come.
const LONGEST: Duration = Duration::from_secs(300);
/// For how long a name EVE doesn't know isn't asked for again.
const NAMELESS: Duration = Duration::from_secs(3600);
/// Players name their alliances.
const LONGEST_NAME: usize = 100;
/// How often to see whether it's time.
const TICK: Duration = Duration::from_secs(5);

/// Who needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Viewer {
    Map,
    Alerts,
}

/// EVE was asked: what changed since the last time, if it answered.
pub struct Looked(pub Vec<Change>);

#[derive(Default)]
pub struct Timers {
    book: Book,
    /// Of the alliances that defend, by their IDs.
    pub names: Rc<HashMap<u64, String>>,
    unnamed: Unnamed,
    /// Who needs them, and whether they watch a fight that runs.
    needed: HashMap<Viewer, bool>,
    asked: Option<Instant>,
    asking: bool,
    /// How many answers in a row didn't come.
    failed: u32,
    tick: Option<Task<()>>,
}

impl EventEmitter<Looked> for Timers {}

/// The names that couldn't be had.
#[derive(Debug, Default)]
struct Unnamed {
    /// Those EVE doesn't know, and since when that's known.
    unknown: HashMap<u64, Instant>,
    /// How many times in a row names weren't answered, and when last.
    failed: u32,
    asked: Option<Instant>,
}

impl Unnamed {
    /// Those not to ask for now. None: none of any kind, as EVE didn't
    /// answer that a short while ago.
    fn left_out(&mut self, now: Instant) -> Option<HashSet<u64>> {
        let rests = self.failed > 0
            && (self.asked).is_some_and(|at| now.duration_since(at) < wait(self.failed, false));
        self.unknown
            .retain(|_, since| now.duration_since(*since) < NAMELESS);
        (!rests).then(|| self.unknown.keys().copied().collect())
    }

    fn take(&mut self, names: &Names, now: Instant) {
        self.asked = Some(now);
        self.failed = if names.all { 0 } else { self.failed + 1 };
        self.unknown
            .extend(names.unknown.iter().map(|id| (*id, now)));
    }
}

/// What EVE said of the names it was asked for.
#[derive(Debug, Default)]
struct Names {
    there: HashMap<u64, String>,
    unknown: Vec<u64>,
    /// Whether it answered for all of them.
    all: bool,
}

/// How long to wait for the next time.
fn wait(failed: u32, close: bool) -> Duration {
    match failed {
        0 if close => CLOSE,
        0 => USUAL,
        n => (USUAL * 2u32.saturating_pow(n.min(8) - 1)).min(LONGEST),
    }
}

impl Timers {
    pub fn new(cx: &mut App) -> Entity<Timers> {
        cx.new(|_| Timers::default())
    }

    /// The first to start first.
    pub fn all(&self) -> &[Timer] {
        self.book.timers()
    }

    /// Whether EVE ever answered since it was first asked.
    pub fn is_known(&self) -> bool {
        self.book.is_known()
    }

    /// Whether the last answer didn't come.
    pub fn is_silent(&self) -> bool {
        self.failed > 0
    }

    /// `who` needs them, and whether they watch a fight that runs: then
    /// they're asked for more often. None: not any more.
    pub fn need(&mut self, who: Viewer, close: Option<bool>, cx: &mut Context<Self>) {
        match close {
            Some(close) => self.needed.insert(who, close),
            None => self.needed.remove(&who),
        };
        if self.needed.is_empty() {
            self.tick = None;
        } else if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                if this.update(cx, |s, cx| s.look(cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(TICK).await;
            }));
        }
    }

    /// The same, as it was said if it's needed already.
    pub fn need_or_not(&mut self, who: Viewer, needs: bool, cx: &mut Context<Self>) {
        let close = self.needed.get(&who).copied();
        if needs != close.is_some() {
            self.need(who, needs.then_some(false), cx);
        }
    }

    /// Ask EVE, if it's time.
    fn look(&mut self, cx: &mut Context<Self>) {
        let close = self.needed.values().any(|close| *close);
        let wait = wait(self.failed, close);
        if self.asking || self.asked.is_some_and(|at| at.elapsed() < wait) {
            return;
        }
        (self.asking, self.asked) = (true, Some(Instant::now()));
        self.book.look(now());
        let left_out = self.unnamed.left_out(Instant::now());
        let known = left_out.map(|mut ids| {
            ids.extend(self.names.keys());
            ids
        });
        let answer = cx.background_spawn(async move { ask(Api::shared(), known) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |s, cx| s.answered(answer, cx));
        })
        .detach();
    }

    fn answered(&mut self, answer: Result<Answer, Silent>, cx: &mut Context<Self>) {
        self.asking = false;
        let changes = match answer {
            Ok(Answer {
                timers,
                until,
                names,
            }) => {
                self.failed = 0;
                if let Some(names) = names {
                    self.unnamed.take(&names, Instant::now());
                    if !names.there.is_empty() {
                        Rc::make_mut(&mut self.names).extend(names.there);
                    }
                }
                self.book.take(timers, until, now())
            }
            Err(_) => {
                self.failed += 1;
                Vec::new()
            }
        };
        // Also without an answer: a start comes closer.
        cx.emit(Looked(changes));
        cx.notify();
    }
}

struct Answer {
    timers: Vec<Timer>,
    /// As long as it counts.
    until: Instant,
    /// None: none were asked for.
    names: Option<Names>,
}

/// The timers, and the names of who defends that aren't `known`: none
/// without that. It takes a while.
fn ask(api: &Api, known: Option<HashSet<u64>>) -> Result<Answer, Silent> {
    let (answer, until) = api.watch::<Vec<serde_json::Value>>(PATH)?;
    let timers = Timer::read(eve_data::universe(), answer).ok_or_else(|| {
        eprintln!("None of ESI's answer about {PATH} can be read");
        Silent::NoAnswer
    })?;
    let defenders: HashSet<u64> = timers.iter().filter_map(|t| t.defender).collect();
    let unnamed = known.map(|known| defenders.difference(&known).copied().collect::<Vec<_>>());
    let names = unnamed
        .filter(|ids| !ids.is_empty())
        .map(|ids| names(&ids, api.named(&ids)));
    Ok(Answer {
        timers,
        until,
        names,
    })
}

/// What EVE said of those with these `ids`. A name there's nothing to read of
/// is none.
fn names(ids: &[u64], called: Called) -> Names {
    let Called { named, mut unknown } = called;
    let all = ids.len() <= named.len() + unknown.len();
    let mut there = HashMap::new();
    for one in named {
        match tidy(&one.name, LONGEST_NAME) {
            name if name.is_empty() => unknown.push(one.id),
            name => {
                there.insert(one.id, name);
            }
        }
    }
    Names {
        there,
        unknown,
        all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::Named;

    #[test]
    fn asks_less_often_while_eve_is_silent() {
        let waits = |close| [0, 1, 2, 3, 4, 90].map(|n| wait(n, close).as_secs());
        assert_eq!(waits(false), [60, 60, 120, 240, 300, 300]);
        assert_eq!(waits(true), [15, 60, 120, 240, 300, 300]);
    }

    #[test]
    fn a_name_that_cannot_be_had_is_not_asked_for_at_each_look() {
        let named = |id, name: &str| Named {
            id,
            name: name.into(),
            ..Named::default()
        };
        let said = |named: &[Named], unknown: &[u64]| {
            let (named, unknown) = (named.to_vec(), unknown.to_vec());
            names(&[1, 2, 3], Called { named, unknown })
        };
        let some = said(
            &[named(1, " Example\u{202e}\nAlliance "), named(2, " \n")],
            &[3],
        );
        assert_eq!(some.there, [(1, "Example Alliance".to_string())].into());
        assert_eq!((&some.unknown[..], some.all), (&[3, 2][..], true));

        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut unnamed = Unnamed::default();
        assert_eq!(unnamed.left_out(start), Some(HashSet::new()));
        unnamed.take(&some, start);
        assert_eq!(unnamed.left_out(at(60)), Some([2, 3].into()));
        assert_eq!(unnamed.left_out(at(3700)), Some(HashSet::new()));
        // EVE doesn't answer that, twice: the second wait is longer.
        let none = said(&[], &[]);
        assert!(!none.all);
        unnamed.take(&none, at(4000));
        assert_eq!(unnamed.left_out(at(4030)), None);
        assert!(unnamed.left_out(at(4061)).is_some());
        unnamed.take(&none, at(4061));
        assert_eq!(unnamed.left_out(at(4130)), None);
        assert!(unnamed.left_out(at(4200)).is_some());
    }
}
