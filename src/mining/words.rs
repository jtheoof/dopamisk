//! What's said of a session: words and rounded numbers, made from the
//! tally's. It's drawn again only if one of these changed.

use crate::clock::ago;
use crate::eve_data::types;
use crate::mining::full::each_m3;
use crate::mining::tally::{Again, Amount, Left, Summary};

#[derive(Debug, Clone, PartialEq)]
pub struct Says {
    pub head: Head,
    /// That another scan would help, and why.
    pub again: Option<String>,
    pub rate: Option<Rate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// How much is left, in percent. None without a scan.
    pub left: Option<u32>,
    /// The scan is old, or of where they were.
    pub is_old: bool,
    pub title: &'static str,
    /// The one large number, and what else there is to it.
    pub large: String,
    /// "of 2.9B ISK": what a full site holds, if it's counted from that.
    pub of: Option<String>,
    pub small: String,
    /// What a m³ of what's left is worth.
    pub each: Option<String>,
    /// Until there's nothing left.
    pub time: Option<String>,
    /// Of the scan, or of what was mined.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rate {
    pub m3: String,
    pub isk: Option<String>,
}

impl Says {
    /// None if there's nothing to say.
    pub fn new(summary: &Summary, now: i64) -> Option<Says> {
        if summary.left.is_none() && summary.since.is_none() {
            return None;
        }
        let head = match &summary.left {
            Some(left) => of_scan(left, now),
            None => of_mined(summary, now),
        };
        let again = summary.left.as_ref().and_then(|l| l.again);
        let again = again.map(|again| match again {
            Again::Warped => "Fleet warped. Scan again?".to_string(),
            Again::New(ore) => format!("{} isn't in this scan. Scan again?", name(ore)),
        });
        Some(Says {
            head,
            again,
            rate: summary.rate.map(|r| Rate {
                m3: format!("{} m³/h", pace(r.m3, r.is_early)),
                isk: (r.isk > 0.).then(|| format!("{} ISK/h", pace(r.isk, r.is_early))),
            }),
        })
    }
}

/// Of an hour: about, in the first minutes.
pub fn pace(n: f64, is_early: bool) -> String {
    let about = if is_early { "~" } else { "" };
    format!("{about}{}", rough(n))
}

/// "in 3m", until a pace is known.
pub fn soon(secs: i64) -> String {
    format!("in {}m", ((secs + 59) / 60).max(1))
}

/// Its grade, "III", if it has one: EVE's picture is the same for all.
pub fn grade(name: &str) -> Option<&'static str> {
    let is = |g: &&str| name.ends_with(&format!(" {g}-Grade"));
    ["II", "III", "IV"].into_iter().find(is)
}

pub fn name(ore: u32) -> &'static str {
    types().get(ore).map_or("", |t| t.name.as_str())
}

/// Never 0 or 100 while it's only near them.
pub fn percent(part: f64, whole: f64) -> u32 {
    let share = part / whole.max(f64::MIN_POSITIVE) * 100.;
    match share {
        s if s <= 0. => 0,
        s if s >= 100. => 100,
        s => (s.round() as u32).clamp(1, 99),
    }
}

/// What's worth something first, or else how much there is.
fn amounts(amount: &Amount, about: &str) -> (String, String) {
    let m3 = format!("{about}{} m³", short(amount.m3));
    match amount.isk > 0. {
        true => (format!("{about}{} ISK", short(amount.isk)), m3),
        false => (m3, String::new()),
    }
}

/// How long ago, and whether that's still of use.
pub fn scanned(left: &Left, now: i64) -> String {
    let age = ago(now - left.scanned);
    match (left.moved, left.is_old) {
        (true, _) => format!("Left the system, scanned {age} ago"),
        (_, true) => format!("Old scan, {age} ago"),
        _ => format!("scanned {age} ago"),
    }
}

fn of_scan(left: &Left, now: i64) -> Head {
    let (mut large, mut small) = amounts(&left.left, "~");
    let of = left.full.as_ref().map(|full| {
        let of = if full.at_least { "of at least" } else { "of" };
        // In the same unit, also with nothing left of it.
        let (all, _) = amounts(&full.amount, "");
        large = match full.amount.isk > 0. {
            true => format!("~{}", short(left.left.isk)),
            false => format!("~{}", short(left.left.m3)),
        };
        if full.amount.isk > 0. {
            small = format!("~{} m³", short(left.left.m3));
        }
        format!("{of} {all}")
    });
    let without = match left.closed[..] {
        _ if left.moved => String::new(),
        [] => String::new(),
        [ore] => format!(", without {}", name(ore)),
        _ => format!(", without {} ores", left.closed.len()),
    };
    let note = scanned(left, now) + &without;
    Head {
        left: Some(percent(left.left.m3, left.at_first)),
        is_old: left.is_old,
        title: "Ore Left",
        large,
        of,
        small,
        each: each_m3(&left.left),
        time: left.time.map(|secs| format!("~{}", about(secs))),
        note,
    }
}

fn of_mined(summary: &Summary, now: i64) -> Head {
    let (large, small) = amounts(&summary.gathered, "");
    let since = summary
        .since
        .map_or(0, |since| now - since - summary.breaks);
    let lost = match summary.residue >= 1. {
        true => format!("{} m³ residue", short(summary.residue)),
        false => String::new(),
    };
    let small = [small, lost];
    let small: Vec<String> = small.into_iter().filter(|s| !s.is_empty()).collect();
    Head {
        left: None,
        is_old: false,
        title: "Mined",
        large,
        of: None,
        small: small.join(", "),
        each: None,
        time: (since >= 60).then(|| ago(since - since % 60)),
        note: "Copy a survey scan to see what's left".into(),
    }
}

/// In minutes, and in five from an hour on: it's an estimate.
pub fn about(secs: i64) -> String {
    match secs {
        ..60 => "1m".into(),
        s @ ..3600 => ago(s),
        s => ago((s + 150) / 300 * 300),
    }
}

/// "9.4k", "310k", "1.36M".
pub fn short(n: f64) -> String {
    let (n, unit, digits) = match n {
        n if n >= 999.5e9 => (n / 1e12, "T", 2),
        n if n >= 999.5e6 => (n / 1e9, "B", 2),
        n if n >= 999.5e3 => (n / 1e6, "M", 2),
        n if n >= 999.5 => (n / 1e3, "k", 1),
        n => (n, "", 0),
    };
    if n >= 9.995 || digits == 0 {
        return format!("{n:.0}{unit}");
    }
    let says = format!("{n:.digits$}");
    // "8.6M", and not "8.60M".
    let says = says
        .strip_suffix('0')
        .filter(|_| digits > 1)
        .unwrap_or(&says);
    format!("{says}{unit}")
}

/// The same, to two digits: a pace changes every second.
pub fn rough(n: f64) -> String {
    let step = 10f64.powf(n.max(1.).log10().floor() - 1.);
    short((n / step).round() * step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites;
    use crate::mining::tally::{Rate as Pace, Rest};
    use std::collections::BTreeMap;

    const NOW: i64 = 1_800_000_000;

    fn id(name: &str) -> u32 {
        sites().ore(name).unwrap()
    }

    fn amount(m3: f64, isk: f64) -> Amount {
        Amount {
            m3,
            isk,
            unpriced: BTreeMap::new(),
        }
    }

    fn left() -> Left {
        let rest = |name, left, isk| Rest {
            ore: id(name),
            at_first: 1_000_000.,
            left,
            isk,
            others: 0.,
        };
        Left {
            first: 0,
            others: None,
            full: None,
            scanned: NOW - 41 * 60,
            is_old: false,
            moved: false,
            at_first: 6_000_000.,
            left: amount(1_360_000., 218e6),
            ores: vec![
                rest("Ueganite III-Grade", 620_000., Some(118e6)),
                rest("Arkonor", 310_000., Some(64e6)),
                rest("Mercoxit", 180_000., Some(22e6)),
                rest("Bistot", 140_000., None),
                rest("Veldspar", 70_000., None),
                rest("Scordite", 40_000., None),
            ],
            again: None,
            time: Some(4_500),
            closed: Vec::new(),
        }
    }

    fn summary(left: Option<Left>) -> Summary {
        Summary {
            breaks: 0,
            since: Some(NOW - 2_500),
            gathered: amount(9_440., 0.),
            by_ore: BTreeMap::new(),
            residue: 200.,
            rate: Some(Pace {
                is_early: false,
                m3: 628_318.,
                isk: 98_765_432.,
            }),
            miners: Vec::new(),
            left,
        }
    }

    fn says(left: Option<Left>) -> Says {
        Says::new(&summary(left), NOW).unwrap()
    }

    #[test]
    fn what_is_left() {
        let says = says(Some(left()));
        let head = &says.head;
        assert_eq!((head.left, head.is_old), (Some(23), false));
        assert_eq!((&*head.large, &*head.small), ("~218M ISK", "~1.36M m³"));
        assert_eq!(head.time.as_deref(), Some("~1h 15m"));
        assert_eq!(head.note, "scanned 41m ago");
        let rate = says.rate.as_ref().unwrap();
        assert_eq!(rate.m3, "630k m³/h");
        assert_eq!(rate.isk.as_deref(), Some("99M ISK/h"));
    }

    #[test]
    fn what_is_left_of_a_full_site() {
        let head = |change: &dyn Fn(&mut Left)| {
            let mut left = left();
            left.full = Some(crate::mining::tally::Worth {
                amount: amount(13_000_000., 2.9e9),
                at_least: false,
            });
            change(&mut left);
            let head = says(Some(left)).head;
            (head.large, head.of.unwrap(), head.small)
        };
        let (large, of, small) = head(&|_| {});
        let says = (&*large, &*of, &*small);
        assert_eq!(says, ("~218M", "of 2.9B ISK", "~1.36M m³"));
        let (large, of, ..) = head(&|l| l.left = amount(0., 0.));
        assert_eq!((&*large, &*of), ("~0", "of 2.9B ISK"));
        let (large, of, small) = head(&|l| {
            l.left.isk = 0.;
            let full = l.full.as_mut().unwrap();
            (full.amount.isk, full.at_least) = (0., true);
        });
        let says = (&*large, &*of, &*small);
        assert_eq!(says, ("~1.36M", "of at least 13M m³", ""));
    }

    #[test]
    fn a_scan_that_is_not_of_now() {
        let note = |change: &dyn Fn(&mut Left)| {
            let mut left = left();
            change(&mut left);
            let says = says(Some(left));
            (says.head.note, says.again)
        };
        assert_eq!(
            note(&|l| (l.is_old, l.scanned) = (true, NOW - 7_800)).0,
            "Old scan, 2h 10m ago"
        );
        assert_eq!(
            note(&|l| (l.is_old, l.moved) = (true, true)).0,
            "Left the system, scanned 41m ago"
        );
        assert_eq!(
            note(&|l| l.closed = vec![id("Mercoxit")]).0,
            "scanned 41m ago, without Mercoxit"
        );
        assert_eq!(
            note(&|l| l.again = Some(Again::New(id("Bistot")))).1,
            Some("Bistot isn't in this scan. Scan again?".into())
        );
        assert_eq!(
            note(&|l| l.again = Some(Again::Warped)).1,
            Some("Fleet warped. Scan again?".into())
        );
    }

    #[test]
    fn what_was_mined_before_a_scan() {
        let head = says(None).head;
        assert_eq!((head.left, &*head.large), (None, "9.4k m³"));
        assert_eq!(head.small, "200 m³ residue");
        assert_eq!(head.time.as_deref(), Some("41m"));
        let nothing = Summary {
            since: None,
            ..summary(None)
        };
        assert_eq!(Says::new(&nothing, NOW), None);
    }

    #[test]
    fn numbers_in_a_few_letters() {
        for (n, says) in [
            (0., "0"),
            (812., "812"),
            (9_440., "9.4k"),
            (310_000., "310k"),
            (999_700., "1.0M"),
            (8_600_000., "8.6M"),
            (22_400_000., "22M"),
            (1.364e9, "1.36B"),
        ] {
            assert_eq!(short(n), says);
        }
        assert_eq!(rough(314_159.), "310k");
        assert_eq!(rough(0.), "0");
        assert_eq!((percent(0.2, 100.), percent(99.9, 100.)), (1, 99));
        assert_eq!((about(20), about(3_000)), ("1m".into(), "50m".into()));
    }
}
