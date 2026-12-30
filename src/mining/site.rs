//! One site over several survey scans: whether another scan is of the same
//! one, and what became of its ore. What's gone from one scan to the next
//! and isn't in my logs, others mined.
//!
//! A rock nobody touched has exactly the units it had, and hardly any two
//! have the same: a few of those say that it's the same site. A site that
//! came back has more ore than was left.

use super::price::Prices;
use super::survey::Survey;
use super::tally::{m3, volume, Amount, Kept, Left, Rest, Scan, Summary, Units, Worth};
use super::whole::Whole;
use std::collections::BTreeMap;

/// So many untouched rocks are no accident, and if it isn't known where a
/// scan is from.
const ROCKS: usize = 2;
const ROCKS_ANYWHERE: usize = 3;
/// With fewer left there may be none that nobody touched.
const FEW: usize = 10;
/// Mined less than one in so many of an ore: that it's all there says
/// nothing.
const LITTLE: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// With so many untouched rocks.
    Same(usize),
    /// It's the same as far as anybody can tell: of the few rocks left, each
    /// may be one of those before. Untouched rocks elsewhere say more.
    Fits,
    Another,
    /// The same rocks, but it came back since: that's another.
    Back,
    /// It could be: nothing speaks against it.
    Unsure,
}

/// The ore of a site, by its scans.
#[derive(Debug, Clone, Default)]
pub struct Ledger<'a> {
    pub last: Option<&'a Scan>,
    pub scans: usize,
    /// When the first was copied, and the one before the last.
    pub first: i64,
    pub before: i64,
    at_first: Units,
    /// By the last scan, less what's mined since.
    left: Units,
    mine: Units,
    /// Mined by my characters before the first scan.
    early: Units,
    /// To count from, in place of the first scan.
    whole: Option<&'a Whole>,
    /// Mined by my characters since the last scan.
    since: Units,
    /// Mined by others between the last two.
    pub taken: Units,
}

impl<'a> Ledger<'a> {
    /// `stretches` are a session's, oldest first.
    pub fn of(stretches: &'a [Kept]) -> Self {
        let mut ledger = Ledger::default();
        for kept in stretches {
            ledger.mined(&kept.early);
            for look in &kept.looks {
                ledger.scanned(&look.scan);
                ledger.mined(&look.gone);
            }
            if let Some(scan) = &kept.scan {
                ledger.scanned(scan);
                ledger.mined(&kept.gone);
            }
            // Not of what's left as it's said: who scanned had gone.
            if !std::ptr::eq(kept, &stretches[stretches.len() - 1]) {
                ledger.mined(&kept.later);
            }
        }
        ledger
    }

    /// The same, counted from what the site held when it was full: what was
    /// gone before the first scan others mined, but for what's in my logs.
    pub fn of_whole(stretches: &'a [Kept], whole: &'a Whole) -> Self {
        Ledger {
            whole: Some(whole),
            ..Self::of(stretches)
        }
    }

    fn mined(&mut self, units: &Units) {
        if self.scans == 0 {
            for (ore, n) in units {
                let early = self.early.entry(*ore).or_default();
                *early = early.saturating_add(*n);
            }
        }
        for (ore, n) in units {
            if let Some(left) = self.left.get_mut(ore) {
                *left = left.saturating_sub(*n);
                for units in [&mut self.mine, &mut self.since] {
                    let sum = units.entry(*ore).or_default();
                    *sum = sum.saturating_add(*n);
                }
            }
        }
    }

    fn scanned(&mut self, scan: &'a Scan) {
        let survey = &scan.survey;
        self.before = self.last.map_or(0, |last| last.survey.heard);
        if self.scans == 0 {
            self.first = survey.heard;
        }
        self.scans += 1;
        self.last = Some(scan);
        self.taken.clear();
        self.since.clear();
        for (ore, left) in &mut self.left {
            if survey.closed.contains(ore) {
                continue;
            }
            let now = survey.ores.get(ore).copied().unwrap_or(0);
            let taken = left.saturating_sub(now);
            if taken > 0 {
                self.taken.insert(*ore, taken);
            }
            *left = now;
        }
        for (ore, units) in &survey.ores {
            self.at_first.entry(*ore).or_insert(*units);
            self.left.entry(*ore).or_insert(*units);
        }
    }

    /// Whether `survey`, of `system` if that's known, is of this site.
    /// `ids`: of this one and of where it was copied, as far as they're
    /// known. `later`: it may have come back since.
    pub fn compare(
        &self,
        survey: &Survey,
        system: Option<u32>,
        ids: [Option<&str>; 2],
        later: bool,
    ) -> Verdict {
        let Some(last) = self.last else {
            return Verdict::Another;
        };
        let known = last.system.is_some() && system.is_some();
        if known && last.system != system {
            return Verdict::Another;
        }
        let was = &last.survey;
        let has = |ore: &u32| survey.ores.get(ore).copied().unwrap_or(0);
        // All that was gone is there, whoever took it: since the last scan,
        // or since the first.
        let is_full = |gone: &Units, before: &Units| {
            let before = |ore: &u32| before.get(ore).copied().unwrap_or(0);
            gone.iter()
                .any(|(ore, n)| n.saturating_mul(LITTLE) >= before(ore).max(1))
                && gone.keys().all(|ore| has(ore) >= before(ore))
        };
        let gone = self.at_first.iter().map(|(ore, n)| {
            let left = self.left.get(ore).copied().unwrap_or(0);
            (*ore, n.saturating_sub(left))
        });
        let gone: Units = gone.filter(|(_, n)| *n > 0).collect();
        let is_back = later && (is_full(&self.since, &was.ores) || is_full(&gone, &self.at_first));
        let rocks = untouched(&was.each, &survey.each);
        let all = rocks > 0 && rocks == was.each.len() && rocks == survey.each.len();
        let enough = if known { ROCKS } else { ROCKS_ANYWHERE };
        let enough = rocks >= enough || (all && known);
        match (enough, is_back) {
            (true, true) => return Verdict::Back,
            (false, true) => return Verdict::Another,
            (true, false) => return Verdict::Same(rocks),
            (false, false) => {}
        }
        let grown = (survey.ores.iter()).any(|(ore, n)| {
            let before = was.ores.get(ore).copied().unwrap_or(0);
            *n > before && !was.closed.contains(ore)
        });
        match ids {
            [Some(this), Some(that)] if this != that => Verdict::Another,
            _ if grown => Verdict::Another,
            [Some(_), Some(_)] => Verdict::Same(rocks),
            _ if known && !later && fits(&was.each, survey) => Verdict::Fits,
            _ if known => Verdict::Unsure,
            _ => Verdict::Another,
        }
    }

    /// An estimate, always. None without a scan.
    pub fn left(&self, prices: Prices) -> Option<Left> {
        let scan = self.last?;
        let of = |units: &Units, ore: &u32| units.get(ore).copied().unwrap_or(0);
        // A scan from elsewhere in the site may show more rocks.
        let mut at_first: Units = (self.at_first.iter())
            .map(|(ore, n)| {
                let known = of(&self.left, ore).saturating_add(of(&self.mine, ore));
                (*ore, if self.scans > 1 { known.max(*n) } else { *n })
            })
            .collect();
        for (ore, n) in self.whole.iter().flat_map(|whole| &whole.units) {
            let first = at_first.entry(*ore).or_default();
            *first = (*first).max(*n);
        }
        let parted = self.scans > 1 || self.whole.is_some();
        let others: Units = (at_first.iter())
            .map(|(ore, n)| {
                let mut known = of(&self.left, ore).saturating_add(of(&self.mine, ore));
                if self.whole.is_some() {
                    known = known.saturating_add(of(&self.early, ore));
                }
                (*ore, n.saturating_sub(known))
            })
            .filter(|(_, n)| parted && *n > 0)
            .collect();
        // Those that were gone before the first scan have nothing left.
        let gone = at_first.keys().filter(|ore| !self.left.contains_key(ore));
        let mut ores: Vec<Rest> = (self.left.keys().chain(gone))
            .map(|&ore| {
                let left = m3(ore, of(&self.left, &ore));
                Rest {
                    ore,
                    at_first: m3(ore, of(&at_first, &ore)),
                    left,
                    isk: prices.worth(ore).map(|w| left * w.each_m3),
                    others: m3(ore, of(&others, &ore)),
                }
            })
            .collect();
        ores.sort_by(|a, b| {
            let by = |r: &Rest| (r.isk.unwrap_or(-1.), r.left);
            let (a, b) = (by(a), by(b));
            b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1))
        });
        let closed = scan.survey.closed.iter().copied();
        Some(Left {
            scanned: scan.survey.heard,
            first: self.first,
            is_old: false,
            moved: false,
            at_first: volume(&at_first),
            left: Amount::of(&self.left, prices),
            others: parted.then(|| Amount::of(&others, prices)),
            full: self.whole.map(|whole| Worth {
                amount: Amount::of(&at_first, prices),
                at_least: whole.at_least,
            }),
            ores,
            again: None,
            time: None,
            closed: closed.filter(|ore| !self.left.contains_key(ore)).collect(),
        })
    }
}

/// How many rocks are in both, as they were.
fn untouched(before: &[(u32, u64)], now: &[(u32, u64)]) -> usize {
    let mut there: BTreeMap<(u32, u64), usize> = BTreeMap::new();
    for rock in before {
        *there.entry(*rock).or_default() += 1;
    }
    let mut rocks = 0;
    for rock in now {
        if let Some(left) = there.get_mut(rock).filter(|n| **n > 0) {
            *left -= 1;
            rocks += 1;
        }
    }
    rocks
}

/// Whether few rocks are left in `now`, and each may be one of those before,
/// mined or not: none is bigger, and none is two.
fn fits(before: &[(u32, u64)], now: &Survey) -> bool {
    // How many are in a closed group isn't known.
    if now.each.is_empty() || now.each.len() >= FEW || !now.closed.is_empty() {
        return false;
    }
    let of = |rocks: &[(u32, u64)], ore: u32| {
        let units = rocks.iter().filter(|rock| rock.0 == ore).map(|rock| rock.1);
        let mut units: Vec<u64> = units.collect();
        units.sort_unstable_by(|a, b| b.cmp(a));
        units
    };
    // The biggest that's left was the biggest or bigger, and so on.
    now.ores.keys().all(|ore| {
        let (before, now) = (of(before, *ore), of(&now.each, *ore));
        now.len() <= before.len() && now.iter().zip(&before).all(|(now, was)| now <= was)
    })
}

/// A session from its beginning, with the breaks in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stretches(pub Vec<Kept>);

impl Stretches {
    pub fn scan(&self) -> Option<&Scan> {
        self.0.iter().rev().find_map(|kept| kept.scan.as_ref())
    }

    /// When its first ore came, and its last.
    pub fn mined(&self) -> Option<(i64, i64)> {
        let mut all = self.0.iter().filter_map(Kept::mined);
        let (since, last) = all.next()?;
        Some((since, all.next_back().map_or(last, |(_, last)| last)))
    }

    /// See [`super::tally::sum_up`].
    pub fn summary(&self, prices: Prices) -> Summary {
        super::tally::sum_up(&self.0, prices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{sites, universe};
    use std::collections::HashMap;

    fn ore(name: &str) -> u32 {
        sites().ore(name).unwrap()
    }

    fn system(name: &str) -> Option<u32> {
        Some(universe().systems[universe().find(name).unwrap()].id)
    }

    fn survey(heard: i64, rocks: &[(&str, u64)]) -> Survey {
        let each: Vec<(u32, u64)> = rocks.iter().map(|(name, n)| (ore(name), *n)).collect();
        let mut ores = Units::new();
        for (ore, n) in &each {
            *ores.entry(*ore).or_default() += n;
        }
        Survey {
            heard,
            ores,
            rocks: each.len(),
            each,
            closed: Vec::new(),
        }
    }

    fn units(all: &[(&str, u64)]) -> Units {
        all.iter().map(|(name, n)| (ore(name), *n)).collect()
    }

    fn stretch(survey: Survey, gone: &[(&str, u64)]) -> Kept {
        let mut kept = Kept::default();
        kept.scan = Some(Scan::new(survey, None, system("HED-GP")));
        kept.gone = units(gone);
        kept
    }

    const FIRST: [(&str, u64); 4] = [
        ("Veldspar", 1_000),
        ("Veldspar", 2_000),
        ("Scordite", 500),
        ("Scordite", 700),
    ];

    /// What `next` is after `FIRST`, of which `gone` was mined.
    fn verdict(gone: &[(&str, u64)], next: &[(&str, u64)], ids: [Option<&str>; 2]) -> Verdict {
        let before = [stretch(survey(100, &FIRST), gone)];
        Ledger::of(&before).compare(&survey(9_000, next), system("HED-GP"), ids, true)
    }

    #[test]
    fn untouched_rocks_say_that_it_is_the_same() {
        let mined = [("Veldspar", 1_000)];
        // Two as they were, whatever the IDs say.
        let next = [("Veldspar", 2_000), ("Scordite", 500), ("Scordite", 20)];
        assert_eq!(verdict(&mined, &next, [None; 2]), Verdict::Same(2));
        assert_eq!(
            verdict(&mined, &next, [Some("ABC-123"), Some("DEF-456")]),
            Verdict::Same(2)
        );
        // Also with more rocks in sight.
        let more = [("Veldspar", 2_000), ("Scordite", 500), ("Scordite", 9_000)];
        assert_eq!(verdict(&mined, &more, [None; 2]), Verdict::Same(2));
        // In another system it's another one.
        let before = [stretch(survey(100, &FIRST), &[])];
        let ledger = Ledger::of(&before);
        let next = survey(9_000, &FIRST);
        let there = ledger.compare(&next, system("Jita"), [None; 2], true);
        assert_eq!(there, Verdict::Another);
        // Not known where: more of them have to agree.
        let compare =
            |rocks: &[(&str, u64)]| ledger.compare(&survey(9_000, rocks), None, [None; 2], true);
        assert_eq!(compare(&FIRST), Verdict::Same(4));
        assert_eq!(compare(&FIRST[..2]), Verdict::Another);
    }

    #[test]
    fn a_site_that_came_back_is_another() {
        // What was mined is there again: the others look untouched.
        assert_eq!(
            verdict(&[("Veldspar", 1_000)], &FIRST, [Some("ABC-123"); 2]),
            Verdict::Back
        );
        // A few units say nothing.
        assert_eq!(
            verdict(&[("Veldspar", 10)], &FIRST, [None; 2]),
            Verdict::Same(4)
        );
        // More than was there, and no rock as it was.
        let more = [("Veldspar", 5_000), ("Scordite", 100)];
        assert_eq!(verdict(&[], &more, [None; 2]), Verdict::Another);
        let new = [("Veldspar", 50), ("Mercoxit", 5)];
        assert_eq!(verdict(&[], &new, [None; 2]), Verdict::Another);
    }

    #[test]
    fn without_a_rock_as_it_was_the_id_says() {
        let less = [("Veldspar", 900), ("Scordite", 100)];
        let (a, b) = (Some("ABC-123"), Some("DEF-456"));
        assert_eq!(verdict(&[], &less, [a, a]), Verdict::Same(0));
        assert_eq!(verdict(&[], &less, [a, b]), Verdict::Another);
        assert_eq!(verdict(&[], &less, [a, None]), Verdict::Unsure);
        assert_eq!(verdict(&[], &less, [None, None]), Verdict::Unsure);
    }

    #[test]
    fn the_last_few_rocks_only_have_to_fit() {
        let in_session = |before: &[(&str, u64)], next: Survey, ids| {
            let before = [stretch(survey(100, before), &[])];
            Ledger::of(&before).compare(&next, system("HED-GP"), ids, false)
        };
        let next = |rocks: &[(&str, u64)]| in_session(&FIRST, survey(200, rocks), [None; 2]);
        // Three smaller, then one gone and all smaller, then one left.
        let less = [
            ("Veldspar", 1_000),
            ("Veldspar", 900),
            ("Scordite", 400),
            ("Scordite", 10),
        ];
        assert_eq!(next(&less), Verdict::Fits);
        assert_eq!(next(&less[1..]), Verdict::Fits);
        assert_eq!(next(&less[3..]), Verdict::Fits);
        // Two of one, though there's less ore: it can't be.
        assert_eq!(
            next(&[("Veldspar", 1_100), ("Veldspar", 1_050)]),
            Verdict::Unsure
        );
        let three = [("Scordite", 300), ("Scordite", 200), ("Scordite", 100)];
        assert_eq!(next(&three), Verdict::Unsure);
        // One that's bigger than any was.
        assert_eq!(next(&[("Veldspar", 2_500)]), Verdict::Unsure);
        // A rock or an ore too many is more ore.
        assert_eq!(next(&[("Scordite", 1_300)]), Verdict::Another);
        assert_eq!(next(&[("Mercoxit", 1)]), Verdict::Another);
        // How many there are isn't known.
        let mut closed = survey(200, &less[3..]);
        closed.closed.push(ore("Veldspar"));
        assert_eq!(in_session(&FIRST, closed, [None; 2]), Verdict::Unsure);
        // The IDs say otherwise, or it's not known where.
        let ids = [Some("ABC-123"), Some("DEF-456")];
        let last = || survey(200, &less[3..]);
        assert_eq!(in_session(&FIRST, last(), ids), Verdict::Another);
        let before = [stretch(survey(100, &FIRST), &[])];
        let nowhere = Ledger::of(&before).compare(&last(), None, [None; 2], false);
        assert_eq!(nowhere, Verdict::Another);
        // It may have come back since.
        assert_eq!(verdict(&[], &less[3..], [None; 2]), Verdict::Unsure);
        // Many that changed.
        let (many, smaller) = ([("Veldspar", 500); FEW], [("Veldspar", 400); FEW]);
        let left = |n: usize| in_session(&many, survey(200, &smaller[..n]), [None; 2]);
        assert_eq!(left(FEW), Verdict::Unsure);
        assert_eq!(left(FEW - 1), Verdict::Fits);
    }

    #[test]
    fn two_rocks_alike_are_not_one_twice() {
        let (a, b) = ((1, 5), (1, 6));
        assert_eq!(untouched(&[a, a, b], &[a, a, a]), 2);
        assert_eq!(untouched(&[a], &[a, a]), 1);
        assert_eq!(untouched(&[], &[a]), 0);
    }

    #[test]
    fn what_is_gone_is_mine_or_of_others() {
        let mut again = stretch(survey(9_000, &[("Veldspar", 1_200)]), &[("Veldspar", 200)]);
        // Mined there before scanning again.
        again.early = units(&[("Veldspar", 300), ("Mercoxit", 1)]);
        let stretches = [stretch(survey(100, &FIRST), &[("Veldspar", 1_000)]), again];
        let ledger = Ledger::of(&stretches);
        // 3,000 less 1,000 and 300 is 1,700.
        assert_eq!(
            ledger.taken,
            units(&[("Veldspar", 500), ("Scordite", 1_200)])
        );
        assert_eq!((ledger.first, ledger.before), (100, 100));
        let each = HashMap::new();
        let prices = Prices {
            each: &each,
            terms: Default::default(),
        };
        let left = ledger.left(prices).unwrap();
        let of = |name: &str| *left.ores.iter().find(|r| r.ore == ore(name)).unwrap();
        // Veldspar is 0.1 m³, Scordite 0.15.
        let veldspar = of("Veldspar");
        assert_eq!(
            (veldspar.at_first, veldspar.left, veldspar.others),
            (300., 100., 50.)
        );
        let scordite = of("Scordite");
        assert_eq!((scordite.left, scordite.others), (0., 180.));
        assert_eq!(left.others.unwrap().m3, 230.);
        // One scan doesn't know of others.
        let one = Ledger::of(&stretches[..1]).left(prices).unwrap();
        assert_eq!((one.others, one.at_first), (None, 480.));
    }

    fn whole(units: Units) -> Whole {
        Whole {
            units,
            at_least: false,
        }
    }

    /// In m³: what a full one had, what's left and what others mined, of all
    /// and of `name`.
    fn counted(stretches: &[Kept], whole: &Whole, name: &str) -> [(f64, f64, f64); 2] {
        let each = HashMap::new();
        let prices = Prices {
            each: &each,
            terms: Default::default(),
        };
        let left = Ledger::of_whole(stretches, whole).left(prices).unwrap();
        let one = *left.ores.iter().find(|r| r.ore == ore(name)).unwrap();
        let others = left.others.unwrap().m3;
        assert_eq!(left.full.unwrap().amount.m3, left.at_first);
        [
            (left.at_first, left.left.m3, others),
            (one.at_first, one.left, one.others),
        ]
    }

    #[test]
    fn counted_from_a_full_site() {
        // Veldspar is 0.1 m³, Scordite 0.15 and Pyroxeres 0.3.
        let whole = whole(units(&[
            ("Veldspar", 10_000),
            ("Scordite", 1_200),
            ("Pyroxeres", 1_000),
        ]));
        let first = stretch(survey(100, &FIRST), &[("Veldspar", 1_000)]);
        let once = std::slice::from_ref(&first);
        // 7,000 were gone, 1,000 are mine.
        let [all, veldspar] = counted(once, &whole, "Veldspar");
        assert_eq!(veldspar, (1_000., 200., 700.));
        assert_eq!(all, (1_480., 380., 1_000.));
        // It isn't in the scan.
        assert_eq!(counted(once, &whole, "Pyroxeres")[1], (300., 0., 300.));
        // They went on until the next scan, and so did my characters.
        let mut again = stretch(survey(9_000, &[("Veldspar", 1_200)]), &[("Veldspar", 200)]);
        again.early = units(&[("Veldspar", 300)]);
        let [all, veldspar] = counted(&[first, again], &whole, "Veldspar");
        assert_eq!(veldspar, (1_000., 100., 750.));
        assert_eq!(all, (1_480., 100., 1_230.));
    }

    #[test]
    fn mined_before_the_first_scan_is_not_of_others() {
        let whole = whole(units(&[("Veldspar", 10_000), ("Scordite", 1_200)]));
        let mut first = stretch(survey(100, &FIRST), &[]);
        first.early = units(&[("Veldspar", 4_000), ("Mercoxit", 5)]);
        let count = |kept: &Kept| counted(std::slice::from_ref(kept), &whole, "Veldspar");
        let [_, veldspar] = count(&first);
        assert_eq!(veldspar, (1_000., 300., 300.));
        // More than was there came from another site: nobody else's.
        first.early = units(&[("Veldspar", 50_000)]);
        assert_eq!(count(&first)[1], (1_000., 300., 0.));
    }

    #[test]
    fn a_closed_group_stays_as_it_was_known() {
        let mut next = survey(9_000, &[("Veldspar", 1_000)]);
        next.closed = vec![ore("Scordite")];
        let stretches = [stretch(survey(100, &FIRST), &[]), stretch(next, &[])];
        let ledger = Ledger::of(&stretches);
        assert_eq!(ledger.taken, units(&[("Veldspar", 2_000)]));
        assert_eq!(ledger.left[&ore("Scordite")], 1_200);
    }
}
