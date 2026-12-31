//! What changed between a website's answers that may be worth an alert:
//! somebody in a system where nobody was, a pilot more, more of them, a
//! system clear again, or one that isn't read any more. What it said again
//! isn't news, nor what was there when it was first asked. What else changed
//! is told too, apart from the news: Messages has a line for it.

use super::{Local, Named, Sides};
use crate::intel::state::Found;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    /// It may be worth an alert. Else it's only for Messages: who was there
    /// already, or what changed while the website couldn't be asked, or who
    /// left as another came back.
    pub news: bool,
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

/// Who a website said last is in a system, while somebody is.
#[derive(Debug, Clone, Default)]
struct Known {
    pilots: Vec<Named>,
    others: u32,
    seen: i64,
}

impl Known {
    fn says(&self, local: &Local) -> bool {
        let names = |pilots: &[Named]| -> BTreeSet<String> {
            pilots.iter().map(|p| p.name.to_lowercase()).collect()
        };
        self.others == local.others && names(&self.pilots) == names(&local.pilots)
    }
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
    /// For what isn't news, for as long as Messages has a line.
    known: BTreeMap<usize, Known>,
}

impl Seen {
    /// Take in what an answer says at `now`, and give what changed. Nothing of
    /// it is news at a `baseline`: the first answer, or one after a time
    /// without.
    pub fn take(
        &mut self,
        watched: &BTreeMap<usize, Local>,
        now: i64,
        baseline: bool,
    ) -> Vec<Change> {
        self.there.retain(|_, t| now - t.seen <= MEMORY);
        self.known.retain(|_, k| now - k.seen < FORGET);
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
            let known = self.know(system, local, now);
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
                    news: true,
                };
                match was > 0 && !baseline {
                    true => news.push(clear),
                    false => news.extend(quiet(system, local, known)),
                }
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
                news.extend(quiet(system, local, known));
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
                news: true,
            });
        }
        news
    }

    /// Remember what's said of a system. Gives what was known of it, if that's
    /// something else.
    fn know(&mut self, system: usize, local: &Local, now: i64) -> Option<Known> {
        let says = Known {
            pilots: local.pilots.clone(),
            others: local.others,
            seen: now,
        };
        let known = match count(local) {
            0 => self.known.remove(&system),
            _ => self.known.insert(system, says),
        };
        let known = known.unwrap_or_default();
        (!known.says(local)).then_some(known)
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

/// What changed in a system since what was `known` of it, if it did, though
/// it's no news.
fn quiet(system: usize, local: &Local, known: Option<Known>) -> Option<Change> {
    let known = known?;
    let named = u32::try_from(known.pilots.len()).unwrap_or(u32::MAX);
    Some(Change {
        system,
        read: local.read,
        was: named.saturating_add(known.others),
        count: count(local),
        before: known.pilots,
        before_others: known.others,
        pilots: local.pilots.clone(),
        others: local.others,
        came: Vec::new(),
        news: false,
    })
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
    type News = Vec<(usize, u32, u32, Vec<String>)>;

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

    /// The news alone, as alerts have it.
    fn news_of(seen: &mut Seen, answer: &BTreeMap<usize, Local>, now: i64, first: bool) -> News {
        let mut all = seen.take(answer, now, first);
        all.retain(|change| change.news);
        said(&all)
    }

    fn take(seen: &mut Seen, now: i64, systems: Said) -> News {
        news_of(seen, &answer(now, systems), now, false)
    }

    /// What's told without being news: who was there before, by name, and is
    /// now.
    fn quietly(changes: &[Change]) -> Vec<(Vec<&str>, Vec<&str>)> {
        fn names(pilots: &[Named]) -> Vec<&str> {
            pilots.iter().map(|p| p.name.as_str()).collect()
        }
        let quiet = changes.iter().filter(|c| !c.news);
        quiet
            .map(|c| (names(&c.before), names(&c.pilots)))
            .collect()
    }

    #[test]
    fn what_was_there_at_first_is_told_quietly() {
        let mut seen = Seen::default();
        let ana = answer(100, &[("HED-GP", &["Ana Prime"], 1), ("GE-8JV", &[], 0)]);
        let first = seen.take(&ana, 100, true);
        assert_eq!(quietly(&first), [(vec![], vec!["Ana Prime"])]);
        assert_eq!((first[0].was, first[0].count), (0, 2));
        // Not again, also when the website works again after a while.
        assert!(seen.take(&ana, 104, false).is_empty());
        assert!(seen.take(&ana, 100 + 2 * MEMORY, true).is_empty());
        // But when it's another one then, or nobody.
        let bob = answer(1400, &[("HED-GP", &["Bob Prime"], 1)]);
        let other = seen.take(&bob, 1400, true);
        assert_eq!(quietly(&other), [(vec!["Ana Prime"], vec!["Bob Prime"])]);
        assert_eq!(other.len(), 1);
        let nobody = seen.take(&answer(1500, &[("HED-GP", &[], 0)]), 1500, true);
        assert_eq!(quietly(&nobody), [(vec!["Bob Prime"], vec![])]);
        assert!(!nobody[0].news);
    }

    #[test]
    fn one_who_comes_back_for_another_is_told_quietly() {
        let mut seen = Seen::default();
        let (ana, bob): (Said, Said) = (
            &[("HED-GP", &["Ana Prime"], 0)],
            &[("HED-GP", &["Bob Prime"], 0)],
        );
        seen.take(&answer(100, ana), 100, true);
        assert_eq!(take(&mut seen, 104, bob).len(), 1);
        let back = seen.take(&answer(108, ana), 108, false);
        assert_eq!(quietly(&back), [(vec!["Bob Prime"], vec!["Ana Prime"])]);
        assert_eq!(back.len(), 1);
        // However it's written.
        let same = answer(112, &[("HED-GP", &["ana prime"], 0)]);
        assert!(seen.take(&same, 112, false).is_empty());
    }

    fn came(system: &str, was: u32, count: u32, came: &[&str]) -> (usize, u32, u32, Vec<String>) {
        let came = came.iter().map(|c| c.to_string()).collect();
        (at(system), was, count, came)
    }

    #[test]
    fn what_was_there_at_first_is_no_news() {
        let mut seen = Seen::default();
        let first = answer(100, &[("HED-GP", &["Ana Prime"], 2), ("GE-8JV", &[], 0)]);
        assert!(news_of(&mut seen, &first, 100, true).is_empty());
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
