//! The places to mine, by the names the game gives them in any of its
//! languages, from `assets/eve/sites.json`: ore anomalies, hidden belts, ice
//! belts and the hub upgrades that bring them. Gas isn't in CCP's data, nor
//! are the names websites make up, so what's mined there tells those.

use super::types::Types;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

const JSON: &str = include_str!("../../assets/eve/sites.json");

/// Category and groups, as in the game's data.
const ASTEROID: u32 = 25;
const ICE: u32 = 465;
const GAS: u32 = 711;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Ore,
    Ice,
    /// Ore too, but it takes other lasers.
    Mercoxit,
    Gas,
}

/// A place to mine, as it's called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// In English if the game has it, or else as it was written.
    pub name: String,
    pub kind: Kind,
    /// The game has a place or an upgrade of that name.
    pub known: bool,
}

#[derive(Deserialize)]
struct File {
    sites: Vec<(Kind, String, Vec<String>)>,
}

pub struct Sites {
    /// As [`key`] makes them, in every language, to the English name.
    names: HashMap<String, (String, Kind)>,
    /// What's mined, as [`key`] makes them.
    mined: Vec<(String, Kind)>,
}

/// In bytes. The game's names are half as long; what's longer is no name,
/// and strangers may have written it.
const LONGEST: usize = 200;

/// Gas sites, which are in none of CCP's data: the last word of the names
/// the game has for them.
const GAS_SITES: [&str; 2] = ["reservoir", "nebula"];

/// Lowercase words with one space between, and no punctuation.
pub fn key(name: &str) -> String {
    let name = name.to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// Whether `words` are in `text`, as whole words. Both from [`key`].
pub fn has_words(text: &str, words: &str) -> bool {
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(' ');
    let starts = |at: usize| at == 0 || text[..at].ends_with(' ');
    !words.is_empty()
        && text
            .match_indices(words)
            .any(|(at, _)| starts(at) && ends(&text[at + words.len()..]))
}

impl Sites {
    pub(super) fn load(types: &Types) -> Result<Self, String> {
        let file: File =
            serde_json::from_str(JSON).map_err(|e| format!("site data doesn't parse: {e}"))?;
        let mut names = HashMap::new();
        for (kind, name, others) in file.sites {
            let kind = match kind {
                Kind::Ore if key(&name).contains("mercoxit") => Kind::Mercoxit,
                kind => kind,
            };
            for other in others {
                names
                    .entry(key(&other))
                    .or_insert_with(|| (name.clone(), kind));
            }
            names.insert(key(&name), (name, kind));
        }
        let mut mined: Vec<(String, Kind)> = Vec::new();
        for t in types.all() {
            let Some(group) = types.group_of(t.id) else {
                continue;
            };
            let name = key(&t.name);
            if t.name.starts_with("Compressed") {
                continue;
            } else if group.id == ICE {
                mined.push((name, Kind::Ice));
            } else if group.id == GAS {
                mined.push((name, Kind::Gas));
            } else if group.category == ASTEROID {
                let mercoxit = group.name == "Mercoxit";
                mined.push((name, if mercoxit { Kind::Mercoxit } else { Kind::Ore }));
            }
        }
        mined.sort();
        mined.dedup();
        Ok(Sites { names, mined })
    }

    /// The place to mine that `text` is the name of. One the game doesn't
    /// have counts if it names what's mined there, as "Ice Belt: Blue
    /// Ice" does.
    pub fn find(&self, text: &str) -> Option<Named> {
        let text = text.trim();
        if text.len() > LONGEST {
            return None;
        }
        let key = key(text);
        let known = |key: &str| {
            let (name, kind) = self.names.get(key)?.clone();
            Some(Named {
                name,
                kind,
                known: true,
            })
        };
        if let Some(named) = known(&key) {
            return Some(named);
        }
        // "Ice Belt: Blue Ice" is the Blue Ice Belt.
        let ice_belt = has_words(&key, "ice belt");
        if ice_belt {
            let what = key.replace("ice belt", " ");
            let what: Vec<&str> = what.split_whitespace().collect();
            if let Some(named) = known(&format!("{} belt", what.join(" "))) {
                return Some(named);
            }
        }
        let gas = key.split(' ').next_back();
        let gas = gas.is_some_and(|last| GAS_SITES.contains(&last)) && key.contains(' ');
        let kind = if ice_belt || has_words(&key, "ice field") {
            Kind::Ice
        } else if gas {
            Kind::Gas
        } else {
            // Sorted, and a space comes before any letter: those whose first
            // word is one of its words are side by side.
            let mut kinds: Vec<Kind> = Vec::new();
            let words: BTreeSet<&str> = key.split(' ').filter(|w| !w.is_empty()).collect();
            for word in words {
                let from = self.mined.partition_point(|(what, _)| what.as_str() < word);
                let first = |what: &str| what.split(' ').next() == Some(word);
                let here = self.mined[from..]
                    .iter()
                    .take_while(|(what, _)| first(what));
                let here = here.filter(|(what, _)| has_words(&key, what));
                kinds.extend(here.map(|&(_, kind)| kind));
            }
            kinds.sort();
            kinds.dedup();
            match kinds[..] {
                [] => return None,
                [one] => one,
                _ => Kind::Ore,
            }
        };
        Some(Named {
            name: text.split_whitespace().collect::<Vec<_>>().join(" "),
            kind,
            known: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites;

    fn find(text: &str) -> Option<(String, Kind, bool)> {
        sites().find(text).map(|n| (n.name, n.kind, n.known))
    }

    fn known(name: &str, kind: Kind) -> Option<(String, Kind, bool)> {
        Some((name.to_string(), kind, true))
    }

    /// The quick way finds what trying each of them would.
    #[test]
    fn all_that_is_mined_is_found() {
        for (what, kind) in &sites().mined {
            let found = sites().find(&format!("Some {what} here")).unwrap();
            let all = sites().mined.iter().filter(|(w, _)| has_words(what, w));
            let one = all.map(|(_, k)| *k).collect::<BTreeSet<_>>().len() == 1;
            assert!(found.kind == *kind || !one, "{what}");
        }
    }

    #[test]
    fn what_is_too_long_is_no_name() {
        let longest = sites().names.keys().map(String::len).max().unwrap();
        assert!(longest < LONGEST / 2 + 10, "{longest}");
        assert!(sites().find(&"b ".repeat(LONGEST / 2 - 1)).is_none());
        assert!(sites()
            .find(&format!("Veldspar {}", "b ".repeat(LONGEST)))
            .is_none());
    }

    #[test]
    fn sites_by_name_in_any_language() {
        for (text, name, kind) in [
            (
                "Large Ueganite Deposit",
                "Large Ueganite Deposit",
                Kind::Ore,
            ),
            (
                " large  mercoxit deposit ",
                "Large Mercoxit Deposit",
                Kind::Mercoxit,
            ),
            (
                "Petit gisement de bistot",
                "Small Bistot Deposit",
                Kind::Ore,
            ),
            ("蓝冰带", "Blue Ice Belt", Kind::Ice),
            (
                "Module de prospection d'isogène 3",
                "Isogen Prospecting Array 3",
                Kind::Ore,
            ),
            (
                "Isogen Prospecting Array 3",
                "Isogen Prospecting Array 3",
                Kind::Ore,
            ),
            // Names of websites' own.
            ("Ice Belt: Blue Ice", "Blue Ice Belt", Kind::Ice),
            ("Ice Belt: Thick Blue Ice", "Thick Blue Ice Belt", Kind::Ice),
        ] {
            assert_eq!(find(text), known(name, kind), "{text}");
        }
    }

    #[test]
    fn others_by_what_is_mined_there() {
        for (text, kind) in [
            ("Mercoxit (big)", Kind::Mercoxit),
            ("Ice Belt", Kind::Ice),
            ("Glare Crust anomaly", Kind::Ice),
            ("Arkonor + Mercoxit", Kind::Ore),
            ("Vital Core Reservoir", Kind::Gas),
        ] {
            assert_eq!(find(text), Some((text.to_string(), kind, false)), "{text}");
        }
    }

    #[test]
    fn other_text_is_no_site() {
        for text in [
            "",
            "-",
            "Jita",
            "Mined Out",
            "Available",
            "Guristas Haven",
            "Minor Threat Detection Array 1",
            "Reservoir",
            "Ice",
            "Veldsparring",
            "600 min",
        ] {
            assert_eq!(find(text), None, "{text:?}");
        }
    }

    /// Guards an update made with `scripts/eve-data.py`.
    #[test]
    fn has_every_kind_of_site() {
        let sites = sites();
        let count = |kind| {
            let names = sites.names.values().filter(|(_, k)| *k == kind);
            names
                .map(|(name, _)| name)
                .collect::<std::collections::HashSet<_>>()
                .len()
        };
        // 108 ore anomalies and arrays in December 2026.
        assert!(count(Kind::Ore) > 100, "{}", count(Kind::Ore));
        assert!(count(Kind::Ice) > 10, "{}", count(Kind::Ice));
        assert!(count(Kind::Mercoxit) > 3, "{}", count(Kind::Mercoxit));
        assert!(sites.mined.len() > 100, "{}", sites.mined.len());
    }
}
