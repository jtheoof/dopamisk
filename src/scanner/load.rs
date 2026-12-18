//! Finds out who the pilots of a scan are, in steps: names, corporations
//! and alliances first, for many pilots at once, so the table fills in
//! quickly; then each pilot's public sheet from EVE, and their record
//! from zKillboard, a few at a time, as they come.
//!
//! What was learnt is remembered, on disk as well: the same pilots are
//! scanned again and again, and zKillboard is a volunteer's server.

use super::pilots::{Details, Found, Named, State};
use super::stats::{self, Stats};
use crate::eve_api::{in_parallel, Affiliation, Api};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Names per request: ESI takes its time for each.
const NAMES: usize = 25;
/// Pilots shown at the same time, once it's known who they fly for.
const BATCH: usize = 200;
/// Requests at the same time.
const SHEETS: usize = 8;
const RECORDS: usize = 4;
/// The most asked of zKillboard in a minute.
const PER_MINUTE: usize = 240;
const MINUTE: Duration = Duration::from_secs(60);
/// How long an answer is good for, in seconds.
const SHEET_AGE: i64 = 24 * 3600;
const RECORD_AGE: i64 = 6 * 3600;
/// How many times a pilot is asked about.
const TRIES: usize = 2;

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
        let memory = Memory::shared();
        Loader {
            api: Api::shared(),
            memory,
            stopped: &stopped,
            send: &send,
        }
        .run(names, &left_out);
        memory.save();
    };
    if let Err(e) = std::thread::Builder::new().name("scan".into()).spawn(job) {
        eprintln!("Scanner: couldn't start asking: {e}");
    }
    Loading(stop)
}

struct Loader<'a> {
    api: &'a Api,
    memory: &'a Memory,
    stopped: &'a AtomicBool,
    send: &'a (dyn Fn(Update) + Send + Sync),
}

impl Loader<'_> {
    fn run(&self, mut names: Vec<String>, left_out: &HashSet<String>) {
        names.retain(|n| !left_out.contains(&n.to_lowercase()));
        let mut ids: Vec<u64> = Vec::new();
        let mut group_names: HashMap<u64, String> = HashMap::new();
        for names in names.chunks(BATCH) {
            if self.stopped.load(Ordering::Relaxed) {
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
            scope.spawn(|| self.each(&ids, SHEETS, |id| self.sheet(id)));
            scope.spawn(|| self.each(&ids, RECORDS, |id| self.record(id)));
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
            self.insist(|| self.api.post::<Answer>("universe/ids", names))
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
        let ask = || Some(self.api.affiliations(&ids)).filter(|a| !a.is_empty());
        let flies_for = some(&ids).then(|| self.insist(ask)).flatten();
        let flies_for = flies_for.unwrap_or_default();
        let mut groups: Vec<u64> = flies_for
            .values()
            .flat_map(|a: &Affiliation| [Some(a.corporation), a.alliance, a.faction])
            .flatten()
            .filter(|id| !group_names.contains_key(id))
            .collect();
        groups.sort_unstable();
        groups.dedup();
        let ask = || Some(self.api.names(&groups)).filter(|n| !n.is_empty());
        let new = some(&groups).then(|| self.insist(ask)).flatten();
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
                    while !self.stopped.load(Ordering::Relaxed) {
                        let Some(&id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        ask(id);
                    }
                });
            }
        });
    }

    fn sheet(&self, id: u64) {
        #[derive(Deserialize)]
        struct Sheet {
            birthday: String,
            security_status: Option<f32>,
        }
        let details = self.memory.details(id, now()).or_else(|| {
            let sheet: Sheet = self.insist(|| self.api.get(&format!("characters/{id}")))?;
            let details = Details {
                born: stats::date(&sheet.birthday)?,
                security: sheet.security_status.unwrap_or(0.),
            };
            self.memory.keep_details(id, details, now());
            Some(details)
        });
        (self.send)(Update::Details(id, details));
    }

    fn record(&self, id: u64) {
        let stats = self.memory.stats(id, now()).or_else(|| {
            let answer: Value = self.insist(|| {
                if !self.wait_turn() {
                    return None;
                }
                self.api
                    .zkillboard(&format!("stats/characterID/{id}/kills/"))
            })?;
            let stats = Stats::read(&answer, now());
            self.memory.keep_stats(id, &stats, now());
            Some(stats)
        });
        (self.send)(Update::Stats(id, stats));
    }

    /// Ask again after a failure, once the servers are ready to hear it.
    fn insist<T>(&self, ask: impl Fn() -> Option<T>) -> Option<T> {
        for _ in 0..TRIES {
            while let Some(wait) = self.api.quiet_for() {
                if !self.sleep(wait) {
                    return None;
                }
            }
            if self.stopped.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(answer) = ask() {
                return Some(answer);
            }
        }
        None
    }

    /// Wait until zKillboard may be asked again. False: stopped.
    fn wait_turn(&self) -> bool {
        static ASKED: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
        loop {
            let wait = turn(&mut ASKED.lock().unwrap(), Instant::now());
            match wait {
                None => return true,
                Some(wait) if !self.sleep(wait) => return false,
                Some(_) => {}
            }
        }
    }

    /// In short naps, so that it stops when it's told to. False: it was.
    fn sleep(&self, time: Duration) -> bool {
        let until = Instant::now() + time;
        while Instant::now() < until {
            if self.stopped.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100).min(time));
        }
        !self.stopped.load(Ordering::Relaxed)
    }

    /// The names of the alliances the pilots fight alongside.
    fn name_affiliates(&self, ids: &[u64]) {
        let alliances: HashSet<u64> = ids
            .iter()
            .filter_map(|&id| self.memory.stats(id, now()))
            .flat_map(|s| s.affiliates.into_iter().map(|(id, _)| id))
            .collect();
        if alliances.is_empty() || self.stopped.load(Ordering::Relaxed) {
            return;
        }
        let alliances: Vec<u64> = alliances.into_iter().collect();
        (self.send)(Update::Names(self.api.names(&alliances)));
    }
}

/// Take a turn now if fewer than `PER_MINUTE` were in the last minute,
/// else how long to wait before trying again.
fn turn(asked: &mut VecDeque<Instant>, now: Instant) -> Option<Duration> {
    while asked
        .front()
        .is_some_and(|&t| now.saturating_duration_since(t) >= MINUTE)
    {
        asked.pop_front();
    }
    if asked.len() < PER_MINUTE {
        asked.push_back(now);
        return None;
    }
    Some(MINUTE - now.saturating_duration_since(asked[0]))
}

/// What's remembered of a pilot, with when it was asked, in seconds since
/// 1970.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Known {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet: Option<(i64, i64, f32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    record: Option<(i64, Stats)>,
}

pub struct Memory {
    path: PathBuf,
    /// Held while the file is written: two scans may end together.
    saving: Mutex<()>,
    pilots: Mutex<HashMap<u64, Known>>,
}

impl Memory {
    fn shared() -> &'static Memory {
        static MEMORY: OnceLock<Memory> = OnceLock::new();
        MEMORY.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Memory::open(&dir.join("dopamisk").join("scanner.json"))
        })
    }

    /// Nothing if the file isn't there or can't be read: it's only a cache.
    fn open(path: &Path) -> Memory {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Memory {
            path: path.to_path_buf(),
            saving: Mutex::default(),
            pilots: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    fn details(&self, id: u64, now: i64) -> Option<Details> {
        let (asked, born, security) = self.pilots.lock().unwrap().get(&id)?.sheet?;
        (now - asked < SHEET_AGE).then_some(Details { born, security })
    }

    fn keep_details(&self, id: u64, details: Details, now: i64) {
        let mut pilots = self.pilots.lock().unwrap();
        pilots.entry(id).or_default().sheet = Some((now, details.born, details.security));
    }

    fn stats(&self, id: u64, now: i64) -> Option<Stats> {
        let pilots = self.pilots.lock().unwrap();
        let (asked, stats) = pilots.get(&id)?.record.as_ref()?;
        (now - asked < RECORD_AGE).then(|| stats.clone())
    }

    fn keep_stats(&self, id: u64, stats: &Stats, now: i64) {
        let mut pilots = self.pilots.lock().unwrap();
        pilots.entry(id).or_default().record = Some((now, stats.clone()));
    }

    /// Forget what's too old, and write the rest.
    fn save(&self) {
        let _saving = self.saving.lock().unwrap();
        let now = now();
        let text = {
            let mut pilots = self.pilots.lock().unwrap();
            pilots.retain(|_, k| {
                k.sheet = k.sheet.filter(|s| now - s.0 < SHEET_AGE);
                k.record = k.record.take().filter(|r| now - r.0 < RECORD_AGE);
                k.sheet.is_some() || k.record.is_some()
            });
            serde_json::to_string(&*pilots)
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, text?)?;
            std::fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            eprintln!("Scanner: couldn't remember the pilots: {e}");
        }
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_turns() {
        let mut asked = VecDeque::new();
        let start = Instant::now();
        for _ in 0..PER_MINUTE {
            assert_eq!(turn(&mut asked, start), None);
        }
        let later = start + Duration::from_secs(20);
        assert_eq!(turn(&mut asked, later), Some(Duration::from_secs(40)));
        assert_eq!(turn(&mut asked, start + MINUTE), None);
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn remembers_for_a_while() {
        let dir = std::env::temp_dir().join(format!("dopamisk-scanner-{}", std::process::id()));
        let path = dir.join("scanner.json");
        let memory = Memory::open(&path);
        let details = Details {
            born: 1000,
            security: -2.5,
        };
        let stats = Stats {
            kills: 12,
            ..Stats::default()
        };
        let now = now();
        memory.keep_details(7, details, now);
        memory.keep_stats(7, &stats, now);
        memory.keep_stats(8, &stats, now - 2 * RECORD_AGE);
        memory.save();
        let memory = Memory::open(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(memory.details(7, now), Some(details));
        assert_eq!(memory.stats(7, now), Some(stats));
        assert_eq!(memory.stats(7, now + RECORD_AGE), None);
        assert!(!memory.pilots.lock().unwrap().contains_key(&8));
    }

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
