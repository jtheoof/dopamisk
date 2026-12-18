//! Finds out who the pilots of a scan are, in steps: names, corporations
//! and alliances first, for many pilots at once, so the table fills in
//! quickly; then each pilot's public sheet from EVE, and their record
//! from zKillboard, a few at a time, as they come.
//!
//! What was learnt is remembered (see `crate::pilots::ask`).

use super::pilots::{Found, Named, State};
use crate::eve_api::{in_parallel, Affiliation};
use crate::pilots::ask::{Asker, Details, Memory};
use crate::pilots::{now, stats::Stats};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Names per request: ESI takes its time for each.
const NAMES: usize = 25;
/// Pilots shown at the same time, once it's known who they fly for.
const BATCH: usize = 200;
/// Requests at the same time.
const SHEETS: usize = 8;
const RECORDS: usize = 4;

pub enum Update {
    /// The name asked about, as EVE writes it, and who that is.
    Who(Vec<(String, String, State)>),
    /// By pilot ID. None: no answer.
    Details(u64, Option<Details>),
    Stats(u64, Option<Stats>),
    /// Names of alliances, by ID.
    Names(HashMap<u64, String>),
}

/// Stops the loading when dropped.
pub struct Loading(Arc<AtomicBool>);

impl Drop for Loading {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Ask about `names` from a thread of its own. `left_out` (lowercase
/// names of pilots, corporations and alliances) aren't asked about
/// further than it takes to know them.
pub fn start(
    names: Vec<String>,
    left_out: HashSet<String>,
    send: impl Fn(Update) + Send + Sync + 'static,
) -> Loading {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let job = move || {
        Loader {
            ask: Asker::new(&stopped),
            send: &send,
        }
        .run(names, &left_out);
        Memory::shared().save();
    };
    if let Err(e) = std::thread::Builder::new().name("scan".into()).spawn(job) {
        eprintln!("Scanner: couldn't start asking: {e}");
    }
    Loading(stop)
}

struct Loader<'a> {
    ask: Asker<'a>,
    send: &'a (dyn Fn(Update) + Send + Sync),
}

impl Loader<'_> {
    fn run(&self, mut names: Vec<String>, left_out: &HashSet<String>) {
        names.retain(|n| !left_out.contains(&n.to_lowercase()));
        let mut ids: Vec<u64> = Vec::new();
        let mut group_names: HashMap<u64, String> = HashMap::new();
        for names in names.chunks(BATCH) {
            if self.ask.is_stopped() {
                return;
            }
            let who = self.who(names, &mut group_names);
            let out = |n: &str| left_out.contains(&n.to_lowercase());
            let named = |n: &Option<Named>| n.as_ref().is_some_and(|n| out(&n.name));
            ids.extend(who.iter().filter_map(|(_, name, state)| match state {
                State::Found(f) => {
                    let out = out(name) || named(&f.corporation) || named(&f.alliance);
                    (!out).then_some(f.id)
                }
                _ => None,
            }));
            (self.send)(Update::Who(who));
        }
        std::thread::scope(|scope| {
            scope.spawn(|| {
                self.each(&ids, SHEETS, |id| {
                    (self.send)(Update::Details(id, self.ask.details(id)))
                })
            });
            scope.spawn(|| {
                self.each(&ids, RECORDS, |id| {
                    (self.send)(Update::Stats(id, self.ask.stats(id)))
                })
            });
        });
        self.name_affiliates(&ids);
    }

    fn who(
        &self,
        names: &[String],
        group_names: &mut HashMap<u64, String>,
    ) -> Vec<(String, String, State)> {
        #[derive(Deserialize)]
        struct Character {
            id: u64,
            name: String,
        }
        #[derive(Deserialize)]
        struct Answer {
            #[serde(default)]
            characters: Vec<Character>,
        }
        let mut characters: HashMap<String, Character> = HashMap::new();
        let mut unanswered: HashSet<&String> = HashSet::new();
        let chunks: Vec<&[String]> = names.chunks(NAMES).collect();
        let answers = in_parallel(&chunks, |names| {
            self.ask
                .insist(|| self.ask.api.post::<Answer>("universe/ids", names))
        });
        for (names, answer) in chunks.iter().zip(answers) {
            match answer {
                Some(answer) => characters.extend(
                    answer
                        .characters
                        .into_iter()
                        .map(|c| (c.name.to_lowercase(), c)),
                ),
                None => unanswered.extend(names.iter()),
            }
        }
        // An empty answer to these is none: they were asked of something.
        let some = |ids: &[u64]| !ids.is_empty();
        let ids: Vec<u64> = characters.values().map(|c| c.id).collect();
        let ask = || Some(self.ask.api.affiliations(&ids)).filter(|a| !a.is_empty());
        let flies_for = some(&ids).then(|| self.ask.insist(ask)).flatten();
        let flies_for = flies_for.unwrap_or_default();
        let mut groups: Vec<u64> = flies_for
            .values()
            .flat_map(|a: &Affiliation| [Some(a.corporation), a.alliance, a.faction])
            .flatten()
            .filter(|id| !group_names.contains_key(id))
            .collect();
        groups.sort_unstable();
        groups.dedup();
        let ask = || Some(self.ask.api.names(&groups)).filter(|n| !n.is_empty());
        let new = some(&groups).then(|| self.ask.insist(ask)).flatten();
        group_names.extend(new.unwrap_or_default());

        let named = |id: u64| {
            let name = group_names.get(&id)?.clone();
            Some(Named { id, name })
        };
        // None: part of it got no answer.
        let found = |id: u64| {
            let a = flies_for.get(&id)?;
            Some(Found {
                id,
                corporation: Some(named(a.corporation)?),
                alliance: match a.alliance {
                    Some(id) => Some(named(id)?),
                    None => None,
                },
                faction: match a.faction {
                    Some(id) => Some(named(id)?),
                    None => None,
                },
            })
        };
        names
            .iter()
            .map(|asked| match characters.get(&asked.to_lowercase()) {
                Some(c) => {
                    let state = found(c.id).map_or(State::NoAnswer, State::Found);
                    (asked.clone(), c.name.clone(), state)
                }
                None if unanswered.contains(asked) => {
                    (asked.clone(), asked.clone(), State::NoAnswer)
                }
                None => (asked.clone(), asked.clone(), State::Nobody),
            })
            .collect()
    }

    /// Do `ask` for each, in order, by `threads` at a time.
    fn each(&self, ids: &[u64], threads: usize, ask: impl Fn(u64) + Sync) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..threads.min(ids.len()) {
                scope.spawn(|| {
                    while !self.ask.is_stopped() {
                        let Some(&id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        ask(id);
                    }
                });
            }
        });
    }

    /// The names of the alliances the pilots fight alongside.
    fn name_affiliates(&self, ids: &[u64]) {
        let alliances: HashSet<u64> = ids
            .iter()
            .filter_map(|&id| self.ask.memory.stats(id, now()))
            .flat_map(|s| s.affiliates.into_iter().map(|(id, _)| id))
            .collect();
        if alliances.is_empty() || self.ask.is_stopped() {
            return;
        }
        let alliances: Vec<u64> = alliances.into_iter().collect();
        (self.send)(Update::Names(self.ask.api.names(&alliances)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the real servers. `cargo test -- --ignored scanner`
    #[test]
    #[ignore]
    fn real_answers() {
        let (tx, rx) = std::sync::mpsc::channel();
        let names = ["Chribba", "Zzqqxx Nobody Here"].map(String::from);
        let _loading = start(names.to_vec(), HashSet::new(), move |u| {
            let _ = tx.send(u);
        });
        let mut roster = super::super::pilots::Roster::new(&names);
        for update in rx {
            roster.apply(update);
        }
        roster.settle(None, now());
        println!("{:#?}", roster.pilots);
        assert_eq!(roster.waiting, 0);
        assert_eq!(roster.pilots[1].state, State::Nobody);
        assert_eq!(roster.corporations.len(), 1);
    }
}
