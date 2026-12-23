//! The systems somebody watches, as websites tell it (`super::website`): who
//! was in Local, and when that was last read. A read that's old, or a system
//! that isn't told of any more, is unknown, never clear.
//!
//! Kept in memory only.

use super::state::Found;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A read counts for so long, in seconds.
pub const FRESH: i64 = 60;
/// A system nobody tells of is still shown as unknown for so long: that it's
/// not watched any more is worth knowing for a while.
const FORGET: i64 = 3600;
/// And so many of them, of a source, with so many pilots: the last told of.
const GONE: usize = 500;
const GONE_PILOTS: usize = 2000;
/// A read is this much in the future, at most, or our clock was set back.
const AHEAD: i64 = 5;

/// Who was in a system's Local.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    /// Unix time.
    pub read: i64,
    /// Pilots, with their ships, and how many others.
    pub found: Vec<Found>,
}

struct Kept {
    read: Read,
    /// When its source last told of it, and whether it does now.
    told: i64,
    listed: bool,
}

/// A watched system, as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Sight {
    /// The ID of the source.
    pub source: String,
    /// What it's called.
    pub name: Arc<str>,
    pub read: Read,
    /// Not read for a while: who's there now isn't known.
    pub dark: bool,
}

/// By the system's index in the universe.
pub type Sights = BTreeMap<usize, Sight>;

#[derive(Default)]
pub struct Watched {
    /// By the source's ID.
    sources: BTreeMap<String, BTreeMap<usize, Kept>>,
    names: BTreeMap<String, Arc<str>>,
}

impl Watched {
    /// `source`, called `name`, told of all these at `now`, and of no others.
    pub fn tell(&mut self, source: &str, name: &str, reads: BTreeMap<usize, Read>, now: i64) {
        if self.names.get(source).is_none_or(|was| **was != *name) {
            self.names.insert(source.to_string(), name.into());
        }
        let kept = self.sources.entry(source.to_string()).or_default();
        for there in kept.values_mut() {
            there.listed = false;
        }
        for (system, read) in reads {
            let (told, listed) = (now, true);
            kept.insert(system, Kept { read, told, listed });
        }
        let gone = kept.iter().filter(|(_, k)| !k.listed);
        let mut gone: Vec<(i64, usize)> = gone.map(|(&s, k)| (-k.told, s)).collect();
        gone.sort_unstable();
        let mut pilots = 0;
        for (i, (_, system)) in gone.into_iter().enumerate() {
            pilots += kept[&system].read.found.len();
            if i >= GONE || pilots > GONE_PILOTS {
                kept.remove(&system);
            }
        }
    }

    /// `source` said that nothing changed: nor were the systems read again.
    pub fn same(&mut self, source: &str, now: i64) {
        let kept = self.sources.get_mut(source).into_iter().flatten();
        for (_, there) in kept.filter(|(_, k)| k.listed) {
            there.told = now;
        }
    }

    /// Forget the sources that aren't among these.
    pub fn keep(&mut self, ids: &[String]) {
        self.sources.retain(|id, _| ids.contains(id));
        self.names.retain(|id, _| ids.contains(id));
    }

    /// How many systems a source tells of at `now`, and how many of those
    /// weren't read for a while.
    pub fn count(&self, source: &str, now: i64) -> (usize, usize) {
        let kept = self.sources.get(source).into_iter().flatten();
        let listed = kept.filter(|(_, k)| k.listed);
        listed.fold((0, 0), |(all, dark), (_, k)| {
            (all + 1, dark + usize::from(now - k.read.read >= FRESH))
        })
    }

    /// Each system as it is at `now`, by the source that read it last, and
    /// when that changes by itself. Who was seen counts for `expire` seconds.
    pub fn sights(&mut self, now: i64, expire: i64) -> (Sights, Option<i64>) {
        for kept in self.sources.values_mut() {
            kept.retain(|_, k| now - k.told < FORGET);
        }
        let mut sights = Sights::new();
        let mut next: Option<i64> = None;
        for (id, kept) in &self.sources {
            for (&system, Kept { read, told, listed }) in kept {
                let age = now - read.read;
                let dark = !listed || !(-AHEAD..FRESH).contains(&age);
                let turns = [
                    (!dark).then_some(read.read + FRESH),
                    Some(read.read + expire).filter(|&at| at > now),
                    Some(told + FORGET),
                ];
                next = turns.into_iter().flatten().chain(next).min();
                // Of two that are as new, the one with somebody there.
                let nobody = |r: &Read| r.found.is_empty();
                let better = |other: &Sight| {
                    let of = (other.dark, -other.read.read, nobody(&other.read));
                    of <= (dark, -read.read, nobody(read))
                };
                if sights.get(&system).is_some_and(better) {
                    continue;
                }
                let mut read = read.clone();
                if dark && age >= expire {
                    read.found.clear();
                }
                let (source, name) = (id.clone(), self.names[id].clone());
                let sight = Sight {
                    source,
                    name,
                    read,
                    dark,
                };
                sights.insert(system, sight);
            }
        }
        (sights, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPIRE: i64 = 300;

    fn tell(watched: &mut Watched, source: &str, reads: &[(usize, i64, u32)], now: i64) {
        let read = |&(system, read, others): &(usize, i64, u32)| {
            let found = (others > 0).then_some(Found::Others(others));
            let found = found.into_iter().collect();
            (system, Read { read, found })
        };
        watched.tell(source, source, reads.iter().map(read).collect(), now);
    }

    /// Of a system: whether it's dark, how many are there, and who says so.
    fn at(watched: &mut Watched, system: usize, now: i64) -> Option<(bool, u32, String)> {
        let (sights, _) = watched.sights(now, EXPIRE);
        let sight = sights.get(&system)?;
        let others = match sight.read.found[..] {
            [Found::Others(n)] => n,
            _ => 0,
        };
        Some((sight.dark, others, sight.source.clone()))
    }

    #[test]
    fn quiet_is_unknown() {
        let mut watched = Watched::default();
        tell(&mut watched, "a", &[(1, 1000, 0), (2, 1000, 3)], 1000);
        let a = |dark, n| Some((dark, n, "a".to_string()));
        assert_eq!(at(&mut watched, 1, 1059), a(false, 0));
        // An answer that the website has nothing new for makes no read newer.
        watched.same("a", 1059);
        assert_eq!(watched.sights(1059, EXPIRE).1, Some(1060));
        assert_eq!(at(&mut watched, 1, 1060), a(true, 0));
        // Who was there is still worth something, for a while.
        assert_eq!(at(&mut watched, 2, 1060), a(true, 3));
        assert_eq!(watched.sights(1060, EXPIRE).1, Some(1300));
        assert_eq!(at(&mut watched, 2, 1300), a(true, 0));
        // Not told of any more: unknown at once, however fresh.
        tell(&mut watched, "a", &[(1, 1400, 0)], 1400);
        assert_eq!(at(&mut watched, 1, 1401), a(false, 0));
        tell(&mut watched, "a", &[(2, 1405, 0)], 1405);
        assert_eq!(at(&mut watched, 1, 1406), a(true, 0));
        assert_eq!(at(&mut watched, 2, 1406), a(false, 0));
        // And forgotten in the end.
        assert_eq!(at(&mut watched, 1, 1400 + FORGET), None);
        assert_eq!(watched.sights(1405 + FORGET, EXPIRE), (Sights::new(), None));
    }

    #[test]
    fn a_clock_set_back_makes_nothing_new() {
        let mut watched = Watched::default();
        tell(&mut watched, "a", &[(1, 1000, 0)], 1000);
        assert!(!at(&mut watched, 1, 997).unwrap().0);
        assert!(at(&mut watched, 1, 400).unwrap().0);
    }

    #[test]
    fn what_a_source_told_does_not_pile_up() {
        let mut watched = Watched::default();
        for n in 0..10 {
            let reads: Vec<_> = (0..400).map(|i| (n * 400 + i, 1000, 1)).collect();
            tell(&mut watched, "a", &reads, 1000 + n as i64);
        }
        let (sights, _) = watched.sights(1010, EXPIRE);
        assert_eq!(sights.len(), 400 + GONE);
        // The last told of.
        assert!(sights.contains_key(&3300) && !sights.contains_key(&0));
    }

    #[test]
    fn the_newest_read_counts() {
        let mut watched = Watched::default();
        tell(&mut watched, "a", &[(1, 1000, 1)], 1000);
        tell(&mut watched, "b", &[(1, 1010, 2)], 1010);
        let of = |id: &str, dark, n| Some((dark, n, id.to_string()));
        assert_eq!(at(&mut watched, 1, 1010), of("b", false, 2));
        tell(&mut watched, "a", &[(1, 1020, 0)], 1020);
        assert_eq!(at(&mut watched, 1, 1020), of("a", false, 0));
        // As new, and somebody's there.
        tell(&mut watched, "b", &[(1, 1020, 2)], 1020);
        assert_eq!(at(&mut watched, 1, 1020), of("b", false, 2));
        // A source that stopped telling of it doesn't hide the other's.
        tell(&mut watched, "a", &[], 1030);
        assert_eq!(at(&mut watched, 1, 1030), of("b", false, 2));
        watched.keep(&["a".to_string()]);
        assert_eq!(at(&mut watched, 1, 1030), of("a", true, 0));
        assert_eq!(watched.count("a", 1030), (0, 0));
        tell(&mut watched, "a", &[(1, 1000, 0), (2, 1040, 0)], 1050);
        assert_eq!(watched.count("a", 1060), (2, 1));
        watched.keep(&[]);
        assert_eq!(watched.sights(1060, EXPIRE).0, Sights::new());
    }
}
