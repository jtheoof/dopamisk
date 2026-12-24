//! What changed between a website's answers that may be worth an alert:
//! somebody in a system where nobody was, a pilot more, more of them, a
//! system clear again, or one that isn't read any more. What it said again
//! isn't news, nor what was there when it was first asked.

use super::{Local, Named, Sides};
use crate::intel::state::Found;
use std::collections::{BTreeMap, HashMap};

/// For so long, in seconds, who was in a system is remembered when the
/// website no longer says: one that comes and goes doesn't alert again for
/// the same pilots.
const MEMORY: i64 = 10 * 60;
/// The most pilots remembered in a system.
const REMEMBERED: usize = 200;
/// A read counts for so long, as on the map, in seconds.
const FRESH: i64 = crate::intel::watched::FRESH;
/// A system is blind once its last read is so much older than counts, as
/// the map crosses it out: one late answer isn't.
const GRACE: i64 = 60;
/// How long a system that's blind wasn't read, at least.
pub const BLIND: i64 = FRESH + GRACE;
/// A system blind for so long is forgotten.
const FORGET: i64 = 3600;

/// How Local changed in a system, as a website says.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub system: usize,
    /// When Local was read, by our clock.
    pub read: i64,
    /// How many were there before, as far as is known, and are now.
    pub was: u32,
    pub count: u32,
    /// Who was there before, and so many more nobody named.
    pub before: Vec<Named>,
    pub before_others: u32,
    /// Who is there now, and so many more nobody named.
    pub pilots: Vec<Named>,
    pub others: u32,
    /// Those of them who came: all of them, if nobody was there.
    pub came: Vec<Named>,
}

/// What an intel watcher saw, as alerts judge it.
#[derive(Debug, Clone, PartialEq)]
pub enum Watch {
    /// How Local changed: see [`Change`], with the pilots as intel.
    Local {
        system: usize,
        read: i64,
        before: Vec<Found>,
        there: Vec<Found>,
        came: Vec<Found>,
        /// What the website says those pilots are, until EVE does.
        said: Sides,
    },
    /// These systems aren't read any more, since then.
    Blind { systems: Vec<usize>, since: i64 },
}

/// Who was last in a system, while somebody was.
#[derive(Debug, Clone, Default)]
struct There {
    /// Their names, in lower case, with when they were last there.
    pilots: HashMap<String, i64>,
    /// How many were there, who of them by name, and when.
    count: u32,
    last: Vec<Named>,
    others: u32,
    seen: i64,
}

/// A system that was read lately.
#[derive(Debug, Clone, Copy)]
struct Sight {
    /// When it was last read, by our clock.
    read: i64,
    /// It's blind, and that was told.
    blind: bool,
}

/// What a website said of each system lately.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    there: BTreeMap<usize, There>,
    sights: BTreeMap<usize, Sight>,
}

impl Seen {
    /// Take in what an answer says at `now`, and give what changed. Nothing
    /// did at a `baseline`: the first answer, or one after a time without.
    pub fn take(
        &mut self,
        watched: &BTreeMap<usize, Local>,
        now: i64,
        baseline: bool,
    ) -> Vec<Change> {
        self.there.retain(|_, t| now - t.seen <= MEMORY);
        let mut news = Vec::new();
        for (&system, local) in watched {
            let last = self.sights.get(&system).map_or(i64::MIN, |s| s.read);
            if now - local.read < FRESH && local.read > last {
                let sight = Sight {
                    read: local.read,
                    blind: false,
                };
                self.sights.insert(system, sight);
            }
            let count = count(local);
            let was = self.there.get(&system).map_or(0, |t| t.count);
            let (before, before_others) =
                (self.there.get(&system)).map_or((Vec::new(), 0), |t| (t.last.clone(), t.others));
            if count == 0 {
                // Whoever comes next comes to an empty system.
                self.there.remove(&system);
                let clear = Change {
                    system,
                    read: local.read,
                    was,
                    count,
                    before,
                    before_others,
                    pilots: Vec::new(),
                    others: 0,
                    came: Vec::new(),
                };
                news.extend((was > 0 && !baseline).then_some(clear));
                continue;
            }
            let there = self.there.entry(system).or_default();
            let was_there = |p: &&Named| {
                (there.pilots.get(&p.name.to_lowercase())).is_some_and(|t| now - t <= MEMORY)
            };
            let came: Vec<Named> = match was {
                0 => local.pilots.clone(),
                _ => (local.pilots.iter())
                    .filter(|p| !was_there(p))
                    .cloned()
                    .collect(),
            };
            (there.count, there.seen) = (count, now);
            (there.last, there.others) = (local.pilots.clone(), local.others);
            there.pilots.retain(|_, t| now - *t <= MEMORY);
            for pilot in &local.pilots {
                let name = pilot.name.to_lowercase();
                if there.pilots.len() < REMEMBERED || there.pilots.contains_key(&name) {
                    there.pilots.insert(name, now);
                }
            }
            if baseline || (count == was && came.is_empty()) {
                continue;
            }
            news.push(Change {
                system,
                read: local.read,
                was,
                count,
                before,
                before_others,
                pilots: local.pilots.clone(),
                others: local.others,
                came,
            });
        }
        news
    }

    /// Nothing is asked for a while: nothing it saw is blind for that, and
    /// what it says next is a baseline.
    pub fn rest(&mut self) {
        self.sights.clear();
    }

    /// The systems that became blind by `now`: they weren't read for a
    /// while, whether the website answers or not. Each once, until it sees
    /// again.
    pub fn blind(&mut self, now: i64) -> Vec<usize> {
        self.sights.retain(|_, s| now - s.read < FORGET);
        let mut blind = Vec::new();
        for (&system, sight) in &mut self.sights {
            if !sight.blind && now - sight.read >= BLIND {
                sight.blind = true;
                blind.push(system);
            }
        }
        blind
    }
}

/// How many are in Local.
fn count(local: &Local) -> u32 {
    let named = u32::try_from(local.pilots.len()).unwrap_or(u32::MAX);
    named.saturating_add(local.others)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::universe;

    fn at(system: &str) -> usize {
        universe().find(system).unwrap()
    }

    fn pilot(name: &str) -> Named {
        Named {
            name: name.into(),
            id: None,
            ship: None,
            side: None,
        }
    }

    type Said<'a> = &'a [(&'a str, &'a [&'a str], u32)];

    /// An answer: who is in each system, read at `now`.
    fn answer(now: i64, systems: Said) -> BTreeMap<usize, Local> {
        let local = |&(system, pilots, others): &(&str, &[&str], u32)| {
            let pilots = pilots.iter().map(|p| pilot(p)).collect();
            let local = Local {
                read: now,
                pilots,
                others,
            };
            (at(system), local)
        };
        systems.iter().map(local).collect()
    }

    /// Each change: where, how many before and now, and who came.
    fn said(news: &[Change]) -> Vec<(usize, u32, u32, Vec<String>)> {
        let came = |c: &Change| c.came.iter().map(|p| p.name.clone()).collect();
        let said = |c: &Change| (c.system, c.was, c.count, came(c));
        news.iter().map(said).collect()
    }

    fn take(seen: &mut Seen, now: i64, systems: Said) -> Vec<(usize, u32, u32, Vec<String>)> {
        said(&seen.take(&answer(now, systems), now, false))
    }

    fn came(system: &str, was: u32, count: u32, came: &[&str]) -> (usize, u32, u32, Vec<String>) {
        let came = came.iter().map(|c| c.to_string()).collect();
        (at(system), was, count, came)
    }

    #[test]
    fn what_was_there_at_first_is_no_news() {
        let mut seen = Seen::default();
        let first = answer(100, &[("HED-GP", &["Ana Prime"], 2), ("GE-8JV", &[], 0)]);
        assert!(seen.take(&first, 100, true).is_empty());
        // Nor is it when it's said again.
        assert!(seen.take(&first, 104, false).is_empty());
    }

    #[test]
    fn somebody_comes_where_nobody_was() {
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &[], 0)]), 100, true);
        let red: Said = &[("HED-GP", &["Ana Prime", "Bob Prime"], 1)];
        let news = seen.take(&answer(104, red), 104, false);
        assert_eq!(
            said(&news),
            [came("HED-GP", 0, 3, &["Ana Prime", "Bob Prime"])]
        );
        assert_eq!((news[0].read, news[0].others), (104, 1));
        assert!(take(&mut seen, 108, red).is_empty());
        // Where it wasn't read before, too: nobody was known to be there.
        let news = take(&mut seen, 112, &[("GE-8JV", &[], 3)]);
        assert_eq!(news, [came("GE-8JV", 0, 3, &[])]);
    }

    #[test]
    fn a_pilot_comes_or_more_of_them() {
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &["Ana Prime"], 0)]), 100, true);
        let more: Said = &[("HED-GP", &["ana prime", "Bob Prime"], 0)];
        assert_eq!(
            take(&mut seen, 104, more),
            [came("HED-GP", 1, 2, &["Bob Prime"])]
        );
        // Who left and comes back at once is no news, but how many are.
        let less = take(&mut seen, 108, &[("HED-GP", &["Bob Prime"], 0)]);
        assert_eq!(less, [came("HED-GP", 2, 1, &[])]);
        assert_eq!(take(&mut seen, 112, more), [came("HED-GP", 1, 2, &[])]);
        let crowd = take(
            &mut seen,
            116,
            &[("HED-GP", &["Ana Prime", "Bob Prime"], 4)],
        );
        assert_eq!(crowd, [came("HED-GP", 2, 6, &[])]);
        // After a while, who comes back is news.
        let later = 116 + MEMORY + 1;
        take(&mut seen, later, &[("HED-GP", &["Bob Prime"], 0)]);
        let back = take(&mut seen, later + 4, more);
        assert_eq!(back, [came("HED-GP", 1, 2, &["ana prime"])]);
    }

    #[test]
    fn a_system_that_comes_and_goes_is_news_once() {
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &[], 0)]), 100, true);
        let red: Said = &[("HED-GP", &["Ana Prime"], 0)];
        assert_eq!(take(&mut seen, 104, red).len(), 1);
        // Unknown for a while, then the same again.
        assert!(seen.take(&BTreeMap::new(), 108, false).is_empty());
        assert!(take(&mut seen, 200, red).is_empty());
        // Unknown for long, and it's news again.
        let late = 200 + MEMORY + 1;
        assert_eq!(
            take(&mut seen, late, red),
            [came("HED-GP", 0, 1, &["Ana Prime"])]
        );
    }

    #[test]
    fn clear_again() {
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &["Ana Prime"], 1)]), 100, true);
        let clear: Said = &[("HED-GP", &[], 0)];
        assert_eq!(take(&mut seen, 104, clear), [came("HED-GP", 2, 0, &[])]);
        // Once.
        assert!(take(&mut seen, 108, clear).is_empty());
        // Then whoever comes is news.
        let red = take(&mut seen, 112, &[("HED-GP", &["Ana Prime"], 0)]);
        assert_eq!(red, [came("HED-GP", 0, 1, &["Ana Prime"])]);
    }

    #[test]
    fn who_was_there_before() {
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &["Ana Prime"], 1)]), 100, true);
        let news = seen.take(&answer(104, &[("HED-GP", &["Bob Prime"], 0)]), 104, false);
        let before: Vec<&str> = news[0].before.iter().map(|p| p.name.as_str()).collect();
        assert_eq!((before, news[0].before_others), (vec!["Ana Prime"], 1));
        let news = seen.take(&answer(108, &[("HED-GP", &[], 0)]), 108, false);
        assert_eq!(news[0].before[0].name, "Bob Prime");
    }

    #[test]
    fn a_system_not_read_for_a_while_is_blind_once() {
        let mut seen = Seen::default();
        let both = answer(100, &[("HED-GP", &[], 0), ("GE-8JV", &[], 0)]);
        seen.take(&both, 100, true);
        // One late answer isn't blind, nor is a read that's old any news.
        assert!(seen.blind(100 + FRESH).is_empty());
        let old = answer(100, &[("HED-GP", &[], 0)]);
        seen.take(&old, 100 + FRESH + 10, false);
        seen.take(&answer(150, &[("GE-8JV", &[], 0)]), 150, false);
        assert_eq!(seen.blind(100 + BLIND), [at("HED-GP")]);
        assert!(seen.blind(100 + BLIND + 1).is_empty());
        assert_eq!(seen.blind(150 + BLIND), [at("GE-8JV")]);
        // It sees again, then is blind again.
        seen.take(&answer(300, &[("HED-GP", &[], 0)]), 300, false);
        assert_eq!(seen.blind(300 + BLIND), [at("HED-GP")]);
        // Forgotten after long.
        assert!(seen.blind(300 + FORGET).is_empty());
        assert!(seen.sights.is_empty());
        // From when it was read, not when that came.
        let mut seen = Seen::default();
        seen.take(&answer(100, &[("HED-GP", &[], 0)]), 150, true);
        assert!(seen.blind(100 + BLIND - 1).is_empty());
        assert_eq!(seen.blind(100 + BLIND), [at("HED-GP")]);
    }
}
