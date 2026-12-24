//! The structures in a system that my characters may see: those that EVE's
//! search finds by the system's name, which EVE has all their names begin
//! with. Only asked when a system's menu or card opens, and kept in memory.

use crate::eve_api::in_parallel;
use crate::eve_data;
use crate::eve_login::{Login, Logins, Problem, Use};
use crate::notifications::tidy;
use crate::places::short;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Names are up to other players: this much of one, on one line.
const LONGEST_NAME: usize = 100;
/// How many of those found are asked about, at most: a short name is in many
/// others.
const MOST: usize = 300;
/// The type of one that Dopamisk doesn't know, or it would look like an NPC
/// station.
pub const UNKNOWN: &str = "Structure";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub id: u64,
    /// Without its system's name.
    pub name: String,
    /// "Keepstar", or "Structure" if Dopamisk doesn't know it.
    pub kind: String,
}

/// What EVE's search found.
#[derive(Debug, Default, Deserialize)]
pub struct Found {
    #[serde(default)]
    structure: Vec<u64>,
}

#[derive(Debug, Deserialize)]
pub struct Told {
    name: String,
    solar_system_id: u32,
    type_id: Option<u32>,
}

/// What's asked of EVE.
pub trait Eve: Sync {
    fn search(&self, character: u64, name: &str) -> Result<Found, Problem>;
    fn structure(&self, character: u64, id: u64) -> Result<Told, Problem>;
}

/// The real one. It gives an answer again for as long as it's good.
pub struct Esi;

impl Eve for Esi {
    fn search(&self, character: u64, name: &str) -> Result<Found, Problem> {
        let name = name.replace(' ', "%20");
        let path = format!(
            "characters/{character}/search?categories=structure&search={name}&strict=false"
        );
        Logins::shared().get(character, Use::Search, &path)
    }

    fn structure(&self, character: u64, id: u64) -> Result<Told, Problem> {
        let path = format!("universe/structures/{id}");
        Logins::shared().get(character, Use::Structures, &path)
    }
}

/// Those in a system (an index), by name, that any of these characters may
/// see. And whether EVE answered it all.
pub fn find(eve: &impl Eve, logins: &[Login], system: usize) -> (Vec<Structure>, bool) {
    let system = &eve_data::universe().systems[system];
    let able = |l: &&Login| l.allows(Use::Search) && l.allows(Use::Structures);
    let able: Vec<u64> = logins.iter().filter(able).map(|l| l.id).collect();
    let mut all = true;
    // Who found each: another may not be let see it.
    let mut found: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    let searched = in_parallel(&able, |&id| eve.search(id, &system.name));
    for (who, answer) in able.iter().zip(searched) {
        match answer {
            Ok(answer) => {
                for id in answer.structure {
                    found.entry(id).or_default().push(*who);
                }
            }
            Err(_) => all = false,
        }
    }
    all &= found.len() <= MOST;
    let found: Vec<(u64, Vec<u64>)> = found.into_iter().take(MOST).collect();
    // One that EVE fails to answer is enough to give up: the others would
    // only count against ESI's limits, which the alerts need too.
    let gave_up = AtomicBool::new(false);
    let told = in_parallel(&found, |(id, who)| {
        let mut last = Err(Problem::Forbidden);
        for &who in who {
            if gave_up.load(Ordering::Relaxed) {
                return None;
            }
            last = eve.structure(who, *id);
            if !matches!(last, Err(Problem::Forbidden)) {
                gave_up.fetch_or(last.is_err(), Ordering::Relaxed);
                break;
            }
        }
        Some(last)
    });
    let mut there = Vec::new();
    for ((id, _), told) in found.into_iter().zip(told) {
        match told {
            // Another system's name may begin the same, or be in a name.
            Some(Ok(told)) if told.solar_system_id == system.id => {
                let kind = told.type_id.and_then(|kind| eve_data::types().get(kind));
                there.push(Structure {
                    id,
                    name: short(&tidy(&told.name, LONGEST_NAME), &system.name),
                    kind: kind.map_or(UNKNOWN.into(), |k| k.name.to_string()),
                });
            }
            Some(Ok(_) | Err(Problem::Forbidden)) => {}
            Some(Err(_)) | None => all = false,
        }
    }
    there.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id));
    (there, all)
}

/// The kinds of places a system's menu lists, as in EVE's Structure Browser,
/// for the player to leave some out.
pub mod kinds {
    pub struct Group {
        pub title: &'static str,
        /// What the names of its types have in them, faction ones too.
        pub kinds: &'static [&'static str],
    }

    pub const STATIONS: &str = "NPC Stations";
    pub const OTHERS: usize = 4;
    pub const STATION_GROUP: usize = 5;
    /// In the order they're listed.
    pub const GROUPS: [Group; 6] = [
        Group {
            title: "Citadels",
            kinds: &["Astrahus", "Fortizar", "Keepstar"],
        },
        Group {
            title: "Engineering Complexes",
            kinds: &["Raitaru", "Azbel", "Sotiyo"],
        },
        Group {
            title: "Refineries",
            kinds: &["Athanor", "Tatara"],
        },
        Group {
            title: "FLEX Structures",
            kinds: &["Ansiblex", "Metenox", "Pharolux", "Tenebrex"],
        },
        // What Dopamisk doesn't know yet can't be left out.
        Group {
            title: "Other Structures",
            kinds: &[],
        },
        Group {
            title: STATIONS,
            kinds: &[STATIONS],
        },
    ];

    /// The group of a type, by its name, and its kind if it's known.
    pub fn of(name: &str) -> (usize, Option<&'static str>) {
        let known = GROUPS.iter().enumerate().find_map(|(i, group)| {
            let kind = group.kinds.iter().find(|kind| name.contains(**kind))?;
            Some((i, Some(*kind)))
        });
        known.unwrap_or((OTHERS, None))
    }

    pub fn is_out(left_out: &[String], kind: &str) -> bool {
        left_out.iter().any(|k| k == kind)
    }

    /// List these, or leave them out. What isn't known here stays as it is:
    /// a newer Dopamisk may have put it there.
    pub fn switch(left_out: &mut Vec<String>, kinds: &[&str], on: bool) {
        left_out.retain(|k| !kinds.contains(&k.as_str()));
        if !on {
            left_out.extend(kinds.iter().map(|k| k.to_string()));
        }
    }

    pub fn all() -> impl Iterator<Item = &'static str> {
        GROUPS.iter().flat_map(|g| g.kinds).copied()
    }

    /// What's listed, in a few words.
    pub fn says(left_out: &[String]) -> String {
        let out: Vec<&str> = all().filter(|k| is_out(left_out, k)).collect();
        if out.is_empty() {
            return "All Types".into();
        }
        match GROUPS.iter().find(|g| g.kinds == out) {
            Some(group) => format!("All but {}", group.title),
            None if out.len() == 1 => format!("All but {}", out[0]),
            None => format!("{} of {} Types", all().count() - out.len(), all().count()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        asked: Mutex<Vec<String>>,
        down: bool,
        /// How many more there are, which nobody may see.
        more: u64,
        told: std::sync::atomic::AtomicUsize,
    }

    impl Eve for Fake {
        fn search(&self, character: u64, name: &str) -> Result<Found, Problem> {
            assert_eq!(name, "HED-GP");
            self.asked
                .lock()
                .unwrap()
                .push(format!("search {character}"));
            let mut structure = match character {
                1 => vec![10, 11, 13],
                _ => vec![10, 12],
            };
            structure.extend(100..100 + self.more);
            Ok(Found { structure })
        }

        fn structure(&self, character: u64, id: u64) -> Result<Told, Problem> {
            self.told.fetch_add(1, Ordering::Relaxed);
            if self.down {
                return Err(Problem::NoAnswer);
            }
            let hed = eve_data::universe().find("HED-GP").unwrap();
            let there = eve_data::universe().systems[hed].id;
            let told = |name: &str, solar_system_id| {
                Ok(Told {
                    name: name.into(),
                    solar_system_id,
                    // One is newer than Dopamisk's data.
                    type_id: Some(if id == 12 { u32::MAX } else { 35834 }),
                })
            };
            match (character, id) {
                (1, 10) => Err(Problem::Forbidden),
                (_, 10) => told("HED-GP - Example Keepstar", there),
                (_, 11) => told("Jita - Not HED-GP", 30000142),
                (_, 12) => told("HED-GP - Another\nOne", there),
                _ => Err(Problem::Forbidden),
            }
        }
    }

    #[test]
    fn finds_what_any_of_them_may_see_in_that_system() {
        let uses = [Use::Search, Use::Structures];
        let logins = [
            Login::made_up(1, "Ana Prime", &uses),
            Login::made_up(2, "Ben Sample", &uses),
            // From before there was a search.
            Login::made_up(3, "Mira Testpilot", &[Use::Structures]),
        ];
        let hed = eve_data::universe().find("HED-GP").unwrap();
        let fake = Fake::default();
        let (found, all) = find(&fake, &logins, hed);
        let found: Vec<_> = found
            .iter()
            .map(|s| (s.id, &s.name[..], &s.kind[..]))
            .collect();
        assert!(all);
        assert_eq!(
            found,
            [
                (12, "Another One", "Structure"),
                (10, "Example Keepstar", "Keepstar")
            ]
        );
        let mut asked = fake.asked.into_inner().unwrap();
        asked.sort();
        assert_eq!(asked, ["search 1", "search 2"]);
        let down = Fake {
            down: true,
            ..Fake::default()
        };
        assert_eq!(find(&down, &logins, hed), (Vec::new(), false));
        // It doesn't ask about hundreds when EVE is down, nor about more
        // than so many.
        let down = Fake {
            down: true,
            more: 250,
            ..Fake::default()
        };
        assert_eq!(find(&down, &logins, hed), (Vec::new(), false));
        assert!(down.told.into_inner() < 50);
        let many = Fake {
            more: 1000,
            ..Fake::default()
        };
        let (found, all) = find(&many, &logins[..1], hed);
        assert_eq!((found.len(), all), (0, false));
        assert_eq!(many.told.into_inner(), MOST);
    }

    #[test]
    fn kinds_can_be_left_out() {
        assert_eq!(kinds::of("'Moreau' Fortizar"), (0, Some("Fortizar")));
        assert_eq!(kinds::of("Ansiblex Jump Bridge"), (3, Some("Ansiblex")));
        assert_eq!(kinds::of("Something New"), (kinds::OTHERS, None));
        assert_eq!(kinds::GROUPS[kinds::STATION_GROUP].title, kinds::STATIONS);
        // Each is a type of the game's.
        for kind in kinds::all().filter(|k| *k != kinds::STATIONS) {
            let types = eve_data::types();
            let named = |id: u32| types.get(id).is_some_and(|t| t.name.contains(kind));
            assert!((35825..81827).any(named), "{kind}");
        }
        let mut out = vec!["From Later".to_string()];
        assert_eq!(kinds::says(&out), "All Types");
        kinds::switch(&mut out, kinds::GROUPS[3].kinds, false);
        assert_eq!(kinds::says(&out), "All but FLEX Structures");
        kinds::switch(&mut out, &["Ansiblex"], true);
        assert_eq!(kinds::says(&out), "10 of 13 Types");
        kinds::switch(&mut out, kinds::GROUPS[3].kinds, true);
        assert_eq!(out, ["From Later"]);
    }

    #[test]
    fn eve_can_search_for_every_system() {
        for s in &eve_data::universe().systems {
            assert!(s.name.len() >= 3 && !s.name.contains(['&', '#', '+', '%']));
        }
        assert!(serde_json::from_str::<Found>("{}")
            .unwrap()
            .structure
            .is_empty());
    }
}
