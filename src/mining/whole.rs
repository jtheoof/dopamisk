//! What a session's site held when it was full, to count from: its first scan
//! may be of what others left.

use super::tally::{Kept, Scan, Units};
use crate::eve_data::contents::{Full, Known, FULL};

#[derive(Debug, Clone, PartialEq)]
pub struct Whole {
    /// Without the ores that were in a closed group in every scan: how much
    /// of them is left isn't known.
    pub units: Units,
    /// A full one may have more.
    pub at_least: bool,
}

impl Whole {
    /// None where `full` doesn't fit the scans, or isn't sure enough to say
    /// that something is gone. `stretches` are a session's, oldest first.
    pub fn of(full: &Full, stretches: &[Kept]) -> Option<Self> {
        let scans: Vec<Scan> = stretches.iter().flat_map(Kept::scans).collect();
        let first = &scans.first()?.survey;
        let mut units: Units = full.ores.iter().copied().collect();
        let fits = |scan: &Scan| {
            let mut ores = scan.survey.ores.iter();
            ores.all(|(ore, n)| units.get(ore).is_some_and(|full| n <= full))
        };
        if !scans.iter().all(fits) {
            return None;
        }
        let same = first
            .ores
            .iter()
            .filter(|(ore, n)| units.get(ore) == Some(n));
        // EVE changed many sites since: some of its ores have to be as they were.
        if full.is_old() && same.count() < FULL {
            return None;
        }
        units.retain(|ore, _| !scans.iter().all(|scan| scan.survey.closed.contains(ore)));
        let at_least = full.known == Known::AtLeast;
        // It may be known from this very scan.
        let more = |(ore, n): (&u32, &u64)| first.ores.get(ore).is_none_or(|had| n > had);
        if at_least && !units.iter().any(more) {
            return None;
        }
        Some(Whole { units, at_least })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{contents, sites};
    use crate::mining::survey::Survey;

    fn ore(name: &str) -> u32 {
        sites().ore(name).unwrap()
    }

    fn scanned(ores: Units, closed: &[&str]) -> Kept {
        let survey = Survey {
            heard: 1_800_000_000,
            rocks: ores.len(),
            ores,
            each: Vec::new(),
            closed: closed.iter().map(|name| ore(name)).collect(),
        };
        let mut kept = Kept::default();
        kept.scanned(Scan::new(survey, None, None));
        kept
    }

    fn site(name: &str) -> (Full, Units) {
        let full = Full::clone(contents().of(name).unwrap());
        let units = full.ores.iter().copied().collect();
        (full, units)
    }

    #[test]
    fn a_new_table_counts_however_little_is_left() {
        let (full, units) = site("Large Kylixium Deposit");
        let few = Units::from([(ore("Kylixium"), 9)]);
        let whole = Whole::of(&full, &[scanned(few, &[])]).unwrap();
        assert_eq!((whole.units, whole.at_least), (units, false));
        assert_eq!(Whole::of(&full, &[]), None, "no scan");
    }

    #[test]
    fn more_than_a_full_one_has_is_another() {
        let (full, mut units) = site("Large Kylixium Deposit");
        let was = scanned(units.clone(), &[]);
        *units.get_mut(&ore("Gneiss")).unwrap() += 1;
        assert_eq!(Whole::of(&full, &[scanned(units, &[])]), None);
        let other = Units::from([(ore("Arkonor"), 1)]);
        assert_eq!(Whole::of(&full, &[was, scanned(other, &[])]), None);
    }

    #[test]
    fn an_old_table_needs_ores_as_they_were() {
        let (full, units) = site("Kylixium Deposit");
        assert!(full.is_old());
        let with = |same: usize| {
            let left = units.iter().enumerate();
            let left = left.map(|(i, (ore, n))| (*ore, if i < same { *n } else { n / 2 }));
            Whole::of(&full, &[scanned(left.collect(), &[])])
        };
        assert_eq!(with(2), None);
        assert!(with(3).is_some());
    }

    #[test]
    fn at_least_says_something_only_with_more_than_this_scan() {
        let (table, units) = site("Large Kylixium Deposit");
        let full = Full {
            known: Known::AtLeast,
            ..table
        };
        assert_eq!(Whole::of(&full, &[scanned(units.clone(), &[])]), None);
        let mut less = units;
        less.remove(&ore("Jaspet"));
        // Closed, it's not known to be more.
        let closed = scanned(less.clone(), &["Jaspet"]);
        assert_eq!(Whole::of(&full, &[closed]), None);
        assert!(Whole::of(&full, &[scanned(less, &[])]).unwrap().at_least);
    }

    #[test]
    fn a_closed_group_is_not_known_until_a_scan_has_it_open() {
        let (full, mut units) = site("Large Kylixium Deposit");
        let jaspet = ore("Jaspet");
        units.remove(&jaspet);
        let closed = scanned(units.clone(), &["Jaspet"]);
        let has = |all: &[Kept]| Whole::of(&full, all).unwrap().units.contains_key(&jaspet);
        assert!(!has(std::slice::from_ref(&closed)));
        assert!(has(&[closed, scanned(units, &[])]));
    }
}
