//! Asks EVE for the notifications of characters, and for the names in those
//! that are new. Everything here waits for the network: call it from a
//! worker thread.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use super::book::{Index, DAY};
use super::message::{Asks, Is, Message, Names, Raw};
use crate::eve_api::{in_parallel, Api, Called};
use crate::eve_login::{Logins, Problem, Use};
use crate::notifications::tidy;

/// The longest name of a structure or planet.
const LONGEST: usize = 100;
/// The most structures and planets asked about at once: each is a question
/// of its own. The others' turn is the next time.
const MOST: usize = 40;
/// After so many structures without a name the rest waits as well: ESI allows
/// 100 errors in a minute, for everything that asks.
const REFUSED: usize = 20;

/// A character to ask about.
#[derive(Clone, PartialEq, Eq)]
pub struct Who {
    pub id: u64,
    pub name: String,
    /// Their login allows asking for the names of structures.
    pub structures: bool,
}

impl std::fmt::Debug for Who {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a character of the player's")
    }
}

/// What's known by now, to ask only for the rest.
#[derive(Clone, Default)]
pub struct Before {
    /// The notifications, by ID.
    pub known: HashSet<u64>,
    pub learned: Learned,
}

/// The names that EVE gave, and those it didn't.
#[derive(Clone, Default)]
pub struct Learned {
    pub names: Names,
    /// Which character may not see which structure.
    pub closed: HashSet<(u64, u64)>,
    /// IDs that ESI doesn't know.
    pub nobody: HashSet<u64>,
    /// How many names each notification lacks, by its ID, if it does. EVE
    /// still tells of it the next time, so its text isn't kept.
    pub lacking: HashMap<u64, usize>,
}

impl Learned {
    fn knows(&self, id: &u64) -> bool {
        self.names.all.contains_key(id) || self.nobody.contains(id)
    }

    /// How many of the names asked for aren't there, and may be yet.
    fn lacks(&self, asks: &Asks) -> usize {
        let ids = asks.names.iter().chain(&asks.planets);
        let structures = asks.structures.iter();
        ids.filter(|id| !self.knows(id)).count()
            + structures
                .filter(|id| !self.names.structures.contains_key(id))
                .count()
    }
}

/// What EVE said.
#[derive(Default)]
pub struct Answer {
    /// What each was told: notifications that are new.
    pub new: Vec<Message>,
    /// Those known before, now that more of their names are.
    pub better: Vec<Message>,
    /// Those known before, by their ID, and who they were told to as well.
    pub again: Vec<(u64, (u64, String))>,
    /// Who it answered for.
    pub answered: HashSet<u64>,
    /// And who not, with why.
    pub problems: HashMap<u64, Problem>,
    pub learned: Learned,
}

/// What's asked of EVE.
pub trait Eve: Sync {
    fn notifications(&self, character: u64) -> Result<Vec<Raw>, Problem>;
    /// Of pilots, corporations, alliances and stations.
    fn names(&self, ids: &[u64]) -> Called;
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

    fn names(&self, ids: &[u64]) -> Called {
        Api::shared().named(ids)
    }

    fn planet(&self, id: u64) -> Option<String> {
        let planet: Place = Api::shared().get(&format!("universe/planets/{id}"))?;
        Some(planet.name)
    }

    fn structure(&self, character: u64, id: u64) -> Result<String, Problem> {
        let found: Place = Logins::shared().structure(character, id)?;
        Ok(found.name)
    }
}

/// A notification to put into words, for the first time or again.
struct Told<'a> {
    who: &'a Who,
    raw: Raw,
    asks: Asks,
    /// How many names it lacked, if it's known.
    lacked: Option<usize>,
}

/// Ask for what all of `who` were told.
pub fn ask(eve: &impl Eve, who: &[Who], before: Before, now: i64) -> Answer {
    let Before { known, learned } = before;
    let mut answer = Answer {
        learned,
        ..Answer::default()
    };
    let told = in_parallel(who, |who| eve.notifications(who.id));
    let mut all: Vec<Told> = Vec::new();
    for (who, told) in who.iter().zip(told) {
        let told = match told {
            Ok(told) => dated(told, now),
            Err(problem) => {
                answer.problems.insert(who.id, problem);
                continue;
            }
        };
        answer.answered.insert(who.id);
        for raw in told {
            let lacked = answer.learned.lacking.get(&raw.id).copied();
            if known.contains(&raw.id) {
                (answer.again).push((raw.id, (who.id, who.name.clone())));
                if lacked.is_none() {
                    continue;
                }
            }
            let mut asks = Asks::default();
            asks.add(&raw);
            all.push(Told {
                who,
                raw,
                asks,
                lacked,
            });
        }
    }
    learn_names(eve, &all, &mut answer.learned);
    let mut same = Index::default();
    for told in &all {
        let (raw, lacks) = (&told.raw, answer.learned.lacks(&told.asks));
        if told.lacked.is_some_and(|lacked| lacks >= lacked) {
            continue;
        }
        let to = (told.who.id, told.who.name.clone());
        let Some(message) = Message::new(raw, &answer.learned.names, to) else {
            continue;
        };
        match lacks {
            0 => answer.learned.lacking.remove(&raw.id),
            _ => answer.learned.lacking.insert(raw.id, lacks),
        };
        if told.lacked.is_some() {
            answer.better.push(message);
            continue;
        }
        match same.find(&answer.new, &message) {
            Some(at) => {
                answer.new[at].take_in(message);
                same.add(at, &answer.new[at]);
            }
            None => {
                same.add(answer.new.len(), &message);
                answer.new.push(message);
            }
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

/// Ask for the names in `all` that aren't known.
fn learn_names(eve: &impl Eve, all: &[Told], learned: &mut Learned) {
    // What happened last matters the most, whoever was told.
    let mut all: Vec<&Told> = all.iter().collect();
    all.sort_by_key(|told| std::cmp::Reverse(told.raw.time()));
    let ids = all.iter().flat_map(|told| &told.asks.names);
    let ids: HashSet<u64> = ids.filter(|id| !learned.knows(id)).copied().collect();
    if !ids.is_empty() {
        let ids: Vec<u64> = ids.into_iter().collect();
        let called = eve.names(&ids);
        for named in called.named {
            if let Some(is) = Is::of(&named.category) {
                learned.names.is.insert(named.id, is);
            }
            learned.names.all.insert(named.id, named.name);
        }
        learned.nobody.extend(called.unknown);
    }
    let mut seen = HashSet::new();
    let planets = all.iter().flat_map(|told| &told.asks.planets);
    let planets = planets.filter(|id| !learned.knows(id) && seen.insert(**id));
    let planets: Vec<u64> = planets.take(MOST).copied().collect();
    let found = in_parallel(&planets, |id| eve.planet(*id));
    let found = planets.iter().zip(found);
    let found = found.filter_map(|(id, name)| Some((*id, tidy(&name?, LONGEST))));
    learned.names.all.extend(found);
    let (mut asked, mut refused) = (HashSet::new(), 0);
    let structures = |told: &&Told| {
        let ids = told.asks.structures.iter().copied();
        ids.map(|id| (told.who.id, id)).collect::<Vec<_>>()
    };
    let able = all.iter().filter(|told| told.who.structures);
    for (who, id) in able.flat_map(structures) {
        if asked.len() >= MOST || refused >= REFUSED {
            break;
        }
        let known = learned.names.structures.contains_key(&id);
        if known || learned.closed.contains(&(who, id)) || !asked.insert((who, id)) {
            continue;
        }
        match eve.structure(who, id) {
            Ok(name) => {
                (learned.names.structures).insert(id, tidy(&name, LONGEST));
                continue;
            }
            // It may be gone, too.
            Err(Problem::Forbidden | Problem::Nothing) => {
                learned.closed.insert((who, id));
            }
            Err(_) => {}
        }
        refused += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::book::Book;
    use super::super::tests::{raw, NOW};
    use super::*;
    use crate::eve_api::Named;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::Mutex;

    const HAVEN: &str = "solarsystemID: 30001161\nstructureID: 1000000000001\n\
                         structureTypeID: 35832\ncharID: 90000002\nplanetID: 40000002\n";

    #[derive(Default)]
    struct Fake {
        asked: Mutex<Vec<String>>,
        /// It has no names now.
        silent: AtomicBool,
        /// The structures aren't there any more.
        gone: bool,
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
        fn names(&self, ids: &[u64]) -> Called {
            self.note(format!("names {ids:?}"));
            if self.silent.load(Relaxed) {
                return Called::default();
            }
            let vask = Named {
                id: 90_000_002,
                name: "Jorin Vask".into(),
                category: "character".into(),
            };
            Called {
                named: vec![vask],
                unknown: Vec::new(),
            }
        }
        fn planet(&self, id: u64) -> Option<String> {
            self.note(format!("planet {id}"));
            Some("HED-GP III".into())
        }
        fn structure(&self, character: u64, id: u64) -> Result<String, Problem> {
            self.note(format!("structure {id} as {character}"));
            match character {
                _ if self.gone => Err(Problem::Nothing),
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
            learned: answer.learned,
        };
        let next = ask(&eve, &[who(1)], before, NOW);
        assert_eq!(next.again.len(), 11);
        assert!(next.new.is_empty());
        assert!(eve.asked().is_empty());
    }

    #[test]
    fn names_that_were_missing_come_later() {
        let eve = Fake::default();
        eve.silent.store(true, Relaxed);
        let mut book = Book::default();
        let mut next = |eve: &Fake| {
            let answer = ask(eve, &[who(2)], book.before(), NOW);
            let count = (answer.new.len(), answer.better.len());
            let news = book.take(answer, NOW);
            assert!(count.0 > 0 || news.iter().all(|n| !n.is_new && !n.alerts));
            let by = book.all()[0].by.as_ref().map(|by| by.name.to_string());
            (count, by, book.all().len())
        };
        assert_eq!(next(&eve), ((11, 0), None, 11));
        assert_eq!(next(&eve), ((0, 0), None, 11));
        eve.silent.store(false, Relaxed);
        let named = Some("Jorin Vask".to_string());
        assert_eq!(next(&eve), ((0, 11), named.clone(), 11));
        eve.asked();
        assert_eq!(next(&eve), ((0, 0), named, 11));
        assert!(eve.asked().is_empty());
    }

    #[test]
    fn a_structure_that_is_gone_is_not_asked_about_again() {
        let eve = Fake {
            gone: true,
            ..Fake::default()
        };
        let mut book = Book::default();
        let mut asked = || {
            book.take(ask(&eve, &[who(1), who(2)], book.before(), NOW), NOW);
            let asked = eve.asked();
            asked.iter().filter(|a| a.starts_with("structure")).count()
        };
        assert_eq!([asked(), asked()], [2, 0], "once for each");
    }

    /// One with more structures than are asked about at once.
    struct Many;

    impl Eve for Many {
        fn notifications(&self, _: u64) -> Result<Vec<Raw>, Problem> {
            let of = |n: u64| {
                let text = format!("solarsystemID: 30001161\nstructureID: {}\n", 1000 + n);
                raw(n, "StructureOnline", NOW - n as i64, &text)
            };
            Ok((1..=100).map(of).collect())
        }
        fn names(&self, _: &[u64]) -> Called {
            Called::default()
        }
        fn planet(&self, _: u64) -> Option<String> {
            None
        }
        fn structure(&self, _: u64, id: u64) -> Result<String, Problem> {
            Ok(format!("HED-GP - Home {id}"))
        }
    }

    #[test]
    fn those_that_are_too_many_at_once_come_the_next_time() {
        let mut book = Book::default();
        let mut named = || {
            let answer = ask(&Many, &[who(1)], book.before(), NOW);
            book.take(answer, NOW);
            book.all().iter().filter(|m| m.name.is_some()).count()
        };
        assert_eq!([named(), named(), named(), named()], [40, 80, 100, 100]);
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
