//! What a copied text is: the pilots of Local's member list, one name per
//! line, or of the Fleet window, under their wings and squads, or a d-scan, four fields per line between tabs. Any other text
//! is neither: what's read here may be sent to EVE's public API, so a
//! text that only looks a little like one is refused.

use crate::eve_api::is_pilot_name;
use crate::eve_data::{types, universe};
use std::collections::HashSet;

/// Lines past this many aren't a scan: a system has never held as many.
const MOST: usize = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Copied {
    /// Names, each once, as they were listed.
    Pilots(Vec<String>),
    /// The same of the Fleet window, and its lines, wings and squads too.
    Fleet {
        pilots: Vec<String>,
        lines: Vec<String>,
    },
    DScan(Vec<Entry>),
}

/// A line of a d-scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub type_id: u32,
    pub name: String,
    /// The type as the game wrote it, in the client's language.
    pub type_name: String,
    /// In metres; None where the game gives none ("-").
    pub distance: Option<f64>,
    /// The same as the game wrote it, in the client's language.
    pub away: String,
}

impl Copied {
    /// The pilots, if it's a list of them.
    pub fn pilots(&self) -> Option<&[String]> {
        match self {
            Copied::Pilots(pilots) | Copied::Fleet { pilots, .. } => Some(pilots),
            Copied::DScan(_) => None,
        }
    }

    /// It as the game copies it: only what was read, line by line.
    pub fn text(&self) -> String {
        match self {
            Copied::Pilots(names) => names.join("\n"),
            Copied::Fleet { lines, .. } => lines.join("\n"),
            Copied::DScan(entries) => {
                let line = |e: &Entry| {
                    let Entry {
                        type_id,
                        name,
                        type_name,
                        away,
                        ..
                    } = e;
                    format!("{type_id}\t{name}\t{type_name}\t{away}")
                };
                entries.iter().map(line).collect::<Vec<_>>().join("\n")
            }
        }
    }
}

/// What `text` is, if it's a scan.
pub fn read(text: &str) -> Option<Copied> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .take(MOST + 1)
        .collect();
    if lines.is_empty() || lines.len() > MOST {
        return None;
    }
    if lines[0].contains('\t') {
        let entries: Option<Vec<Entry>> = lines.iter().map(|l| entry(l)).collect();
        return entries.map(Copied::DScan);
    }
    let (headers, names): (Vec<&str>, Vec<&str>) = lines.iter().partition(|l| is_header(l));
    let pilots = pilots(&names)?;
    Some(match headers.is_empty() {
        true => Copied::Pilots(pilots),
        false => Copied::Fleet {
            pilots,
            lines: lines.iter().map(|l| l.trim_end().to_string()).collect(),
        },
    })
}

/// Whether a line of the Fleet window is no pilot's: a wing or a squad with
/// how many are in it, "-Squad 2 (3)" or "Squad 4 (empty)", called what the
/// fleet's boss likes, or "(no commander)". No pilot's name has parentheses.
fn is_header(line: &str) -> bool {
    let line = line.trim();
    let count = |inside: &str| {
        inside == "empty" || (!inside.is_empty() && inside.bytes().all(|b| b.is_ascii_digit()))
    };
    let parts = line.strip_suffix(')').and_then(|l| l.rsplit_once('('));
    line == "(no commander)"
        || parts.is_some_and(|(name, inside)| {
            name.ends_with(' ') && !name.trim_matches([' ', '-']).is_empty() && count(inside)
        })
}

fn pilots(lines: &[&str]) -> Option<Vec<String>> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for name in lines.iter().map(|l| l.trim()) {
        if !is_pilot_name(name) {
            return None;
        }
        if seen.insert(name.to_lowercase()) {
            names.push(name.to_string());
        }
    }
    // A list of modules or systems reads as names too. A pilot may well be
    // called Drake or Jita, but not half of them.
    let things = names.iter().filter(|n| is_thing(n)).count();
    (things * 2 < names.len()).then_some(names)
}

/// Whether the game calls an item or a system that.
fn is_thing(name: &str) -> bool {
    types().is_type_name(name) || universe().find(name).is_some()
}

fn entry(line: &str) -> Option<Entry> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [id, name, type_name, distance] = fields[..] else {
        return None;
    };
    if !id.bytes().all(|b| b.is_ascii_digit()) || type_name.trim().is_empty() {
        return None;
    }
    Some(Entry {
        type_id: id.parse().ok()?,
        name: name.trim().to_string(),
        type_name: type_name.trim().to_string(),
        distance: self::distance(distance)?,
        away: distance.trim().to_string(),
    })
}

/// "12 m", "1,234 km", "14.3 AU" or "-", with the separators and units of
/// the client's language. The outer None: not a distance.
fn distance(text: &str) -> Option<Option<f64>> {
    const AU: f64 = 149_597_870_700.;
    let text = text.trim();
    if text == "-" {
        return Some(None);
    }
    let number_end = text
        .char_indices()
        .rfind(|(_, c)| c.is_ascii_digit())
        .map(|(i, _)| i + 1)?;
    let (number, unit) = text.split_at(number_end);
    let metres = match unit.trim().to_lowercase().as_str() {
        "m" | "м" | "米" => 1.,
        "km" | "км" | "公里" | "千米" => 1000.,
        "au" | "ae" | "ua" | "а.е." | "а. е." | "天文单位" => AU,
        _ => return None,
    };
    let separator = |c: char| matches!(c, ',' | '.' | '\'' | '’') || c.is_whitespace();
    if !number.starts_with(|c: char| c.is_ascii_digit())
        || !number.chars().all(|c| c.is_ascii_digit() || separator(c))
    {
        return None;
    }
    let digits = |s: &str| -> String { s.chars().filter(char::is_ascii_digit).collect() };
    // Only AU have decimals.
    let (whole, part) = match number.rsplit_once(['.', ',']) {
        Some((whole, part)) if metres == AU => (whole, part),
        _ => (number, ""),
    };
    let value: f64 = format!("{}.{}0", digits(whole), digits(part))
        .parse()
        .ok()?;
    Some(Some(value * metres))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Option<Vec<String>> {
        match read(text) {
            Some(Copied::Pilots(names)) => Some(names),
            _ => None,
        }
    }

    #[test]
    fn a_member_list() {
        let list = "Ana Prime\r\nJean-Luc O'Neill\r\n\r\nDrake\r\nana prime\r\n";
        assert_eq!(
            names(list).unwrap(),
            ["Ana Prime", "Jean-Luc O'Neill", "Drake"]
        );
        assert_eq!(names("Ana Prime").unwrap(), ["Ana Prime"]);
    }

    const FLEET: &str = "            Ana Prime
            Bo Second
    -Standing (18)
     (no commander)
        -Squad 2 (3)
         Cy Third
            Di Fourth
            Ed Fifth
        Squad 4 (empty)
        -Logi (new) (2)
         Fa Sixth
            Gu Seventh
    -Mining (4)
     (no commander)
        Squad 27 (empty)
        -Squad 42 (1)
         Ho Eighth
    -AFK (0)
     (no commander)
        Squad 56 (empty)";

    #[test]
    fn the_fleet_window() {
        for text in [FLEET.to_string(), FLEET.replace('\n', "\r\n") + "\r\n"] {
            let fleet = read(&text).unwrap();
            assert_eq!(
                fleet.pilots().unwrap(),
                [
                    "Ana Prime",
                    "Bo Second",
                    "Cy Third",
                    "Di Fourth",
                    "Ed Fifth",
                    "Fa Sixth",
                    "Gu Seventh",
                    "Ho Eighth"
                ]
            );
            // To share it, as it was copied.
            assert_eq!(fleet.text(), FLEET);
        }
        // What's taken for a wing is never a pilot.
        for name in ["Ana (3)", "Ana Prime (empty)", "(no commander)"] {
            assert!(is_header(name) && !is_pilot_name(name), "{name}");
        }
        for text in [
            // Nobody's in it.
            "-Standing (0)\n (no commander)\n    Squad 4 (empty)",
            // Lines that are neither.
            "-Standing (1)\n (no commander)\n  Ana Prime\n  hello, all",
            "-Standing (1)\n (what)\n  Ana Prime",
            "Ana Prime\n(3)",
            "Ana Prime\nf(3)",
            // Modules are no pilots.
            "Hold (2)\nDamage Control II\nWarp Scrambler II",
        ] {
            assert_eq!(read(text), None, "{text:?}");
        }
    }

    #[test]
    fn other_text_is_not_a_scan() {
        for text in [
            "",
            "\n\n",
            "Hello, how are you?",
            "Ana Prime\nhttps://example.com",
            "[ 2026.12.18 12:00:00 ] Ana Prime > hi",
            "[Sabre, Tackle]\nDamage Control II",
            // Modules, ships and systems.
            "Damage Control II\nWarp Scrambler II\nStasis Webifier II",
            "Jita\nAmarr",
            "Sabre",
            // An inventory.
            "Tritanium\t100\tMineral\t\t\t1 m3",
            "587\tRifter\tRifter",
            "let x = 1;\nlet y = 2;",
            // One line that doesn't belong spoils the rest.
            "587\tBob's Rifter\tRifter\t12 km\nhello",
        ] {
            assert_eq!(read(text), None, "{text:?}");
        }
        assert_eq!(read(&"Ana Prime\n".repeat(MOST + 1)), None);
    }

    #[test]
    fn a_d_scan() {
        let text = "587\tBob's Rifter\tRifter\t1,234 km\n\
                    6\tJita - Star\tSun G5\t14.3 AU\n\
                    22456\t*\tSabre\t-\n";
        let Some(Copied::DScan(entries)) = read(text) else {
            panic!("not read")
        };
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].type_id, 587);
        assert_eq!(entries[0].name, "Bob's Rifter");
        assert_eq!(entries[0].distance, Some(1_234_000.));
        assert!((entries[1].distance.unwrap() / 149_597_870_700. - 14.3).abs() < 1e-6);
        assert_eq!(entries[2].distance, None);
        // To share it, as it was copied.
        assert_eq!(read(text).unwrap().text(), text.trim_end());
        let pilots = read("Ana Prime\r\n\r\nBob Prime\r\n").unwrap();
        assert_eq!(pilots.text(), "Ana Prime\nBob Prime");
    }

    #[test]
    fn distances_in_the_clients_language() {
        for (text, metres) in [
            ("0 m", 0.),
            ("950 m", 950.),
            ("1.234 km", 1_234_000.),
            ("1\u{a0}234 km", 1_234_000.),
            ("1 234 км", 1_234_000.),
            ("2 AU", 2. * 149_597_870_700.),
            ("0,5 AE", 0.5 * 149_597_870_700.),
        ] {
            assert_eq!(distance(text), Some(Some(metres)), "{text}");
        }
        for text in ["", "km", "12", "12 miles", "-12 km", "x12 km", "--"] {
            assert_eq!(distance(text), None, "{text}");
        }
    }
}
