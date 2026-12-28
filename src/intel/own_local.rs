//! Who's in Local with the player's own characters, as Threats reads it
//! (`crate::local_scan`): how many hostiles, and who they are where an alert
//! had their names read.
//!
//! Nothing here says that a system is clear, or that somebody isn't there:
//! the list may be scrolled, or longer than what's read of it.
//!
//! Kept in memory only.

use super::state::Found;
use super::watched::FRESH;
use std::collections::{BTreeMap, VecDeque};

/// As many as there were within so long are nobody new, in seconds: a flag
/// may be out of view for a moment.
const SETTLE: i64 = 30;
/// The last counts before a character left aren't kept: the list may have
/// been of the next system already, as the log says a little later that they
/// jumped.
const LEAVING: i64 = 3;
/// How exact it's said when Local was read, in seconds: not all has to be
/// drawn again each second.
const STEP: i64 = 5;

/// Who's in a system's Local, or was when it was last read.
#[derive(Debug, Clone, PartialEq)]
pub struct Here {
    /// Unix time.
    pub read: i64,
    /// When the last of them came.
    pub came: i64,
    /// At least so many: never none.
    pub hostiles: u32,
    /// Those of them whose names were read.
    pub pilots: Vec<Found>,
    /// It's being read: this is how it is now.
    pub live: bool,
}

/// By the system's index in the universe.
pub type Heres = BTreeMap<usize, Here>;

#[derive(Debug, Clone, Copy)]
struct Count {
    at: i64,
    hostiles: u32,
    came: i64,
}

#[derive(Default)]
struct Kept {
    /// Those of the last `SETTLE`, and always the last one.
    counts: VecDeque<Count>,
    /// Who they were, when there were so many.
    named: Option<(Vec<Found>, u32)>,
    live: bool,
}

impl Kept {
    fn most(&self) -> u32 {
        self.counts.iter().map(|c| c.hostiles).max().unwrap_or(0)
    }

    fn read(&mut self, hostiles: u32, now: i64) {
        if self.counts.back().is_some_and(|c| now - c.at >= SETTLE) {
            // Others may be there by now.
            *self = Kept::default();
        }
        let last = self.counts.back().map_or(now, |c| c.came);
        let came = if hostiles > self.most() { now } else { last };
        let count = Count {
            at: now,
            hostiles,
            came,
        };
        self.counts.push_back(count);
        while self.counts.len() > 1 && self.counts[0].at + SETTLE < now {
            self.counts.pop_front();
        }
        self.live = true;
        // Somebody left, and nothing tells who.
        let most = self.most();
        self.named.take_if(|(_, of)| *of > most);
    }

    fn leave(&mut self, now: i64) {
        if std::mem::take(&mut self.live) {
            self.counts.retain(|c| c.at <= now - LEAVING);
        }
    }
}

#[derive(Default)]
pub struct OwnLocal {
    systems: BTreeMap<usize, Kept>,
}

impl OwnLocal {
    /// How many hostiles each Local that's read at `now` has. The others
    /// aren't read any more.
    pub fn tell(&mut self, reads: &BTreeMap<usize, u32>, now: i64) {
        for (system, kept) in &mut self.systems {
            if !reads.contains_key(system) {
                kept.leave(now);
            }
        }
        for (&system, &hostiles) in reads {
            self.systems.entry(system).or_default().read(hostiles, now);
        }
    }

    /// `pilots` are among the `count` hostiles in the Local of `system`.
    pub fn name(&mut self, system: usize, pilots: Vec<Found>, count: u32) {
        if let Some(kept) = self.systems.get_mut(&system).filter(|k| k.live) {
            let count = count.max(pilots.len() as u32);
            kept.named = Some((pilots, count));
        }
    }

    /// Where hostiles are or were at `now`, and when that changes by itself.
    /// Those that were count for `expire` seconds.
    pub fn here(&mut self, now: i64, expire: i64) -> (Heres, Option<i64>) {
        self.systems.retain(|_, k| {
            let last = k.counts.back();
            last.is_some_and(|c| k.live || now - c.at < expire)
        });
        let mut next: Option<i64> = None;
        let mut heres = Heres::new();
        for (&system, kept) in &self.systems {
            let Some(last) = kept.counts.back().filter(|c| c.hostiles > 0) else {
                continue;
            };
            // Nothing says that it isn't read any more if the scanner stops.
            let live = kept.live && now - last.at < FRESH;
            if !live && now - last.at >= expire {
                continue;
            }
            let turns = last.at + if live { FRESH } else { expire };
            next = Some(next.map_or(turns, |n| n.min(turns)));
            let named = kept.named.as_ref();
            let named = named.filter(|(_, of)| *of <= last.hostiles);
            let here = Here {
                read: (last.at - last.at.rem_euclid(STEP)).max(last.came),
                came: last.came,
                hostiles: last.hostiles,
                pilots: named.map(|(p, _)| p.clone()).unwrap_or_default(),
                live,
            };
            heres.insert(system, here);
        }
        (heres, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPIRE: i64 = 600;

    fn tell(own: &mut OwnLocal, reads: &[(usize, u32)], now: i64) {
        own.tell(&reads.iter().copied().collect(), now);
    }

    fn at(own: &mut OwnLocal, system: usize, now: i64) -> Option<Here> {
        own.here(now, EXPIRE).0.remove(&system)
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        }
    }

    #[test]
    fn hostiles_come_once_not_at_each_reading() {
        let mut own = OwnLocal::default();
        for now in 1000..1020 {
            tell(&mut own, &[(1, 2)], now);
        }
        let here = at(&mut own, 1, 1019).unwrap();
        assert_eq!((here.came, here.read, here.hostiles), (1000, 1015, 2));
        assert!(here.live);
        // One's flag is out of view for a moment.
        tell(&mut own, &[(1, 1)], 1020);
        assert_eq!(at(&mut own, 1, 1020).unwrap().hostiles, 1);
        tell(&mut own, &[(1, 2)], 1021);
        assert_eq!(at(&mut own, 1, 1021).unwrap().came, 1000);
        // Another one is news.
        tell(&mut own, &[(1, 3)], 1022);
        assert_eq!(at(&mut own, 1, 1022).unwrap().came, 1022);
    }

    #[test]
    fn nobody_in_local_says_nothing() {
        let mut own = OwnLocal::default();
        tell(&mut own, &[(1, 0)], 1000);
        assert_eq!(own.here(1000, EXPIRE), (Heres::new(), None));
        // Gone from Local, gone at once.
        tell(&mut own, &[(1, 2)], 1001);
        tell(&mut own, &[(1, 0)], 1002);
        assert_eq!(at(&mut own, 1, 1002), None);
    }

    #[test]
    fn what_was_seen_before_leaving_ages() {
        let mut own = OwnLocal::default();
        for now in 1000..1010 {
            tell(&mut own, &[(1, 2)], now);
        }
        // The next system's Local, before the log says that they jumped.
        tell(&mut own, &[(1, 9)], 1010);
        tell(&mut own, &[(2, 9)], 1012);
        let left = at(&mut own, 1, 1012).unwrap();
        assert!(!left.live);
        assert_eq!((left.hostiles, left.came, left.read), (2, 1000, 1005));
        assert!(at(&mut own, 2, 1012).unwrap().live);
        assert!(at(&mut own, 1, 1009 + EXPIRE - 1).is_some());
        assert_eq!(at(&mut own, 1, 1009 + EXPIRE), None);
        // Only passing through says nothing for sure.
        tell(&mut own, &[(3, 1)], 5000);
        tell(&mut own, &[], 5001);
        assert_eq!(at(&mut own, 3, 5001), None);
    }

    #[test]
    fn a_scanner_that_stops_leaves_nothing_live() {
        let mut own = OwnLocal::default();
        tell(&mut own, &[(1, 2)], 1000);
        assert_eq!(own.here(1059, EXPIRE).1, Some(1060));
        assert!(!at(&mut own, 1, 1060).unwrap().live);
        assert_eq!(at(&mut own, 1, 1000 + EXPIRE), None);
    }

    #[test]
    fn names_hold_until_somebody_leaves() {
        let mut own = OwnLocal::default();
        // Not of a system that isn't read.
        own.name(1, vec![pilot(1)], 1);
        tell(&mut own, &[(1, 2)], 1000);
        assert!(at(&mut own, 1, 1000).unwrap().pilots.is_empty());
        own.name(1, vec![pilot(1), pilot(2)], 2);
        assert_eq!(at(&mut own, 1, 1000).unwrap().pilots.len(), 2);
        // Out of view for a moment, or gone: it isn't known who.
        tell(&mut own, &[(1, 1)], 1001);
        assert!(at(&mut own, 1, 1001).unwrap().pilots.is_empty());
        tell(&mut own, &[(1, 2)], 1002);
        assert_eq!(at(&mut own, 1, 1002).unwrap().pilots.len(), 2);
        for now in 1003..1040 {
            tell(&mut own, &[(1, 1)], now);
        }
        tell(&mut own, &[(1, 2)], 1040);
        assert!(at(&mut own, 1, 1040).unwrap().pilots.is_empty());
    }
}
