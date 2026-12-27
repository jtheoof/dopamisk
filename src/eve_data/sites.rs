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
const MINERAL: u32 = 18;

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
    /// What's mined, as [`key`] makes them, and its type.
    mined: Vec<(String, Kind, u32)>,
    /// The minerals, which some sites are named after, and their types.
    minerals: Vec<(String, u32)>,
    /// The type each is once compressed.
    compressed: HashMap<u32, u32>,
}

/// In bytes. The game's names are half as long; what's longer is no name,
/// and strangers may have written it.
const LONGEST: usize = 200;

/// Gas sites, which are in none of CCP's data: the last word of the names
/// the game has for them.
const GAS_SITES: [&str; 2] = ["reservoir", "nebula"];

/// Ice whose types have another name than their belts: those kept the old
/// one.
const OLD_ICE: [(&str, &str); 4] = [
    ("thick blue ice", "blue ice iv grade"),
    ("pristine white glaze", "white glaze iv grade"),
    ("smooth glacial mass", "glacial mass iv grade"),
    ("enriched clear icicle", "clear icicle iv grade"),
];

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
        let mut mined: Vec<(String, Kind, u32)> = Vec::new();
        let mut minerals = Vec::new();
        let mut pressed: HashMap<String, u32> = HashMap::new();
        for t in types.all() {
            let Some(group) = types.group_of(t.id) else {
                continue;
            };
            let name = key(&t.name);
            if let Some(raw) = name.strip_prefix("compressed ") {
                pressed.insert(raw.to_string(), t.id);
            } else if name.starts_with("batch compressed ") {
                continue;
            } else if group.id == MINERAL {
                minerals.push((name, t.id));
            } else if group.id == ICE {
                mined.push((name, Kind::Ice, t.id));
            } else if group.id == GAS {
                mined.push((name, Kind::Gas, t.id));
            } else if group.category == ASTEROID {
                let mercoxit = group.name == "Mercoxit";
                let kind = if mercoxit { Kind::Mercoxit } else { Kind::Ore };
                mined.push((name, kind, t.id));
            }
        }
        for (old, new) in OLD_ICE {
            let new = mined.iter().find(|(name, ..)| name == new);
            let id = new.map(|(.., id)| *id);
            mined.extend(id.map(|id| (old.to_string(), Kind::Ice, id)));
        }
        mined.sort();
        mined.dedup_by(|a, b| (&a.0, a.1) == (&b.0, b.1));
        let compressed = mined.iter();
        let compressed = compressed.filter_map(|(name, _, id)| Some((*id, *pressed.get(name)?)));
        Ok(Sites {
            compressed: compressed.collect(),
            names,
            mined,
            minerals,
        })
    }

    /// What's mined whose name has a word of `key` first, and all of whose
    /// words are in it.
    fn named_in<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a (String, Kind, u32)> {
        // Sorted, and a space comes before any letter: those whose first
        // word is one of its words are side by side.
        let words: BTreeSet<&str> = key.split(' ').filter(|w| !w.is_empty()).collect();
        words.into_iter().flat_map(move |word| {
            let from = self
                .mined
                .partition_point(|(what, ..)| what.as_str() < word);
            let first = move |what: &str| what.split(' ').next() == Some(word);
            let here = self.mined[from..].iter();
            let here = here.take_while(move |(what, ..)| first(what));
            here.filter(move |(what, ..)| has_words(key, what))
        })
    }

    /// The types mined at a site, by its name and in its order: of
    /// "Nocxite III-Grade", that grade and not Nocxite as well. If it
    /// names none, the minerals it's for, as an array's does. None for a
    /// name that doesn't say.
    pub fn ores(&self, name: &str) -> Vec<u32> {
        if name.len() > LONGEST {
            return Vec::new();
        }
        let key = format!(" {} ", key(name));
        let found = self.named_in(key.trim());
        let place = |what: &str, id: u32| {
            let at = key.find(&format!(" {what} "))?;
            Some((at, std::cmp::Reverse(what.len()), id))
        };
        let mut found: Vec<_> = found.filter_map(|(what, _, id)| place(what, *id)).collect();
        if found.is_empty() {
            let minerals = self.minerals.iter();
            found.extend(minerals.filter_map(|(what, id)| place(what, *id)));
        }
        found.sort();
        // The longest at each place, and no part of it by itself.
        let mut end = 0;
        found.retain(|&(at, std::cmp::Reverse(long), _)| {
            let apart = at >= end;
            if apart {
                end = at + 1 + long;
            }
            apart
        });
        found.into_iter().map(|(.., id)| id).collect()
    }

    /// The names of the game's sites with ice, or of those with ore, in
    /// English and in order.
    pub fn places(&self, ice: bool) -> BTreeSet<&str> {
        let is = |kind: &Kind| *kind != Kind::Gas && (*kind == Kind::Ice) == ice;
        let names = self.names.values().filter(|(_, kind)| is(kind));
        let names = names.map(|(name, _)| name.as_str());
        names.filter(|name| !name.contains(" Array")).collect()
    }

    /// Whether it's ice.
    pub fn is_ice(&self, id: u32) -> bool {
        let mut mined = self.mined.iter();
        mined.any(|(_, kind, of)| *of == id && *kind == Kind::Ice)
    }

    /// The type of what's mined that is called exactly that, in English.
    pub fn ore(&self, name: &str) -> Option<u32> {
        if name.len() > LONGEST {
            return None;
        }
        let key = key(name);
        let at = self.mined.partition_point(|(what, ..)| *what < key);
        let (what, _, id) = self.mined.get(at)?;
        (*what == key).then_some(*id)
    }

    /// The same of what may be compressed: "Compressed Veldspar".
    pub fn stack(&self, name: &str) -> Option<u32> {
        match name.strip_prefix("Compressed ") {
            Some(raw) => self.compressed(self.ore(raw)?),
            None => self.ore(name).filter(|id| !self.is_mineral(*id)),
        }
    }

    /// Whether it's a mineral: a site is for it, and nobody mines it.
    pub fn is_mineral(&self, id: u32) -> bool {
        self.minerals.iter().any(|(_, mineral)| *mineral == id)
    }

    /// What an ore is once compressed, unit for unit.
    pub fn compressed(&self, ore: u32) -> Option<u32> {
        self.compressed.get(&ore).copied()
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
            let mut kinds: Vec<Kind> = self.named_in(&key).map(|m| m.1).collect();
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
        for (what, kind, _) in &sites().mined {
            let found = sites().find(&format!("Some {what} here")).unwrap();
            let all = sites().mined.iter().filter(|(w, ..)| has_words(what, w));
            let one = all.map(|(_, k, _)| *k).collect::<BTreeSet<_>>().len() == 1;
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
    fn ores_by_a_sites_name() {
        let named = |id: &u32| crate::eve_data::types().get(*id).unwrap().name.as_str();
        for (site, ores) in [
            ("Large Nocxite Deposit", &["Nocxite"][..]),
            // The grade, not what it's a grade of.
            ("Nocxite III-Grade Deposit", &["Nocxite III-Grade"]),
            ("nocxite  ii grade", &["Nocxite II-Grade"]),
            ("White Glaze Belt", &["White Glaze"]),
            ("Pristine White Glaze Belt", &["White Glaze IV-Grade"]),
            ("Thick Blue Ice Belt", &["Blue Ice IV-Grade"]),
            ("Smooth Glacial Mass Belt", &["Glacial Mass IV-Grade"]),
            ("Enriched Clear Icicle Belt", &["Clear Icicle IV-Grade"]),
            // In the order of the name.
            (
                "Large Crokite, Dark Ochre and Gneiss Deposit",
                &["Crokite", "Dark Ochre", "Gneiss"],
            ),
            // One whose last word is an ore as well.
            ("Nesosilicate Rakovene Field", &["Nesosilicate Rakovene"]),
            ("Amber Cytoserocin Cloud", &["Amber Cytoserocin"]),
            ("Fullerite-C50 (big)", &["Fullerite-C50"]),
            // For a mineral.
            ("Tritanium Prospecting Array 1", &["Tritanium"]),
            ("Pyerite Prospecting Array 3", &["Pyerite"]),
            ("Mexallon Prospecting Array 3", &["Mexallon"]),
            ("Isogen Prospecting Array 1", &["Isogen"]),
            ("Nocxium Prospecting Array 2", &["Nocxium"]),
            ("Zydrine Prospecting Array 2", &["Zydrine"]),
            ("Megacyte Prospecting Array 1", &["Megacyte"]),
            // An ore says more than a mineral.
            ("Nocxite Deposit for Nocxium", &["Nocxite"]),
            // Nothing is better than something wrong.
            ("Average Frontier Deposit", &[]),
            ("Ice Belt", &[]),
            ("Veldsparring", &[]),
            ("", &[]),
        ] {
            let found = sites().ores(site);
            let found: Vec<&str> = found.iter().map(named).collect();
            assert_eq!(found, ores, "{site}");
        }
        assert!(sites().ores(&"Veldspar ".repeat(LONGEST)).is_empty());
        for (name, mineral) in [("Nocxium Prospecting Array 2", true), ("Nocxite", false)] {
            assert_eq!(sites().is_mineral(sites().ores(name)[0]), mineral, "{name}");
        }
        let compressed = |name: &str| sites().compressed(sites().ores(name)[0]);
        let compressed = |name| compressed(name).as_ref().map(named);
        assert_eq!(compressed("Nocxite"), Some("Compressed Nocxite"));
        let thick = compressed("Thick Blue Ice");
        assert_eq!(thick, Some("Compressed Blue Ice IV-Grade"));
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
            "Tritanium",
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
