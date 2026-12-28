//! The wormholes the player's own characters found, by what was copied in
//! the game: those they went through are in `jumps`. They're kept in a file
//! that only the user may read, and go nowhere else: nothing else tells of
//! them after a restart.
//!
//! **When one is gone.** The Probe Scanner lists a wormhole for as long as
//! it's there, but a list may also leave one out: by a filter, as an ignored
//! result, or because only some rows were copied. The text doesn't say so.
//! So a wormhole only counts as gone if a later list of the same character,
//! in the same system and before the next downtime, has every other
//! signature that the lists before it had, at least one, and if not all of
//! several wormholes are missing. Otherwise it stays.

use super::chat_log::AHEAD;
use super::follow::MAX_EXPIRE;
use super::positions::day_of;
use super::source::{Mention, Source};
use super::state::Hole::{Closed, Open};
use super::wormholes::Wormholes;
use crate::assets::load::{read, write};
use crate::config::IntelKind;
use crate::scanner::probes::{Found, Is};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

/// Of a system: no more are kept, whatever is copied.
const MOST_HOLES: usize = 50;

pub const SOURCE: Source = Source::Kind(IntelKind::OwnFinds);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Finds {
    holes: Vec<Find>,
    lists: Vec<List>,
    /// When a d-scan last had one, by the system's EVE ID: nothing tells which.
    seen: BTreeMap<u32, i64>,
}

/// A wormhole in the Probe Scanner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Find {
    /// Its system's EVE ID.
    system: u32,
    /// "ABC-123", until the next downtime.
    id: String,
    /// When it was last seen, Unix time.
    time: i64,
    gone: Option<Gone>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Gone {
    time: i64,
    /// Nothing is left in the system that could be a wormhole.
    all: bool,
}

/// What a character's Probe Scanner listed in a system, in one of EVE's days.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct List {
    system: u32,
    character: String,
    day: i64,
    /// The wormholes in it, by ID.
    holes: BTreeSet<String>,
    /// The other signatures.
    others: BTreeSet<String>,
}

impl Finds {
    /// `character` copied these results in `system` (its EVE ID).
    pub fn listed(&mut self, system: u32, character: &str, found: &[Found], now: i64) {
        let day = day_of(now);
        self.lists.retain(|l| l.day == day);
        let today = |f: &&mut Find| f.system == system && day_of(f.time) == day;
        let there: BTreeSet<&str> = found.iter().map(|f| f.id.as_str()).collect();
        // One that was scanned further before is still one.
        for hole in self.holes.iter_mut().filter(today) {
            if there.contains(hole.id.as_str()) {
                (hole.time, hole.gone) = (now, None);
            }
        }
        let is_new = |id: &str| {
            !(self.holes.iter()).any(|h| h.system == system && day_of(h.time) == day && h.id == id)
        };
        let new: BTreeSet<&str> = (found.iter())
            .filter(|f| f.is == Is::Wormhole && is_new(&f.id))
            .map(|f| f.id.as_str())
            .collect();
        let has = self.holes.iter().filter(|h| h.system == system).count();
        let new = new.into_iter().take(MOST_HOLES.saturating_sub(has));
        self.holes.extend(new.map(|id| Find {
            system,
            id: id.to_string(),
            time: now,
            gone: None,
        }));

        let is_it = |l: &List| l.system == system && l.character == character;
        let at = self.lists.iter().position(is_it).unwrap_or_else(|| {
            self.lists.push(List {
                system,
                character: character.to_string(),
                day,
                holes: BTreeSet::new(),
                others: BTreeSet::new(),
            });
            self.lists.len() - 1
        });
        let list = &mut self.lists[at];
        let missing: Vec<String> = (list.holes.iter())
            .filter(|id| !there.contains(id.as_str()))
            .cloned()
            .collect();
        let hidden = missing.len() > 1 && missing.len() == list.holes.len();
        let others = &list.others;
        let has_others = !others.is_empty() && others.iter().all(|id| there.contains(id.as_str()));
        if has_others && !hidden {
            let all = found.iter().all(|f| f.is == Is::Other);
            for hole in self.holes.iter_mut().filter(today) {
                if missing.contains(&hole.id) && hole.gone.is_none() {
                    hole.gone = Some(Gone { time: now, all });
                }
            }
            list.holes.retain(|id| !missing.contains(id));
        }

        // What the client calls a signature: a wormhole is one, and so is
        // what isn't known yet.
        let signature = found.iter().find(|f| f.is != Is::Other);
        let holes = self.holes.iter().filter(|h| h.system == system);
        let holes: BTreeSet<&str> = (holes.filter(|h| h.gone.is_none()))
            .map(|h| h.id.as_str())
            .collect();
        for f in found {
            if holes.contains(f.id.as_str()) {
                list.others.remove(&f.id);
                list.holes.insert(f.id.clone());
            } else if signature.is_some_and(|s| s.kind == f.kind) {
                list.others.insert(f.id.clone());
            }
        }
    }

    /// There was a wormhole on a d-scan made in `system` (its EVE ID).
    pub fn on_dscan(&mut self, system: u32, now: i64) {
        self.seen.insert(system, now);
    }

    /// Add those of `before`, where nothing was found since.
    pub fn add(&mut self, before: Finds) {
        let same = |a: &Find, b: &Find| (a.system, &a.id) == (b.system, &b.id);
        for hole in before.holes {
            if !self.holes.iter().any(|h| same(h, &hole)) {
                self.holes.push(hole);
            }
        }
        for (system, time) in before.seen {
            self.seen.entry(system).or_insert(time);
        }
        for list in before.lists {
            let same = |l: &&mut List| (l.system, &l.character) == (list.system, &list.character);
            match self.lists.iter_mut().find(same) {
                Some(now) if now.day == list.day => {
                    now.others.extend(list.others);
                    now.holes.extend(list.holes);
                }
                Some(_) => {}
                None => self.lists.push(list),
            }
        }
    }

    /// Forget what's too old to count, or from later than can be.
    pub fn forget(&mut self, now: i64) {
        let counts = now - i64::from(MAX_EXPIRE)..=now + AHEAD;
        self.holes.retain(|h| counts.contains(&h.time));
        self.seen.retain(|_, time| counts.contains(time));
        self.lists.retain(|l| l.day == day_of(now));
    }

    /// Tell `wormholes`, which has what everybody else said.
    pub fn tell(&self, wormholes: &mut Wormholes, now: i64) {
        let universe = crate::eve_data::universe();
        let seen =
            (self.seen.iter()).filter_map(|(id, time)| Some((*time, universe.with_id(*id)?, Open)));
        let mut said: Vec<_> = seen.collect();
        for hole in &self.holes {
            let Some(system) = universe.with_id(hole.system) else {
                continue;
            };
            // Others may have told of another one there.
            let only = |gone: Gone| {
                let mut near = self.holes.iter().filter(|h| h.system == hole.system);
                let others = wormholes.is_open(system) || self.seen.contains_key(&hole.system);
                gone.all || (!others && near.all(|h| h.gone.is_some()))
            };
            match hole.gone {
                None => said.push((hole.time, system, Open)),
                Some(gone) if only(gone) => {
                    said.push((hole.time, system, Open));
                    said.push((gone.time, system, Closed));
                }
                Some(_) => {}
            }
        }
        said.sort_by_key(|(time, ..)| *time);
        for (time, system, says) in said {
            wormholes.said(system, says, &Mention::new(SOURCE, time));
        }
        let today = |h: &&Find| h.gone.is_none() && day_of(h.time) == day_of(now);
        for hole in self.holes.iter().filter(today) {
            if let Some(system) = universe.with_id(hole.system) {
                wormholes.has_id(system, &hole.id);
            }
        }
    }
}

/// The name of the file they're kept in.
const FILE: &str = "found";

pub fn load(dir: Option<&Path>) -> Finds {
    let kept = dir.and_then(|dir| read(&dir.join(FILE).with_extension("json")));
    kept.unwrap_or_default()
}

/// Write them as they are by now: the last to do so has the newest.
pub fn save(finds: &Mutex<Finds>, dir: Option<&Path>) -> std::io::Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let Some(dir) = dir else { return Ok(()) };
    let _one = ONE_AT_A_TIME.lock();
    let finds = finds.lock().map(|f| f.clone()).unwrap_or_default();
    write(dir, FILE, &finds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::universe;
    use crate::scanner::probes::read;

    /// 2026-12-18 12:00 UTC, an hour after the downtime.
    const NOON: i64 = 1_797_595_200;
    const HOUR: i64 = 3600;
    const HED: u32 = 30_001_161;

    /// "ABC-123 W": a wormhole, "?" one that isn't known yet, "R" a relic
    /// site and "A" an anomaly.
    fn list(rows: &[&str]) -> Vec<Found> {
        let line = |row: &&str| {
            let (id, is) = row.split_once(' ').unwrap();
            let (kind, group) = match is {
                "W" => ("Cosmic Signature", "Wormhole"),
                "?" => ("Cosmic Signature", ""),
                "R" => ("Cosmic Signature", "Relic Site"),
                _ => ("Cosmic Anomaly", "Combat Site"),
            };
            format!("{id}\t{kind}\t{group}\t\t50.0%\t3.00 AU")
        };
        let lines: Vec<String> = rows.iter().map(line).collect();
        read(&lines.join("\n")).unwrap()
    }

    fn after(lists: &[(i64, &str, &[&str])]) -> Finds {
        let mut finds = Finds::default();
        for (time, who, rows) in lists {
            finds.listed(HED, who, &list(rows), *time);
        }
        finds
    }

    /// The IDs of those open, or None if there's none.
    fn open(finds: &Finds, mut others: Wormholes, now: i64) -> Option<Vec<String>> {
        finds.tell(&mut others, now);
        let system = universe().with_id(HED).unwrap();
        let hole = others.at(system, 0)?;
        hole.is_open().then(|| hole.ids.clone())
    }

    fn alone(lists: &[(i64, &str, &[&str])], now: i64) -> Option<Vec<String>> {
        open(&after(lists), Wormholes::default(), now)
    }

    fn ids(ids: &[&str]) -> Option<Vec<String>> {
        Some(ids.iter().map(|id| id.to_string()).collect())
    }

    #[test]
    fn one_on_a_dscan() {
        let mut finds = after(&[(NOON, ANA, FULL)]);
        finds.on_dscan(HED, NOON + 60);
        // It may be another one than what's gone, until nothing is left.
        finds.listed(HED, ANA, &list(&["DEF-456 R", "GHI-789 ?"]), NOON + HOUR);
        assert_eq!(open(&finds, Wormholes::default(), NOON), ids(&[]));
        let mut finds = after(&[(NOON, ANA, FULL)]);
        finds.on_dscan(HED, NOON + 60);
        finds.listed(HED, ANA, &list(&["DEF-456 R", "GHI-789 R"]), NOON + HOUR);
        assert_eq!(open(&finds, Wormholes::default(), NOON), None);
        finds.on_dscan(HED, NOON + 2 * HOUR);
        assert_eq!(open(&finds, Wormholes::default(), NOON), ids(&[]));
        finds.forget(NOON + 27 * HOUR);
        assert_eq!(finds, Finds::default());
    }

    #[test]
    fn they_are_kept() {
        let dir = crate::test_dir::TestDir::new();
        assert_eq!(load(Some(&dir)), Finds::default());
        let finds = Mutex::new(after(&[(NOON, ANA, FULL)]));
        save(&finds, Some(&dir)).unwrap();
        let kept = load(Some(&dir));
        assert_eq!(kept, *finds.lock().unwrap());
        // It was in the list before the restart, and isn't in the first after.
        let without: &[&str] = &["DEF-456 R", "GHI-789 ?"];
        let mut now = Finds::default();
        now.add(kept);
        now.listed(HED, ANA, &list(without), NOON + HOUR);
        assert_eq!(open(&now, Wormholes::default(), NOON), None);
    }

    const ANA: &str = "Ana Prime";
    const FULL: &[&str] = &["ABC-123 W", "DEF-456 R", "GHI-789 ?", "JKL-012 A"];

    #[test]
    fn a_list_without_it_ends_it() {
        let first = (NOON, ANA, FULL);
        assert_eq!(alone(&[first], NOON), ids(&["ABC-123"]));
        // The anomaly may be done by then, and another one there.
        let without: &[&str] = &["DEF-456 R", "GHI-789 ?", "MNO-345 A"];
        assert_eq!(alone(&[first, (NOON + HOUR, ANA, without)], NOON), None);
        // There again: it was only left out.
        let again = [
            first,
            (NOON + HOUR, ANA, without),
            (NOON + 2 * HOUR, ANA, FULL),
        ];
        assert_eq!(alone(&again, NOON), ids(&["ABC-123"]));
    }

    #[test]
    fn when_in_doubt_it_stays() {
        let first = (NOON, ANA, FULL);
        let stays = |rows: &[&str]| {
            let lists = [first, (NOON + HOUR, ANA, rows)];
            assert_eq!(alone(&lists, NOON), ids(&["ABC-123"]), "{rows:?}");
        };
        // Some rows of the list, or a filter for anomalies.
        stays(&["DEF-456 R"]);
        stays(&["DEF-456 R", "JKL-012 A"]);
        stays(&["JKL-012 A", "MNO-345 A"]);
        // Never seen beside another signature.
        let few: &[&str] = &["ABC-123 W", "JKL-012 A"];
        let then: &[&str] = &["JKL-012 A", "DEF-456 R"];
        let lists = [(NOON, ANA, few), (NOON + HOUR, ANA, then)];
        assert_eq!(alone(&lists, NOON), ids(&["ABC-123"]));
        // Another client may have other filters.
        let without: &[&str] = &["DEF-456 R", "GHI-789 ?"];
        let lists = [first, (NOON + HOUR, "Mira Testpilot", without)];
        assert_eq!(alone(&lists, NOON), ids(&["ABC-123"]));
        // Both at once: that's a filter.
        let two: &[&str] = &["ABC-123 W", "DEF-456 R", "PQR-678 W"];
        let none = (NOON + HOUR, ANA, &["DEF-456 R"][..]);
        assert_eq!(
            alone(&[(NOON, ANA, two), none], NOON),
            ids(&["ABC-123", "PQR-678"])
        );
        // One of them: the other is still there.
        let one = (NOON + HOUR, ANA, &["DEF-456 R", "PQR-678 W"][..]);
        assert_eq!(alone(&[(NOON, ANA, two), one], NOON), ids(&["PQR-678"]));
    }

    #[test]
    fn ids_are_good_for_a_day() {
        let day = 24 * HOUR;
        // An hour before the downtime, and an hour after it.
        let first = (NOON + day - 2 * HOUR, ANA, FULL);
        let without = (NOON + day, ANA, &["DEF-456 R", "GHI-789 ?"][..]);
        assert_eq!(alone(&[first, without], NOON + day), ids(&[]));
        let mut finds = after(&[first]);
        finds.forget(NOON + day);
        assert_eq!(open(&finds, Wormholes::default(), NOON + day), ids(&[]));
        finds.forget(NOON + 2 * day);
        assert_eq!(finds, Finds::default());
    }

    #[test]
    fn what_cannot_be_is_not_kept() {
        let many: Vec<String> = (0..80).map(|n| format!("ABC-{n:03} W")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut finds = after(&[(NOON, ANA, &many)]);
        assert_eq!(finds.holes.len(), MOST_HOLES);
        // Those there still are seen again.
        finds.listed(HED, ANA, &list(&many), NOON + HOUR);
        assert_eq!(finds.holes.len(), MOST_HOLES);
        assert!(finds.holes.iter().all(|h| h.time == NOON + HOUR));
        finds.on_dscan(HED, NOON + HOUR);
        // The computer's clock was a little ahead then.
        finds.forget(NOON);
        assert_eq!((finds.holes.len(), finds.seen.len()), (MOST_HOLES, 1));
        // It was wrong, or the file was changed.
        finds.forget(NOON - 24 * HOUR);
        assert_eq!((finds.holes.len(), finds.seen.len()), (0, 0));
    }

    #[test]
    fn with_what_others_say() {
        let system = universe().with_id(HED).unwrap();
        let said = |time| Mention::new(Source::channel("test.intel"), time);
        let mut chat = Wormholes::default();
        chat.said(system, Open, &said(NOON - HOUR));
        let first = (NOON, ANA, FULL);
        let mut both = chat.clone();
        after(&[first]).tell(&mut both, NOON);
        let hole = both.at(system, 0).unwrap();
        assert_eq!((hole.time, hole.mentions.len()), (NOON, 2));
        // The channel's may be the one that isn't known yet.
        let without = (NOON + HOUR, ANA, &["DEF-456 R", "GHI-789 ?"][..]);
        assert_eq!(
            open(&after(&[first, without]), chat.clone(), NOON),
            ids(&[])
        );
        let all_known = (NOON + HOUR, ANA, &["DEF-456 R", "GHI-789 R"][..]);
        assert_eq!(open(&after(&[first, all_known]), chat.clone(), NOON), None);
        // Said to be closed: until it's seen again.
        chat.said(system, Closed, &said(NOON + HOUR));
        assert_eq!(open(&after(&[first]), chat.clone(), NOON), None);
        let later = (NOON + 2 * HOUR, ANA, FULL);
        assert_eq!(open(&after(&[first, later]), chat, NOON), ids(&["ABC-123"]));
    }
}
