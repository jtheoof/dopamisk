//! A survey scan, copied from its window: a line for each rock, with its
//! ore, units, volume, value and distance between tabs. Rocks are in groups
//! by their ore, and a group's title is a line with nothing but the ore:
//!
//! ```text
//! Veldspar
//! Veldspar    12,000    1,200 m3    150,000.00 ISK    8,120 m
//! Veldspar    9,000    900 m3    -    21 km
//! ```
//!
//! It's taken as a whole or not at all, and only in English, as the logs.

use crate::eve_data::sites;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Survey {
    /// Unix time: when it was copied.
    pub heard: i64,
    /// Units left of each ore, by its type.
    pub ores: BTreeMap<u32, u64>,
    pub rocks: usize,
    /// Each rock's ore and units. None in an old file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub each: Vec<(u32, u64)>,
    /// Ores with a title and no rock: probably a closed group, so what's
    /// left of them isn't known.
    pub closed: Vec<u32>,
}

pub fn read(lines: &[&str], heard: i64) -> Option<Survey> {
    let mut survey = Survey {
        heard,
        ores: BTreeMap::new(),
        rocks: 0,
        each: Vec::new(),
        closed: Vec::new(),
    };
    for line in lines {
        let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        match fields[..] {
            [title] => survey.closed.push(sites().ore(title)?),
            [ore, n, volume, value, distance] => {
                let n = units(n)?;
                if !is_volume(volume) || !is_value(value) || !is_distance(distance) {
                    return None;
                }
                let ore = sites().ore(ore)?;
                let left = survey.ores.entry(ore).or_default();
                *left = left.saturating_add(n);
                survey.rocks += 1;
                survey.each.push((ore, n));
            }
            _ => return None,
        }
    }
    survey.closed.retain(|ore| !survey.ores.contains_key(ore));
    survey.closed.sort_unstable();
    survey.closed.dedup();
    (survey.rocks > 0).then_some(survey)
}

/// A whole number: "142,512", with the separators of any region.
pub fn units(text: &str) -> Option<u64> {
    let text = text.trim();
    let separator = |c: char| matches!(c, ',' | '.' | '\'' | '’') || c.is_whitespace();
    let digits: String = text.chars().filter(|c| !separator(*c)).collect();
    let whole = text.starts_with(|c: char| c.is_ascii_digit())
        && text.ends_with(|c: char| c.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit());
    whole.then(|| digits.parse().ok())?
}

fn is_volume(text: &str) -> bool {
    let text = text.trim();
    let number = text.strip_suffix("m3").or_else(|| text.strip_suffix("m³"));
    number.is_some_and(|n| units(n).is_some())
}

fn is_value(text: &str) -> bool {
    let text = text.trim();
    text == "-" || text.strip_suffix("ISK").is_some_and(|n| units(n).is_some())
}

fn is_distance(text: &str) -> bool {
    let text = text.trim();
    let number = text.strip_suffix("km").or_else(|| text.strip_suffix('m'));
    text == "-" || number.is_some_and(|n| units(n).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCAN: &str = "Veldspar II-Grade\t5,000\t500 m3\t-\t4,075 m\n\
                        Veldspar\n\
                        Veldspar\t12,000\t1,200 m3\t150,000.00 ISK\t8,120 m\n\
                        Veldspar\t9,000\t900 m3\t-\t21 km\n\
                        Mercoxit";

    fn scan(text: &str) -> Option<Survey> {
        read(&text.lines().collect::<Vec<_>>(), 7)
    }

    #[test]
    fn rocks_by_ore() {
        let ore = |name| sites().ore(name).unwrap();
        for text in [SCAN.to_string(), SCAN.replace('\n', "\r\n") + "\r\n"] {
            let scan = scan(&text).unwrap();
            assert_eq!(scan.ores[&ore("Veldspar")], 21_000);
            assert_eq!(scan.ores[&ore("Veldspar II-Grade")], 5_000);
            assert_eq!((scan.ores.len(), scan.rocks, scan.heard), (2, 3, 7));
            // Its title is there, and none of its rocks.
            assert_eq!(scan.closed, [ore("Mercoxit")]);
        }
    }

    #[test]
    fn all_of_it_or_none() {
        for text in [
            "Veldspar",
            "Veldspar\t12,000",
            "Veldspar\tmany\t1,200 m3\t-\t8 km",
            "Veldspar\t12,000\t1,200 m3\t-\tHED-GP",
            "Veldspar\t12,000\tAsteroid\t-\t8 km",
            "Rifter\t1\t27,289 m3\t-\t8 km",
            "Veldspar\t12,000\t1,200 m3\t-\t8 km\nAna Prime",
            "Veldspar\t12,000\t1,200 m3\t-\t8 km\t9",
        ] {
            assert_eq!(scan(text), None, "{text:?}");
        }
    }

    #[test]
    fn numbers() {
        for (text, n) in [
            ("132", Some(132)),
            ("142,512", Some(142_512)),
            ("142.512", Some(142_512)),
            ("142\u{202f}512", Some(142_512)),
            ("", None),
            ("-5", None),
            ("5 units", None),
            ("99999999999999999999999", None),
        ] {
            assert_eq!(units(text), n, "{text:?}");
        }
    }
}
