//! The timers there are, and what changed since EVE's last answer.
//!
//! What was there when it started to look is no news. Nor is what changed
//! while it didn't look for a while: the computer slept, or nobody needed
//! them. An answer that didn't come changes nothing.

use super::timer::Timer;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// It didn't look for so long, in seconds: it starts over. It's asked for
/// more often, also when EVE doesn't answer.
const AWAY: i64 = 15 * 60;
/// A timer is gone once so many answers in a row don't have it.
const ANSWERS: u32 = 2;
/// For how long one that's gone is known, should EVE have it again.
const KNOWN: i64 = 3 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    New(Timer),
    /// One side needs only a few command nodes now.
    NearlyDecided(Timer),
    /// A fight is over: how it stood when it was last seen.
    Over(Timer),
}

impl Change {
    pub fn timer(&self) -> &Timer {
        match self {
            Change::New(timer) | Change::NearlyDecided(timer) | Change::Over(timer) => timer,
        }
    }
}

#[derive(Debug, Default)]
pub struct Book {
    timers: Vec<Timer>,
    /// When it was last asked, answered or not.
    looked: Option<i64>,
    /// How many answers didn't have those of `timers`.
    missing: HashMap<u64, u32>,
    /// Those that were nearly decided, until they aren't.
    close: HashSet<u64>,
    /// All that were seen, and when last.
    seen: HashMap<u64, i64>,
    /// Until when the last answer counts: the same one may be given again.
    answered: Option<Instant>,
}

impl Book {
    /// The first to start first.
    pub fn timers(&self) -> &[Timer] {
        &self.timers
    }

    /// Whether EVE ever answered since it started to look.
    #[cfg(test)]
    pub fn is_known(&self) -> bool {
        self.answered.is_some()
    }

    /// It's asked now, be it answered or not.
    pub fn look(&mut self, now: i64) {
        if self
            .looked
            .is_some_and(|at| !(0..AWAY).contains(&(now - at)))
        {
            *self = Book::default();
        }
        self.looked = Some(now);
    }

    /// EVE answered what was asked with the last [`Book::look`]. The answer
    /// counts `until` then: one with the same time is the last one again,
    /// which says nothing new of what's gone.
    pub fn take(&mut self, answer: Vec<Timer>, until: Instant, now: i64) -> Vec<Change> {
        let last = self.answered.replace(until);
        if last == Some(until) {
            return Vec::new();
        }
        let is_first = last.is_none();
        let mut changes = Vec::new();
        let there: HashSet<u64> = answer.iter().map(|t| t.id).collect();
        let mut kept = Vec::new();
        for timer in std::mem::take(&mut self.timers) {
            if there.contains(&timer.id) {
                self.missing.remove(&timer.id);
                continue;
            }
            let missing = self.missing.entry(timer.id).or_default();
            *missing += 1;
            if *missing < ANSWERS {
                kept.push(timer);
                continue;
            }
            self.missing.remove(&timer.id);
            self.close.remove(&timer.id);
            // One that's gone before it started was no fight.
            let seen = self.seen.get(&timer.id).copied().unwrap_or(now);
            if timer.is_running(seen) {
                changes.push(Change::Over(timer));
            }
        }
        self.seen.retain(|_, at| now - *at < KNOWN);
        for timer in &answer {
            let is_new = self.seen.insert(timer.id, now).is_none();
            if is_new && !is_first {
                changes.push(Change::New(timer.clone()));
            }
            match timer.is_nearly_decided(now) {
                true if self.close.insert(timer.id) && !is_new => {
                    changes.push(Change::NearlyDecided(timer.clone()));
                }
                true => {}
                false => {
                    self.close.remove(&timer.id);
                }
            }
        }
        kept.extend(answer);
        kept.sort_by_key(|t| (t.start, t.id));
        self.timers = kept;
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const NOW: i64 = 1_798_800_000;

    fn timer(id: u64, start: i64, score: u32) -> Timer {
        Timer {
            id,
            system: 0,
            start: NOW + start,
            defender: Some(99_000_001),
            score: Some(score),
        }
    }

    /// Asked once a minute.
    struct Eve {
        book: Book,
        now: i64,
        until: Instant,
    }

    impl Eve {
        fn new() -> Eve {
            Eve {
                book: Book::default(),
                now: NOW,
                until: Instant::now(),
            }
        }

        fn says(&mut self, timers: &[Timer]) -> Vec<Change> {
            self.until += Duration::from_secs(60);
            self.says_again(timers)
        }

        /// What counts as long as the last answer is that one.
        fn says_again(&mut self, timers: &[Timer]) -> Vec<Change> {
            self.now += 60;
            self.book.look(self.now);
            self.book.take(timers.to_vec(), self.until, self.now)
        }

        fn is_silent(&mut self) {
            self.now += 60;
            self.book.look(self.now);
        }
    }

    #[test]
    fn what_was_there_is_no_news() {
        let mut eve = Eve::new();
        assert!(!eve.book.is_known());
        let (old, close) = (timer(1, 9000, 60), timer(2, -9000, 11));
        assert!(eve.says(&[old.clone(), close.clone()]).is_empty());
        assert!(eve.book.is_known());
        let new = timer(3, 90_000, 60);
        let all = [old, close, new.clone()];
        assert_eq!(eve.says(&all), [Change::New(new)]);
        assert!(eve.says(&all).is_empty());
        let order: Vec<u64> = eve.book.timers().iter().map(|t| t.id).collect();
        assert_eq!(order, [2, 1, 3]);
    }

    #[test]
    fn over_after_two_answers_without_it() {
        let mut eve = Eve::new();
        let (fight, next) = (timer(1, -60, 25), timer(2, 9000, 60));
        eve.says(&[fight.clone(), next.clone()]);
        // Once it's only gone from one answer.
        assert!(eve.says(std::slice::from_ref(&next)).is_empty());
        assert_eq!(eve.book.timers().len(), 2);
        assert!(eve.says(&[fight.clone(), next.clone()]).is_empty());
        assert!(eve.says(std::slice::from_ref(&next)).is_empty());
        // No answer is none without it.
        eve.is_silent();
        eve.is_silent();
        assert_eq!(eve.book.timers().len(), 2);
        let over = eve.says(std::slice::from_ref(&next));
        assert_eq!(over, [Change::Over(fight.clone())]);
        assert_eq!(eve.book.timers(), std::slice::from_ref(&next));
        // One answer isn't two, however often it's given.
        let mut one = Eve::new();
        one.says(std::slice::from_ref(&fight));
        assert!(one.says(&[]).is_empty());
        assert!(one.says_again(&[]).is_empty() && one.says_again(&[]).is_empty());
        assert_eq!(one.says(&[]), [Change::Over(fight.clone())]);
        // EVE has it again: neither new nor over twice at once.
        assert!(eve.says(&[fight, next]).is_empty());
        // One that's gone before its start was no fight.
        let mut eve = Eve::new();
        eve.says(&[timer(1, 9000, 60)]);
        assert!(eve.says(&[]).is_empty() && eve.says(&[]).is_empty());
        assert!(eve.book.timers().is_empty());
    }

    #[test]
    fn what_happened_while_it_slept_is_not_told() {
        let mut eve = Eve::new();
        let (fight, other) = (timer(1, -60, 60), timer(2, -60, 60));
        eve.says(&[fight.clone(), other.clone()]);
        eve.now += 8 * 3600;
        let close = timer(2, -60, 4);
        let new = timer(3, 90_000, 60);
        for _ in 0..3 {
            assert!(eve.says(&[close.clone(), new.clone()]).is_empty());
        }
        assert_eq!(eve.book.timers().len(), 2);
        // EVE being down for as long is another thing: it was asked.
        for _ in 0..40 {
            eve.is_silent();
        }
        eve.says(std::slice::from_ref(&new));
        assert_eq!(eve.says(&[new]), [Change::Over(close)]);
        // The clock was set back.
        eve.now -= 7200;
        eve.book.look(eve.now);
        assert!(!eve.book.is_known());
    }

    #[test]
    fn nearly_decided_once_until_it_is_open_again() {
        let mut eve = Eve::new();
        let close = |score| vec![Change::NearlyDecided(timer(1, -60, score))];
        let mut says = |score| eve.says(&[timer(1, -60, score)]);
        assert!(says(25).is_empty() && says(18).is_empty());
        assert_eq!(says(11), close(11));
        assert!(says(4).is_empty() && says(11).is_empty());
        assert!(says(18).is_empty());
        assert_eq!(says(11), close(11));
        assert!(says(60).is_empty());
        assert_eq!(says(88), close(88));
    }
}
