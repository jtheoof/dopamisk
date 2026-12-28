//! Asks EVE for the notifications of characters, and for the names in those
//! that are new. Everything here waits for the network: call it from a
//! worker thread.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use super::book::DAY;
use super::message::{Asks, Is, Message, Names, Raw};
use crate::eve_api::{in_parallel, Api, Named};
use crate::eve_login::{Logins, Problem, Use};
use crate::notifications::tidy;

/// The longest name of a structure or planet.
const LONGEST: usize = 100;
/// The most structures and planets asked about at once: each is a question
/// of its own.
const MOST: usize = 40;
/// How often a list of IDs is halved to find the one ESI doesn't know.
const HALVES: u32 = 3;

/// A character to ask about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub id: u64,
    pub name: String,
    /// Their login allows asking for the names of structures.
    pub structures: bool,
}

/// What's known by now, to ask only for the rest.
#[derive(Clone, Default)]
pub struct Before {
    /// The notifications, by ID.
    pub known: HashSet<u64>,
    pub names: Names,
    /// Which character may not see which structure.
    pub closed: HashSet<(u64, u64)>,
}

/// What EVE said.
#[derive(Default)]
pub struct Answer {
    /// What each was told: notifications that are new.
    pub new: Vec<Message>,
    /// Those known before, by their ID, and who they were told to as well.
    pub again: Vec<(u64, (u64, String))>,
    /// Who it answered for.
    pub answered: HashSet<u64>,
    /// And who not, with why.
    pub problems: HashMap<u64, Problem>,
    pub names: Names,
    pub closed: HashSet<(u64, u64)>,
}

/// What's asked of EVE.
pub trait Eve: Sync {
    fn notifications(&self, character: u64) -> Result<Vec<Raw>, Problem>;
    /// Of pilots, corporations, alliances and stations.
    fn names(&self, ids: &[u64]) -> Vec<Named>;
    fn planet(&self, id: u64) -> Option<String>;
    fn structure(&self, character: u64, id: u64) -> Result<String, Problem>;
}

/// The real one.
pub struct Esi;

#[derive(Deserialize)]
struct Place {
    name: String,
}

impl Eve for Esi {
    fn notifications(&self, character: u64) -> Result<Vec<Raw>, Problem> {
        let path = format!("characters/{character}/notifications");
        let all: Vec<serde_json::Value> =
            Logins::shared().get(character, Use::Notifications, &path)?;
        // One that's odd doesn't spoil the others.
        let read = all.into_iter().filter_map(|n| Raw::deserialize(n).ok());
        Ok(read.collect())
    }

    fn names(&self, ids: &[u64]) -> Vec<Named> {
        fn ask(ids: &[u64], halves: u32) -> Vec<Named> {
            let mut named = Api::shared().named(ids);
            let quiet = Api::shared().quiet_for().is_some();
            if named.is_empty() && ids.len() > 1 && halves > 0 && !quiet {
                // ESI refuses them all for one it doesn't know.
                let (some, others) = ids.split_at(ids.len() / 2);
                named = ask(some, halves - 1);
                named.extend(ask(others, halves - 1));
            }
            named
        }
        ask(ids, HALVES)
    }

    fn planet(&self, id: u64) -> Option<String> {
        let planet: Place = Api::shared().get(&format!("universe/planets/{id}"))?;
        Some(planet.name)
    }

    fn structure(&self, character: u64, id: u64) -> Result<String, Problem> {
        let path = format!("universe/structures/{id}");
        let found: Place = Logins::shared().get(character, Use::Structures, &path)?;
        Ok(found.name)
    }
}

/// Ask for what all of `who` were told.
pub fn ask(eve: &impl Eve, who: &[Who], before: Before, now: i64) -> Answer {
    let Before {
        known,
        names,
        closed,
    } = before;
    let mut answer = Answer {
        names,
        closed,
        ..Answer::default()
    };
    let told = in_parallel(who, |who| eve.notifications(who.id));
    let mut new: Vec<(&Who, Raw)> = Vec::new();
    for (who, told) in who.iter().zip(told) {
        let mut told = match told {
            Ok(told) => dated(told, now),
            Err(problem) => {
                answer.problems.insert(who.id, problem);
                continue;
            }
        };
        answer.answered.insert(who.id);
        told.retain(|raw| {
            let is_known = known.contains(&raw.id);
            if is_known {
                (answer.again).push((raw.id, (who.id, who.name.clone())));
            }
            !is_known
        });
        new.extend(told.into_iter().map(|raw| (who, raw)));
    }
    learn_names(eve, &new, &mut answer);
    for (who, raw) in &new {
        let to = (who.id, who.name.clone());
        let Some(message) = Message::new(raw, &answer.names, to.clone()) else {
            continue;
        };
        match answer.new.iter_mut().find(|m| m.is(&message)) {
            Some(same) => same.take_in(message),
            None => answer.new.push(message),
        }
    }
    answer
}

/// All that can be shown, the newest first. None from the future, but for what
/// clocks that differ make so.
fn dated(mut told: Vec<Raw>, now: i64) -> Vec<Raw> {
    told.retain(|raw| raw.time().is_some_and(|at| at <= now + DAY));
    told.sort_by_key(|raw| std::cmp::Reverse(raw.time()));
    told
}

/// Ask for the names in `new` that aren't known.
fn learn_names(eve: &impl Eve, new: &[(&Who, Raw)], answer: &mut Answer) {
    let mut asks = Asks::default();
    // In the order they're asked: there may be too many.
    let mut planets: Vec<u64> = Vec::new();
    let mut structures: Vec<(u64, &Who)> = Vec::new();
    // What happened last matters the most, whoever was told.
    let mut new: Vec<&(&Who, Raw)> = new.iter().collect();
    new.sort_by_key(|(_, raw)| std::cmp::Reverse(raw.time()));
    for (who, raw) in new {
        let mut of = Asks::default();
        of.add(raw);
        asks.names.extend(of.names);
        planets.extend(of.planets);
        structures.extend(of.structures.into_iter().map(|id| (id, *who)));
    }
    let Answer { names, closed, .. } = answer;
    let is_unknown = |id: &u64| !names.all.contains_key(id);
    let ids: Vec<u64> = asks.names.into_iter().filter(is_unknown).collect();
    let mut seen = HashSet::new();
    planets.retain(|id| is_unknown(id) && seen.insert(*id));
    planets.truncate(MOST);
    if !ids.is_empty() {
        for named in eve.names(&ids) {
            if let Some(is) = Is::of(&named.category) {
                names.is.insert(named.id, is);
            }
            names.all.insert(named.id, named.name);
        }
    }
    let found = in_parallel(&planets, |id| eve.planet(*id));
    let found = planets.iter().zip(found);
    (names.all).extend(found.filter_map(|(id, name)| Some((*id, tidy(&name?, LONGEST)))));
    let mut asked = 0;
    for (id, who) in structures {
        let known = names.structures.contains_key(&id) || closed.contains(&(who.id, id));
        if known || !who.structures || asked >= MOST {
            continue;
        }
        asked += 1;
        match eve.structure(who.id, id) {
            Ok(name) => {
                names.structures.insert(id, tidy(&name, LONGEST));
            }
            Err(Problem::Forbidden) => {
                closed.insert((who.id, id));
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{raw, NOW};
    use super::*;
    use std::sync::Mutex;

    const HAVEN: &str = "solarsystemID: 30001161\nstructureID: 1000000000001\n\
                         structureTypeID: 35832\ncharID: 90000002\nplanetID: 40000002\n";

    #[derive(Default)]
    struct Fake {
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn note(&self, what: String) {
            self.asked.lock().unwrap().push(what);
        }
        fn asked(&self) -> Vec<String> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort();
            asked
        }
    }

    impl Eve for Fake {
        fn notifications(&self, character: u64) -> Result<Vec<Raw>, Problem> {
            if character == 3 {
                return Err(Problem::NoAnswer);
            }
            let old = |n: u64| raw(n, "StructureOnline", NOW - n as i64 * DAY, HAVEN);
            let mut all: Vec<Raw> = (10..20).map(old).collect();
            all.push(raw(1, "StructureUnderAttack", NOW - 60, HAVEN));
            all.push(raw(2, "InsurancePayoutMsg", NOW + 2 * DAY, ""));
            all.push(Raw {
                at: "soon".into(),
                ..raw(3, "InsurancePayoutMsg", NOW, "")
            });
            Ok(all)
        }
        fn names(&self, ids: &[u64]) -> Vec<Named> {
            self.note(format!("names {ids:?}"));
            vec![Named {
                id: 90_000_002,
                name: "Jorin Vask".into(),
                category: "character".into(),
            }]
        }
        fn planet(&self, id: u64) -> Option<String> {
            self.note(format!("planet {id}"));
            Some("HED-GP III".into())
        }
        fn structure(&self, character: u64, id: u64) -> Result<String, Problem> {
            self.note(format!("structure {id} as {character}"));
            match character {
                1 => Err(Problem::Forbidden),
                _ => Ok("HED-GP - Example\u{202e} Haven".into()),
            }
        }
    }

    fn who(id: u64) -> Who {
        Who {
            id,
            name: format!("Pilot {id}"),
            structures: true,
        }
    }

    #[test]
    fn two_are_told_the_same_and_one_gets_no_answer() {
        let eve = Fake::default();
        let answer = ask(&eve, &[who(1), who(2), who(3)], Before::default(), NOW);
        assert_eq!(answer.answered, HashSet::from([1, 2]));
        assert_eq!(answer.problems, HashMap::from([(3, Problem::NoAnswer)]));
        // However old, but not what's yet to come.
        let ids: Vec<u64> = answer.new.iter().map(|m| m.id).collect();
        assert_eq!(ids, [1, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]);
        assert!(answer.new.iter().all(|m| m.to.len() == 2));
        // The second may see what the first may not.
        assert_eq!(answer.new[0].name.as_deref(), Some("Example Haven"));
        let asked = eve.asked();
        let wanted = [
            "names [90000002]",
            "planet 40000002",
            "structure 1000000000001 as 1",
            "structure 1000000000001 as 2",
        ];
        assert_eq!(asked, wanted);
        // Nothing is asked twice.
        let before = Before {
            known: ids.into_iter().collect(),
            names: answer.names,
            closed: answer.closed,
        };
        let next = ask(&eve, &[who(1)], before, NOW);
        assert_eq!(next.again.len(), 11);
        assert!(next.new.is_empty());
        assert!(eve.asked().is_empty());
    }

    #[test]
    fn structures_are_not_asked_about_without_leave() {
        let eve = Fake::default();
        let who = Who {
            structures: false,
            ..who(2)
        };
        let answer = ask(&eve, &[who], Before::default(), NOW);
        assert_eq!(answer.new[0].name.as_deref(), Some("HED-GP III"));
        assert!(!eve.asked().iter().any(|a| a.starts_with("structure")));
    }
}
