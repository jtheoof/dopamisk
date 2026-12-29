//! What a full site holds, as the player's own survey scans say: the most
//! of each ore that was ever scanned in one of that name. It's kept in a file
//! on this computer, and sent nowhere.
//!
//! A scan is of what's left, so one alone only says that there's at least so
//! much. It's taken for all there is once sites in two systems had the very same
//! units, or if it's what the table has. Then it goes before the table, which
//! may be from before a patch.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::survey::Survey;
use super::tally::{volume, Units};
use crate::eve_data::contents::{Contents, Full, Known};
use crate::eve_data::sites::key;

/// Of a site that isn't the same everywhere, the kind of space is in it.
type Name = String;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Learned {
    sites: BTreeMap<Name, Seen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    /// As it's called in the game.
    name: String,
    /// The most units of each ore.
    most: Units,
    /// When that was last scanned, in Unix time.
    at: i64,
    /// Those that had just that: their system, and their ID there. One of a
    /// system is enough: a site has another ID after each downtime, so two
    /// may be the same one, mined as it was.
    had: Vec<(u32, String)>,
    /// The player said that nothing was mined there yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    confirmed: bool,
}

/// What was known of a kind of site, to have it back.
#[derive(Debug)]
pub struct Before {
    name: Name,
    seen: Option<Seen>,
}

/// What a scan would tell if nothing was mined there yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// What's known already.
    None,
    /// There's less than what's known: most likely it was mined.
    Less,
    More,
}

impl Seen {
    fn is_sure(&self) -> bool {
        let systems: BTreeSet<u32> = self.had.iter().map(|(system, _)| *system).collect();
        self.confirmed || systems.len() >= SURE
    }

    /// Whether a full one isn't as in the table, with these `units`.
    fn corrects(&self, units: &Units, is_old: bool) -> bool {
        // All that's there is as in the table, and the rest was mined out:
        // two sites can be left like that.
        let is_rest = (self.most.iter()).all(|(ore, n)| units.get(ore) == Some(n));
        let more = |(ore, n): (&u32, &u64)| units.get(ore).is_none_or(|most| n > most);
        match (self.is_sure(), is_old) {
            (true, _) => !is_rest,
            (false, true) => self.most.iter().any(more),
            (false, false) => volume(&self.most) > volume(units),
        }
    }
}

/// Sites in so many systems have to agree.
const SURE: usize = 2;

/// Where a scan was made.
pub struct There<'a> {
    pub site: &'a str,
    /// In the Probe Scanner.
    pub id: &'a str,
    pub system: u32,
    pub security: f32,
}

impl Learned {
    /// Nothing if there's no file.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        super::holds::Holds::save(path, &serde_json::to_string(self)?)
    }

    /// This was scanned there. Whether it says something new.
    pub fn learn(&mut self, there: &There, scan: &Survey) -> bool {
        if scan.ores.is_empty() {
            return false;
        }
        let seen = self.sites.entry(name(there.site, there.security));
        let seen = seen.or_insert_with(|| Seen {
            name: there.site.to_string(),
            most: Units::new(),
            at: scan.heard,
            had: Vec::new(),
            confirmed: false,
        });
        let before = seen.clone();
        for (ore, units) in &scan.ores {
            let most = seen.most.entry(*ore).or_default();
            *most = (*most).max(*units);
        }
        if seen.most != before.most {
            seen.had.clear();
            seen.confirmed = false;
        }
        // A closed group may have more.
        let is_most = seen.most == scan.ores && scan.closed.is_empty();
        let is_new = seen.had.iter().all(|(system, _)| *system != there.system);
        if is_most && !seen.is_sure() && is_new {
            seen.had.push((there.system, there.id.to_string()));
        }
        if seen.most != before.most || seen.had != before.had {
            seen.at = scan.heard;
        }
        *seen != before
    }

    /// The player says that it was full. It starts anew with that: whatever
    /// was scanned before may be from before a patch.
    pub fn confirm(&mut self, there: &There, scan: &Survey) -> Before {
        let seen = Seen {
            name: there.site.to_string(),
            most: scan.ores.clone(),
            at: scan.heard,
            had: vec![(there.system, there.id.to_string())],
            confirmed: true,
        };
        let name = name(there.site, there.security);
        Before {
            seen: self.sites.insert(name.clone(), seen),
            name,
        }
    }

    /// Only the table counts again. None if nothing was known.
    pub fn forget(&mut self, site: &str, security: f32) -> Option<Before> {
        let name = name(site, security);
        let seen = Some(self.sites.remove(&name)?);
        Some(Before { name, seen })
    }

    pub fn take_back(&mut self, before: Before) {
        match before.seen {
            Some(seen) => self.sites.insert(before.name, seen),
            None => self.sites.remove(&before.name),
        };
    }

    /// What [`Self::confirm`] would change.
    pub fn news(&self, there: &There, scan: &Survey, table: Option<Arc<Full>>) -> News {
        let Some(full) = self.full(there.site, there.security, table) else {
            return News::More;
        };
        let units: Units = full.ores.iter().copied().collect();
        let is_known = full.known != Known::AtLeast && !full.is_old();
        if units == scan.ores {
            return if is_known { News::None } else { News::More };
        }
        // An old table may well have too much.
        let is_less = |(ore, n): (&u32, &u64)| units.get(ore).is_some_and(|most| n <= most);
        match !full.is_old() && scan.ores.iter().all(is_less) {
            true => News::Less,
            false => News::More,
        }
    }

    /// What a full one of that name holds: what's in the table, or what was
    /// scanned if that's more.
    pub fn full(&self, site: &str, security: f32, table: Option<Arc<Full>>) -> Option<Arc<Full>> {
        // A website may call it something else than the game does.
        let site = table.as_ref().map_or(site, |table| &table.name);
        let Some(seen) = self.sites.get(&name(site, security)) else {
            return table;
        };
        if let Some(table) = &table {
            let units: Units = table.ores.iter().copied().collect();
            if units == seen.most {
                return Some(Arc::new(Full {
                    known: Known::Scanned,
                    ..Full::clone(table)
                }));
            }
            if !seen.corrects(&units, table.is_old()) {
                return Some(table.clone());
            }
        }
        let mut ores: Vec<(u32, u64)> = seen.most.iter().map(|(id, n)| (*id, *n)).collect();
        let m3 = |ore: &(u32, u64)| volume(&Units::from([*ore]));
        ores.sort_by(|a, b| m3(b).total_cmp(&m3(a)));
        Some(Arc::new(Full {
            name: seen.name.clone(),
            array: table.as_ref().and_then(|t| t.array.clone()),
            looked: crate::clock::day(seen.at),
            ores,
            known: match seen.is_sure() {
                true => Known::Scanned,
                false => Known::AtLeast,
            },
        }))
    }
}

fn name(site: &str, security: f32) -> Name {
    match Contents::is_same_everywhere(site) {
        true => key(site),
        false => format!("{}, {}", key(site), Contents::space(security)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{contents, sites};

    const SITE: &str = "Small Arkonor and Bistot Deposit";
    const NULL: f32 = -0.3;

    fn scan(ores: &[(&str, u64)]) -> Survey {
        let ore = |(name, units): &(&str, u64)| (sites().ore(name).unwrap(), *units);
        Survey {
            heard: 1_800_000_000,
            ores: ores.iter().map(ore).collect(),
            rocks: ores.len(),
            each: Vec::new(),
            closed: Vec::new(),
        }
    }

    /// Each in a system of its own.
    fn at(id: &str) -> There<'_> {
        There {
            site: SITE,
            id,
            system: id.bytes().next().unwrap().into(),
            security: NULL,
        }
    }

    fn full(learned: &Learned, table: bool) -> Option<(Known, u64)> {
        let table = contents().at(SITE, NULL).cloned().filter(|_| table);
        let full = learned.full(SITE, NULL, table)?;
        Some((full.known, full.ores.iter().map(|(_, units)| units).sum()))
    }

    #[test]
    fn at_least_until_two_agree() {
        let mut learned = Learned::default();
        assert_eq!(full(&learned, false), None);
        let half = scan(&[("Arkonor", 5_000), ("Bistot", 9_000)]);
        assert!(learned.learn(&at("ABC-123"), &half));
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 14_000)));
        // The same site again proves nothing.
        assert!(!learned.learn(&at("ABC-123"), &half));
        let whole = scan(&[("Arkonor", 8_000), ("Bistot", 9_000)]);
        assert!(learned.learn(&at("DEF-456"), &whole));
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 17_000)));
        // One with less in it says nothing new.
        assert!(!learned.learn(&at("GHI-789"), &half));
        assert!(learned.learn(&at("JKL-012"), &whole));
        assert_eq!(full(&learned, false), Some((Known::Scanned, 17_000)));
        // And with still more, it's open again.
        let more = scan(&[("Arkonor", 8_000), ("Bistot", 9_500)]);
        assert!(learned.learn(&at("MNO-345"), &more));
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 17_500)));
    }

    #[test]
    fn a_closed_group_proves_nothing() {
        let mut learned = Learned::default();
        let mut some = scan(&[("Arkonor", 8_000)]);
        some.closed = vec![sites().ore("Bistot").unwrap()];
        learned.learn(&at("ABC-123"), &some);
        learned.learn(&at("DEF-456"), &some);
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 8_000)));
        assert!(!learned.learn(&at("ABC-123"), &scan(&[])));
    }

    #[test]
    fn the_table_stays_unless_there_is_more() {
        let mut learned = Learned::default();
        let less = scan(&[("Arkonor", 6_000), ("Bistot", 7_000)]);
        learned.learn(&at("ABC-123"), &less);
        assert_eq!(full(&learned, true), Some((Known::Table, 14_000)));
        // One scan as in the table is enough.
        let same = scan(&[("Arkonor", 7_000), ("Bistot", 7_000)]);
        learned.learn(&at("DEF-456"), &same);
        assert_eq!(full(&learned, true), Some((Known::Scanned, 14_000)));
        let more = scan(&[("Arkonor", 9_000), ("Bistot", 7_000)]);
        learned.learn(&at("GHI-789"), &more);
        assert_eq!(full(&learned, true), Some((Known::AtLeast, 16_000)));
    }

    #[test]
    fn the_player_says_that_it_was_full() {
        let mut learned = Learned::default();
        let table = || contents().at(SITE, NULL).cloned();
        let old = scan(&[("Arkonor", 9_000), ("Bistot", 9_000)]);
        learned.learn(&at("ABC-123"), &old);
        let whole = scan(&[("Arkonor", 5_000), ("Crokite", 800)]);
        let there = at("DEF-456");
        learned.learn(&there, &whole);
        assert_eq!(full(&learned, true), Some((Known::AtLeast, 18_800)));
        let less_than_before = learned.news(&there, &whole, table());
        assert_eq!(less_than_before, News::Less);
        let was = learned.clone();
        let before = learned.confirm(&there, &whole);
        assert_eq!(full(&learned, true), Some((Known::Scanned, 5_800)));
        assert_eq!(learned.news(&there, &whole, table()), News::None);
        let less = scan(&[("Arkonor", 2_000), ("Crokite", 800)]);
        assert_eq!(learned.news(&there, &less, table()), News::Less);
        assert!(!learned.learn(&at("GHI-789"), &less));
        learned.take_back(before);
        assert_eq!(learned, was);
        // One with more in it than was said to be full.
        learned.confirm(&there, &whole);
        learned.learn(
            &at("JKL-012"),
            &scan(&[("Arkonor", 6_000), ("Crokite", 800)]),
        );
        assert_eq!(full(&learned, true), Some((Known::AtLeast, 6_800)));
        // And the table counts again.
        let was = learned.clone();
        let before = learned.forget(SITE, NULL).unwrap();
        assert_eq!(full(&learned, true), Some((Known::Table, 14_000)));
        assert!(learned.forget(SITE, NULL).is_none());
        learned.take_back(before);
        assert_eq!(learned, was);
    }

    #[test]
    fn what_a_scan_would_tell() {
        let learned = Learned::default();
        let table = || contents().at(SITE, NULL).cloned();
        let news = |ores: &[(&str, u64)], table| learned.news(&at("ABC-123"), &scan(ores), table);
        let some = [("Arkonor", 3_000), ("Bistot", 4_000)];
        assert_eq!(news(&some, None), News::More, "nobody knows");
        assert_eq!(news(&some, table()), News::More, "the table is old");
        let same = [("Arkonor", 7_000), ("Bistot", 7_000)];
        assert_eq!(news(&same, table()), News::More, "it's still so");
        let new = contents().at("Large Kylixium Deposit", NULL).cloned();
        assert!(new.as_ref().is_some_and(|full| !full.is_old()));
        assert_eq!(news(&[("Kylixium", 9)], new.clone()), News::Less);
        assert_eq!(news(&[("Kylixium", 9), ("Bistot", 9)], new), News::More);
    }

    /// The table's one of these is from before the Catalyst expansion.
    #[test]
    fn an_old_table_is_corrected() {
        let known = |scans: &[(&str, &[(&str, u64)])]| {
            let mut learned = Learned::default();
            for (id, ores) in scans {
                learned.learn(&at(id), &scan(ores));
            }
            full(&learned, true)
        };
        let table = Some((Known::Table, 14_000));
        // It's too large. One scan of less may be of what's left.
        let less = &[("Arkonor", 3_000), ("Bistot", 4_000)][..];
        assert_eq!(known(&[("ABC-123", less)]), table);
        let both = [("ABC-123", less), ("DEF-456", less)];
        assert_eq!(known(&both), Some((Known::Scanned, 7_000)));
        // Too small, in one ore: also if there's less in all.
        let more = &[("Arkonor", 1_000), ("Bistot", 9_000)][..];
        assert_eq!(known(&[("ABC-123", more)]), Some((Known::AtLeast, 10_000)));
        // Another ore.
        let other = &[("Arkonor", 1_000), ("Crokite", 500)][..];
        assert_eq!(known(&[("ABC-123", other)]), Some((Known::AtLeast, 1_500)));
        let both = [("ABC-123", other), ("DEF-456", other)];
        assert_eq!(known(&both), Some((Known::Scanned, 1_500)));
        // The Arkonor was mined out in both, and the rest is as it was.
        let rest = &[("Bistot", 7_000)][..];
        assert_eq!(known(&[("ABC-123", rest), ("DEF-456", rest)]), table);
    }

    #[test]
    fn a_new_table_is_corrected_by_two() {
        const LARGE: &str = "Large Kylixium Deposit";
        let there = |id| There {
            site: LARGE,
            ..at(id)
        };
        let table = contents().at(LARGE, NULL).unwrap();
        assert!(!table.is_old());
        let mut learned = Learned::default();
        let known = |learned: &Learned| {
            let full = learned.full(LARGE, NULL, Some(table.clone()));
            full.unwrap().known
        };
        // More of one ore, but less in all.
        let some = scan(&[("Kylixium", 1_000), ("Arkonor", 1_000)]);
        learned.learn(&there("ABC-123"), &some);
        assert_eq!(known(&learned), Known::Table);
        learned.learn(&there("DEF-456"), &some);
        assert_eq!(known(&learned), Known::Scanned);
    }

    #[test]
    fn a_site_of_the_next_day_is_not_another() {
        let mut learned = Learned::default();
        let rest = scan(&[("Arkonor", 3_000), ("Bistot", 4_000)]);
        let days = ["ABC-123", "DEF-456", "GHI-789"];
        for id in days {
            let there = There {
                system: 1,
                ..at(id)
            };
            learned.learn(&there, &rest);
        }
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 7_000)));
        // The table's is from before the patch, and too large.
        assert_eq!(full(&learned, true), Some((Known::Table, 14_000)));
        let seen = learned.sites.values_mut().next().unwrap();
        assert_eq!(seen.had.len(), 1);
        // As it was kept before.
        seen.had = days.map(|id| (1, id.to_string())).into();
        assert_eq!(full(&learned, false), Some((Known::AtLeast, 7_000)));
        let elsewhere = There {
            system: 2,
            ..at("JKL-012")
        };
        learned.learn(&elsewhere, &rest);
        assert_eq!(full(&learned, false), Some((Known::Scanned, 7_000)));
    }

    #[test]
    fn a_mined_site_is_never_a_full_one() {
        const LARGE: &str = "Large Kylixium Deposit";
        let table = contents().at(LARGE, NULL).unwrap();
        // Some of its ores are as they were, others less or gone.
        let left = |parts: u64| {
            let left = table.ores.iter().enumerate();
            let left = left.map(|(i, (ore, n))| match i % 3 {
                0 => (*ore, *n),
                1 => (*ore, n / parts),
                _ => (*ore, 0),
            });
            Survey {
                ores: left.filter(|(_, n)| *n > 0).collect(),
                ..scan(&[])
            }
        };
        let there = |id| There {
            site: LARGE,
            system: 1,
            ..at(id)
        };
        let full = |learned: &Learned| learned.full(LARGE, NULL, Some(table.clone())).unwrap();
        let mut learned = Learned::default();
        // The same again under another ID, and then with less in it.
        for (id, parts) in [("ABC-123", 4), ("DEF-456", 4), ("GHI-789", 9)] {
            learned.learn(&there(id), &left(parts));
            assert_eq!(full(&learned), *table);
        }
        // Nor does it take from what was scanned.
        let whole = Survey {
            ores: table.ores.iter().copied().collect(),
            ..scan(&[])
        };
        learned.learn(&there("JKL-012"), &whole);
        let known = full(&learned);
        assert_eq!((known.known, &known.ores), (Known::Scanned, &table.ores));
        learned.learn(&there("MNO-345"), &left(4));
        assert_eq!(full(&learned), known);
    }

    #[test]
    fn an_ice_belt_is_not_the_same_everywhere() {
        let mut learned = Learned::default();
        let belt = |security| There {
            site: "White Glaze Belt",
            id: "ABC-123",
            system: 1,
            security,
        };
        learned.learn(&belt(0.3), &scan(&[("White Glaze", 7_000)]));
        let units = |security| Some(learned.full("White Glaze Belt", security, None)?.ores[0].1);
        assert_eq!(units(0.3), Some(7_000));
        assert_eq!(units(0.9), None);
    }

    #[test]
    fn kept_in_a_file() {
        let mut learned = Learned::default();
        learned.learn(&at("ABC-123"), &scan(&[("Arkonor", 8_000)]));
        let path = std::env::temp_dir().join(format!("dopamisk-learned-{}", std::process::id()));
        learned.save(&path).unwrap();
        assert_eq!(Learned::load(&path), Ok(learned));
        std::fs::write(&path, "{not json").unwrap();
        assert!(Learned::load(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Learned::load(&path), Ok(Learned::default()));
    }
}
