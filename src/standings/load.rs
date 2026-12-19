//! Who my characters are and whose contacts they have, from EVE. All of it
//! waits for the network.

use super::{is_npc, Contacts};
use crate::eve_api::{in_parallel, Affiliation, Api};
use crate::eve_login::{Logins, Problem, Use};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
pub struct Contact {
    #[serde(rename = "contact_id")]
    id: u64,
    standing: f32,
}

/// What's asked of EVE as a character. For tests, there's another.
pub trait Eve: Sync {
    fn contacts(&self, character: u64, path: &str) -> Result<Vec<Contact>, Problem>;
}

pub struct Esi;

impl Eve for Esi {
    fn contacts(&self, character: u64, path: &str) -> Result<Vec<Contact>, Problem> {
        let listed = Logins::shared().list(character, Use::Contacts, path)?;
        Ok(listed.items)
    }
}

/// Who my characters are.
#[derive(Debug, Default)]
pub struct Mine {
    pub all: Vec<Affiliation>,
    pub main: Option<u64>,
    /// EVE told of every one of them.
    pub complete: bool,
}

/// The main character: its name, and its ID.
pub type Main = (String, u64);

impl Mine {
    /// Where EVE didn't answer, what it said the last time: who was there,
    /// and the main one if that's still the one called `main`.
    pub fn or_last(mut self, last: &[Affiliation], last_main: Option<&Main>, main: &str) -> Mine {
        if self.complete {
            return self;
        }
        for who in last {
            if !self.all.iter().any(|m| m.pilot == who.pilot) {
                self.all.push(*who);
            }
        }
        let same = last_main.filter(|(name, _)| name == main);
        self.main = self.main.or(same.map(|(_, id)| *id));
        self
    }
}

/// Find my characters, by name and those logged in by ID.
pub fn mine(names: &[String], ids: &[u64], main: Option<&str>) -> Mine {
    let api = Api::shared();
    let pilots = api.pilots(names);
    let found = names.iter().all(|n| pilots.contains_key(n));
    let of = |name: &str| pilots.get(name)?.as_ref().map(|p| p.id);
    let main = main.and_then(of);
    let mut all: Vec<u64> = names.iter().filter_map(|n| of(n)).collect();
    all.extend(ids);
    all.sort_unstable();
    all.dedup();
    let who = api.affiliations(&all);
    Mine {
        complete: found && all.iter().all(|id| who.contains_key(id)),
        all: who.into_values().collect(),
        main,
    }
}

/// Whose contacts there are to know, and which characters can ask for them:
/// those of `logged_in`.
fn books(mine: &[Affiliation], logged_in: &[u64]) -> BTreeMap<u64, (&'static str, Vec<u64>)> {
    let mut books: BTreeMap<u64, (&str, Vec<u64>)> = BTreeMap::new();
    for who in mine.iter().filter(|m| logged_in.contains(&m.pilot)) {
        let corporation = Some(who.corporation).filter(|&c| !is_npc(c));
        let theirs = [
            ("characters", Some(who.pilot)),
            ("corporations", corporation),
            ("alliances", who.alliance),
        ];
        for (kind, id) in theirs {
            let Some(id) = id else { continue };
            let (_, askers) = books.entry(id).or_insert((kind, Vec::new()));
            askers.push(who.pilot);
        }
    }
    books
}

/// Leave only the contacts that those `logged_in` may see.
pub fn keep_only(
    contacts: &HashMap<u64, Arc<Contacts>>,
    mine: &[Affiliation],
    logged_in: &[u64],
) -> HashMap<u64, Arc<Contacts>> {
    let books = books(mine, logged_in);
    let kept = contacts.iter().filter(|(id, _)| books.contains_key(id));
    kept.map(|(&id, c)| (id, c.clone())).collect()
}

/// The contacts of my characters, their corporations and their alliances,
/// once each, and whether EVE answered about all. Where it didn't, those of
/// `before` stay; what a character may not see leaves the rest as it is.
pub fn contacts(
    eve: &impl Eve,
    mine: &[Affiliation],
    logged_in: &[u64],
    before: &HashMap<u64, Arc<Contacts>>,
) -> (HashMap<u64, Arc<Contacts>>, bool) {
    let books: Vec<_> = books(mine, logged_in).into_iter().collect();
    let answers = in_parallel(&books, |(id, (kind, askers))| {
        let mut unanswered = false;
        for &asker in askers {
            match eve.contacts(asker, &format!("{kind}/{id}/contacts")) {
                Ok(list) => {
                    let set = list.into_iter().filter(|c| c.standing != 0.0);
                    let set: Contacts = set.map(|c| (c.id, c.standing)).collect();
                    return (Some(Arc::new(set)), true);
                }
                // It's not for them to see: maybe for the next one.
                Err(
                    Problem::Forbidden
                    | Problem::Lacks(_)
                    | Problem::TakenBack
                    | Problem::NotLoggedIn,
                ) => {}
                Err(_) => unanswered = true,
            }
        }
        let last = before.get(id).filter(|_| unanswered);
        (last.cloned(), !unanswered)
    });
    let complete = answers.iter().all(|(_, answered)| *answered);
    let known = books.iter().zip(answers);
    let known = known.filter_map(|((id, _), (set, _))| Some((*id, set?)));
    (known.collect(), complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const ANA: u64 = 1;
    const BORS: u64 = 2;
    const CORPORATION: u64 = 98_000_001;
    const ALLIANCE: u64 = 99_000_001;

    /// By who asks, and for what.
    #[derive(Default)]
    struct MadeUp {
        refuses: Vec<(u64, &'static str, Problem)>,
        asked: Mutex<Vec<String>>,
    }

    impl Eve for MadeUp {
        fn contacts(&self, character: u64, path: &str) -> Result<Vec<Contact>, Problem> {
            (self.asked.lock().unwrap()).push(format!("{character}: {path}"));
            let refused = |(who, what, _): &&(u64, &str, Problem)| {
                *who == character && path.starts_with(what)
            };
            match self.refuses.iter().find(refused) {
                Some((_, _, why)) => Err(why.clone()),
                None => Ok(serde_json::from_str(
                    r#"[{"contact_id": 7, "contact_type": "character", "standing": -10.0},
                        {"contact_id": 8, "contact_type": "alliance", "standing": 0.0}]"#,
                )
                .unwrap()),
            }
        }
    }

    impl MadeUp {
        fn asked(&self) -> Vec<String> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort();
            asked
        }
    }

    fn two() -> [Affiliation; 2] {
        [ANA, BORS].map(|pilot| Affiliation {
            pilot,
            corporation: CORPORATION,
            alliance: Some(ALLIANCE),
            faction: None,
        })
    }

    #[test]
    fn the_main_stays_while_eve_does_not_answer() {
        let last_main = Some((String::from("Ana Prime"), ANA));
        let none = || Mine::default().or_last(&two(), last_main.as_ref(), "Ana Prime");
        assert_eq!((none().main, none().all.len()), (Some(ANA), 2));
        // The config has another one now.
        let other = Mine::default().or_last(&two(), last_main.as_ref(), "Bors Prime");
        assert_eq!((other.main, other.all.len()), (None, 2));
        // What it did answer is newer.
        let mut moved = two()[1];
        moved.corporation += 1;
        let some = Mine {
            all: vec![moved],
            main: Some(BORS),
            complete: false,
        };
        let some = some.or_last(&two(), last_main.as_ref(), "Bors Prime");
        assert_eq!(some.main, Some(BORS));
        assert_eq!(some.all, [moved, two()[0]]);
        // A whole answer stands by itself.
        let all = Mine {
            complete: true,
            ..Mine::default()
        };
        let all = all.or_last(&two(), last_main.as_ref(), "Ana Prime");
        assert!(all.main.is_none() && all.all.is_empty());
    }

    #[test]
    fn asks_once_for_each() {
        let eve = MadeUp::default();
        let (all, complete) = contacts(&eve, &two(), &[ANA, BORS], &HashMap::new());
        assert!(complete && all.len() == 4);
        assert_eq!(*all[&ANA], [(7, -10.0)].into());
        assert_eq!(
            eve.asked(),
            [
                "1: alliances/99000001/contacts",
                "1: characters/1/contacts",
                "1: corporations/98000001/contacts",
                "2: characters/2/contacts",
            ]
        );
        // Who isn't logged in isn't asked for.
        let (all, _) = contacts(&eve, &two(), &[BORS], &HashMap::new());
        assert!(all.len() == 3 && !all.contains_key(&ANA));
        // An NPC corporation has none.
        let mut mine = two()[0];
        (mine.corporation, mine.alliance) = (1_000_165, None);
        let (all, complete) = contacts(&eve, &[mine], &[ANA], &HashMap::new());
        assert!(complete && all.len() == 1);
    }

    #[test]
    fn one_who_may_not_see_it_leaves_the_rest() {
        let eve = MadeUp {
            refuses: vec![
                (ANA, "corporations", Problem::Forbidden),
                (ANA, "alliances", Problem::Forbidden),
                (BORS, "alliances", Problem::Forbidden),
            ],
            ..Default::default()
        };
        let before = [(ALLIANCE, Arc::new(Contacts::from([(9, 5.0)])))].into();
        let (all, complete) = contacts(&eve, &two(), &[ANA, BORS], &before);
        assert!(complete, "they were told, if not what they asked");
        assert!(all.contains_key(&CORPORATION), "Bors may");
        assert!(!all.contains_key(&ALLIANCE), "nobody may any more");
        assert!(all.contains_key(&ANA) && all.contains_key(&BORS));
    }

    #[test]
    fn the_last_contacts_stay_without_an_answer() {
        let eve = MadeUp {
            refuses: vec![(ANA, "", Problem::NoAnswer)],
            ..Default::default()
        };
        let last = Arc::new(Contacts::from([(9, 5.0)]));
        let before = [(ANA, last.clone()), (BORS, last.clone())].into();
        let (all, complete) = contacts(&eve, &two(), &[ANA], &before);
        assert!(!complete);
        assert_eq!(all, [(ANA, last)].into(), "Bors isn't logged in");
    }

    #[test]
    fn a_log_out_takes_its_contacts_along() {
        let set = Arc::new(Contacts::new());
        let all = [ANA, BORS, CORPORATION, ALLIANCE].map(|id| (id, set.clone()));
        let all = HashMap::from(all);
        let left = keep_only(&all, &two(), &[BORS]);
        assert!(left.len() == 3 && !left.contains_key(&ANA));
        assert!(keep_only(&all, &two(), &[]).is_empty());
    }
}
