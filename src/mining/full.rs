//! What a full site is worth, before anybody scanned it.

use super::book::Site;
use super::price::Prices;
use super::tally::Amount;
use crate::clock::MONTHS;
use crate::eve_data::{contents::Full, sites};
use crate::mining::words::{name, short};
use std::collections::BTreeMap;

/// An ore in all its grades.
#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    /// As it is without a grade.
    pub ore: u32,
    pub name: &'static str,
    pub amount: Amount,
}

/// "Kylixium" of "Kylixium II-Grade".
pub fn ungraded(name: &str) -> &str {
    let graded = name.rsplit_once(' ');
    graded
        .filter(|(_, last)| last.ends_with("-Grade"))
        .map_or(name, |(ore, _)| ore)
}

pub fn amount(full: &Full, prices: Prices) -> Amount {
    Amount::of(full.ores.iter().map(|(ore, n)| (ore, n)), prices)
}

/// The ore, its name, and the units of each grade.
type Grades = (u32, &'static str, Vec<(u32, u64)>);

/// Each ore's grades, as the ore without one; one that's there in a single
/// grade is that.
fn grouped(full: &Full) -> Vec<Grades> {
    let mut all: BTreeMap<&str, Vec<(u32, u64)>> = BTreeMap::new();
    for &(id, units) in &full.ores {
        all.entry(ungraded(name(id))).or_default().push((id, units));
    }
    let one = |(of, ores): (&'static str, Vec<(u32, u64)>)| match ores[..] {
        [(id, _)] => (id, name(id), ores),
        _ => (sites().ore(of).unwrap_or(ores[0].0), of, ores),
    };
    all.into_iter().map(one).collect()
}

/// What's worth most first.
pub fn families(full: &Full, prices: Prices) -> Vec<Family> {
    let mut all: Vec<Family> = (grouped(full).into_iter())
        .map(|(ore, name, ores)| Family {
            ore,
            name,
            amount: Amount::of(ores.iter().map(|(ore, n)| (ore, n)), prices),
        })
        .collect();
    let by = |f: &Family| (f.amount.isk, f.amount.m3);
    all.sort_by(|a, b| {
        let (a, b) = (by(a), by(b));
        b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1))
    });
    all
}

/// The ores of its [`families`], in no order of worth.
pub fn ores(full: &Full) -> Vec<u32> {
    grouped(full).into_iter().map(|(ore, ..)| ore).collect()
}

/// "up to 3.02B": how much of it is left isn't known. "about 58M" if EVE
/// changed its ores since somebody looked. None without prices.
pub fn up_to(full: &Full, amount: &Amount) -> Option<String> {
    let most = if full.is_old() { "about" } else { "up to" };
    (amount.isk > 0.).then(|| format!("{most} {}", short(amount.isk)))
}

/// What a m³ there is worth. Without its contents, what its name says. 0 if
/// it isn't known.
pub fn each_there(site: &Site, prices: Prices) -> f64 {
    let all = match (site.holds, &site.ores[..]) {
        (Some(full), _) => amount(full, prices),
        (None, [ore]) => Amount::of([(ore, &1)], prices),
        _ => return 0.,
    };
    match all.m3 > 0. {
        true => all.isk / all.m3,
        false => 0.,
    }
}

/// When somebody last looked at what it holds: "June 2024".
fn looked(full: &Full) -> Option<String> {
    let mut day = full.looked.split('-');
    let (year, month) = (day.next()?, day.next()?.parse::<usize>().ok()?);
    Some(format!("{} {year}", MONTHS.get(month.checked_sub(1)?)?))
}

/// Whose word it is what it holds, where that matters: "From before Catalyst
/// (June 2024)".
pub fn source(full: &Full) -> Option<String> {
    let looked = looked(full).filter(|_| full.is_old())?;
    Some(format!("From before Catalyst ({looked})"))
}

/// The same with what that means, for a tooltip.
pub fn from(full: &Full) -> String {
    match looked(full) {
        Some(_) if full.is_old() => "From before the Catalyst expansion: EVE changed many ore \
                                     sites since, and it may hold something else now."
            .into(),
        Some(looked) => format!("Its amounts are of {looked}."),
        None => String::new(),
    }
}

/// "232 ISK per m³".
pub fn each_m3(amount: &Amount) -> Option<String> {
    let each = amount.isk / amount.m3.max(1.);
    (each > 0.).then(|| format!("{} ISK per m³", short(each)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::contents;
    use std::collections::HashMap;

    #[test]
    fn worth_of_a_full_one() {
        let full = contents().of("Mexallon Prospecting Array 3").unwrap();
        let ore = |name| sites().ore(name).unwrap();
        let each = HashMap::from([(ore("Gneiss"), 1_000.), (ore("Kylixium"), 120.)]);
        let prices = Prices {
            each: &each,
            terms: Default::default(),
        };
        let all = families(full, prices);
        let names: Vec<&str> = all.iter().map(|f| f.name).collect();
        assert_eq!(names, ["Kylixium", "Gneiss", "Plagioclase", "Jaspet"]);
        assert_eq!(all.len(), ores(full).len());
        assert_eq!(all[0].amount.m3.round(), 10_399_999.);
        let whole = amount(full, prices);
        // 4,062,500 at 120, and 65,000 at 1,000.
        assert_eq!(whole.isk.round(), 552_500_000.);
        assert_eq!(up_to(full, &whole).as_deref(), Some("up to 552M"));
        assert_eq!(each_m3(&whole).as_deref(), Some("43 ISK per m³"));
        let belt = contents().of("Pristine White Glaze Belt").unwrap();
        let belt = families(belt, prices);
        assert!(belt.iter().any(|f| f.name == "White Glaze IV-Grade"));
        let none = HashMap::new();
        let none = Prices {
            each: &none,
            ..prices
        };
        assert_eq!(up_to(full, &amount(full, none)), None);
        let old = contents().of("Small Arkonor and Bistot Deposit").unwrap();
        let each = HashMap::from([(ore("Arkonor"), 1_000.)]);
        let prices = Prices {
            each: &each,
            ..prices
        };
        let worth = up_to(old, &amount(old, prices));
        assert_eq!(worth.as_deref(), Some("about 7.0M"));
        assert!(from(old).starts_with("From before the Catalyst expansion: "));
        assert_eq!(source(old).unwrap(), "From before Catalyst (June 2024)");
        assert_eq!(source(full), None);
        assert_eq!(from(full), "Its amounts are of December 2026.");
    }
}
