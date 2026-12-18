//! EVE's public API (ESI), no login: who a pilot's name belongs to, and
//! their corporation and alliance. Only names seen in chat or pasted for
//! a scan are sent.
//!
//! Answers about pilots are remembered on disk, as most of the names
//! asked about are asked about again: half of a chat message's words
//! could be one.
//!
//! Everything here waits for the network: call it from a worker thread.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ESI: &str = "https://esi.evetech.net";
/// The API as it was on that day: CCP keeps it answering so.
const ESI_DATE: &str = "2026-12-01";
const IMAGES: &str = "https://images.evetech.net";
const ZKILLBOARD: &str = "https://zkillboard.com/api";
const TIMEOUT: Duration = Duration::from_secs(10);
/// Names per request: ESI takes 500, but about 40 ms for each, and more
/// than 10 s is too long.
const NAMES: usize = 25;
/// IDs per request, at most what ESI takes.
const IDS: usize = 1000;
/// Requests at the same time.
const PARALLEL: usize = 8;
const DAY: u64 = 24 * 3600;

/// How likely it is that somebody talks about this pilot. Many English
/// words and item names are also the name of a long gone pilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    /// On a killmail lately.
    Active,
    Inactive,
    /// Never had a portrait: made long ago and not seen since.
    Dormant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pilot {
    pub id: u64,
    /// As the pilot writes it, whatever the case asked with.
    pub name: String,
    pub activity: Activity,
}

/// Who a pilot flies for, by ID: `Api::names` has their names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Affiliation {
    #[serde(rename = "character_id")]
    pub pilot: u64,
    #[serde(rename = "corporation_id")]
    pub corporation: u64,
    #[serde(rename = "alliance_id")]
    pub alliance: Option<u64>,
    #[serde(rename = "faction_id")]
    pub faction: Option<u64>,
}

/// What's remembered about a name.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Answer {
    /// None: no pilot has that name.
    pilot: Option<Pilot>,
    /// Seconds since 1970.
    asked: u64,
}

impl Answer {
    fn is_fresh(&self, now: u64) -> bool {
        let days = match self.pilot.as_ref().map(|p| p.activity) {
            Some(Activity::Active) => 30,
            Some(Activity::Inactive) => 1,
            Some(Activity::Dormant) | None => 7,
        };
        now.saturating_sub(self.asked) < days * DAY
    }
}

/// Whether EVE accepts `name` as a pilot's.
pub fn is_pilot_name(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || " '-".contains(c);
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let parts: Vec<&str> = name.split(' ').collect();
    (3..=37).contains(&name.len())
        && name.chars().all(allowed)
        && edge(name.chars().next())
        && edge(name.chars().last())
        && match parts[..] {
            [first] => first.len() <= 25,
            [first, last] => first.len() <= 25 && last.len() <= 35,
            [first, middle, last] => {
                first.len() <= 25 && (1..=35).contains(&middle.len()) && last.len() <= 12
            }
            _ => false,
        }
}

pub struct Api {
    client: reqwest::blocking::Client,
    cache: PathBuf,
    /// By lowercase name.
    answers: Mutex<HashMap<String, Answer>>,
    /// Who was on a killmail lately, and when that was asked.
    active: Mutex<Option<(Instant, Option<HashSet<u64>>)>>,
    /// The ETag of the portrait a pilot without one has.
    blank: OnceLock<String>,
    /// Nothing is asked before then: the servers said to slow down.
    quiet_until: Mutex<Option<Instant>>,
}

impl Api {
    /// The one everything in this process shares.
    pub fn shared() -> &'static Api {
        static API: OnceLock<Api> = OnceLock::new();
        API.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Api::new(&dir.join("dopamisk").join("pilots.json"))
        })
    }

    /// For other servers: their answers aren't looked at here.
    pub fn client(&self) -> &reqwest::blocking::Client {
        &self.client
    }

    fn new(cache: &Path) -> Api {
        let client = reqwest::blocking::Client::builder()
            .timeout(TIMEOUT)
            .user_agent("dopamisk")
            .build()
            .unwrap_or_default();
        Api {
            client,
            cache: cache.to_path_buf(),
            answers: Mutex::new(read_answers(cache)),
            active: Mutex::default(),
            blank: OnceLock::new(),
            quiet_until: Mutex::default(),
        }
    }

    /// Who these names belong to, by the name as given: None for nobody.
    /// A name that couldn't be asked about isn't in the answer.
    pub fn pilots(&self, names: &[String]) -> HashMap<String, Option<Pilot>> {
        let now = now();
        let mut unknown: Vec<String> = Vec::new();
        {
            let answers = self.answers.lock().unwrap();
            for name in names {
                let key = name.to_lowercase();
                let known = answers.get(&key).is_some_and(|a| a.is_fresh(now));
                if !known && is_pilot_name(name) && !unknown.contains(&key) {
                    unknown.push(key);
                }
            }
        }
        if !unknown.is_empty() {
            self.ask(&unknown, now);
        }
        let answers = self.answers.lock().unwrap();
        names
            .iter()
            .filter_map(|name| {
                if !is_pilot_name(name) {
                    return Some((name.clone(), None));
                }
                // An old answer beats none when the network is down.
                let answer = answers.get(&name.to_lowercase())?;
                Some((name.clone(), answer.pilot.clone()))
            })
            .collect()
    }

    /// Ask who `names` (lowercase) are and remember the answers.
    fn ask(&self, names: &[String], now: u64) {
        #[derive(Deserialize)]
        struct Named {
            id: u64,
            name: String,
        }
        #[derive(Deserialize)]
        struct Found {
            #[serde(default)]
            characters: Vec<Named>,
        }
        let mut found: Vec<Named> = Vec::new();
        let mut asked: Vec<&String> = Vec::new();
        let chunks: Vec<&[String]> = names.chunks(NAMES).collect();
        let answers = in_parallel(&chunks, |names| self.post::<Found>("universe/ids", names));
        for (names, answer) in chunks.into_iter().zip(answers) {
            let Some(answer) = answer else { continue };
            found.extend(answer.characters);
            asked.extend(names);
        }
        let ids: Vec<u64> = found.iter().map(|f| f.id).collect();
        let activity = self.activity(&ids);
        let mut answers: HashMap<String, Answer> = asked
            .into_iter()
            .map(|name| {
                let nobody = Answer {
                    pilot: None,
                    asked: now,
                };
                (name.clone(), nobody)
            })
            .collect();
        for Named { id, name } in found {
            let (activity, asked) = match activity.get(&id) {
                Some(&activity) => (activity, now),
                // Not known: believe in them, and ask again next time.
                None => (Activity::Active, 0),
            };
            let pilot = Some(Pilot {
                id,
                name: name.clone(),
                activity,
            });
            answers.insert(name.to_lowercase(), Answer { pilot, asked });
        }
        if answers.is_empty() {
            return;
        }
        let mut all = self.answers.lock().unwrap();
        all.extend(answers);
        // Another Dopamisk may have learnt other names since.
        for (name, answer) in read_answers(&self.cache) {
            all.entry(name).or_insert(answer);
        }
        all.retain(|_, a| a.is_fresh(now));
        if let Err(e) = write_answers(&self.cache, &all) {
            eprintln!("Couldn't remember pilots' names: {e}");
        }
    }

    /// Those whose activity can't be told aren't in the answer.
    fn activity(&self, ids: &[u64]) -> HashMap<u64, Activity> {
        if ids.is_empty() {
            return HashMap::new();
        }
        let Some((mut known, rest)) = self.split_active(ids) else {
            return HashMap::new();
        };
        let blank = match self.blank.get() {
            Some(blank) => blank,
            None => match self.portrait(1) {
                Some(etag) => self.blank.get_or_init(|| etag),
                None => return known,
            },
        };
        let portraits = in_parallel(&rest, |&id| self.portrait(id));
        for (id, etag) in rest.into_iter().zip(portraits) {
            let Some(etag) = etag else { continue };
            let dormant = etag == *blank;
            known.insert(
                id,
                if dormant {
                    Activity::Dormant
                } else {
                    Activity::Inactive
                },
            );
        }
        known
    }

    /// The active ones of `ids`, and the rest. None if zKillboard
    /// doesn't say who is.
    fn split_active(&self, ids: &[u64]) -> Option<(HashMap<u64, Activity>, Vec<u64>)> {
        #[derive(Deserialize)]
        struct Recent {
            #[serde(rename = "characterID")]
            pilots: HashSet<u64>,
        }
        let mut active = self.active.lock().unwrap();
        let old = match &*active {
            Some((asked, Some(_))) => asked.elapsed() > Duration::from_secs(3600),
            Some((asked, None)) => asked.elapsed() > Duration::from_secs(60),
            None => true,
        };
        if old {
            let recent = self.zkillboard::<Recent>("recentactivity/");
            let recent = recent.map(|r| r.pilots);
            // Last hour's list is still good.
            let last = active.take().and_then(|(_, last)| last);
            *active = Some((Instant::now(), recent.or(last)));
        }
        let active = active.as_ref()?.1.as_ref()?;
        let (yes, no): (Vec<u64>, Vec<u64>) = ids.iter().partition(|id| active.contains(id));
        Some((
            yes.into_iter().map(|id| (id, Activity::Active)).collect(),
            no,
        ))
    }

    fn portrait(&self, id: u64) -> Option<String> {
        let url = format!("{IMAGES}/characters/{id}/portrait");
        let answer = self.send(self.client.head(url))?;
        Some(answer.headers().get("etag")?.to_str().ok()?.to_string())
    }

    /// Who these pilots fly for now. Those that couldn't be asked about
    /// aren't in the answer.
    pub fn affiliations(&self, pilots: &[u64]) -> HashMap<u64, Affiliation> {
        pilots
            .chunks(IDS)
            .filter_map(|ids| self.post::<Vec<Affiliation>>("characters/affiliation", &ids))
            .flatten()
            .map(|a| (a.pilot, a))
            .collect()
    }

    /// The names of pilots, corporations, alliances...
    pub fn names(&self, ids: &[u64]) -> HashMap<u64, String> {
        #[derive(Deserialize)]
        struct Named {
            id: u64,
            name: String,
        }
        // ESI refuses a list that has an ID twice.
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids.chunks(IDS)
            .filter_map(|ids| self.post::<Vec<Named>>("universe/names", &ids))
            .flatten()
            .map(|n| (n.id, n.name))
            .collect()
    }

    /// Ask ESI anything else: `path` without the slash before it. None if
    /// it didn't answer, which is logged.
    pub fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        let request = self.client.get(format!("{ESI}/{path}"));
        self.json(request.header("X-Compatibility-Date", ESI_DATE))
    }

    /// The same, of zKillboard: `path` as in its API's documentation.
    pub fn zkillboard<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        self.json(self.client.get(format!("{ZKILLBOARD}/{path}")))
    }

    /// How long nothing is asked, as the servers said to slow down: what's
    /// asked meanwhile gets no answer.
    pub fn quiet_for(&self) -> Option<Duration> {
        let until = (*self.quiet_until.lock().unwrap())?;
        until.checked_duration_since(Instant::now())
    }

    pub fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Option<T> {
        let request = self.client.post(format!("{ESI}/{path}"));
        self.json(request.header("X-Compatibility-Date", ESI_DATE).json(body))
    }

    fn json<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> Option<T> {
        let answer = self.send(request)?.json();
        answer
            .map_err(|e| eprintln!("Couldn't read EVE's answer: {}", e.without_url()))
            .ok()
    }

    fn send(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> Option<reqwest::blocking::Response> {
        let quiet = *self.quiet_until.lock().unwrap();
        if quiet.is_some_and(|until| Instant::now() < until) {
            return None;
        }
        let answer = match request.send() {
            Ok(answer) => answer,
            Err(e) => {
                eprintln!("Couldn't ask EVE's servers: {e}");
                if e.is_connect() {
                    // Offline: don't make everyone wait to hear the same.
                    *self.quiet_until.lock().unwrap() = Some(Instant::now() + TIMEOUT);
                }
                return None;
            }
        };
        let status = answer.status();
        if matches!(status.as_u16(), 420 | 429) {
            let header = |name: &str| answer.headers().get(name)?.to_str().ok()?.parse().ok();
            let wait = header("retry-after").or_else(|| header("x-esi-error-limit-reset"));
            let wait = Duration::from_secs(wait.unwrap_or(60).min(900));
            *self.quiet_until.lock().unwrap() = Some(Instant::now() + wait);
        }
        if !status.is_success() {
            eprintln!("{} answered {status}", answer.url());
            return None;
        }
        Some(answer)
    }
}

/// `ask` about each item, a few at the same time; the answers in the
/// items' order.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], ask: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut answers = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(item) = items.get(i) else {
                return answers;
            };
            answers.push((i, ask(item)));
        }
    };
    let mut answers: Vec<(usize, R)> = std::thread::scope(|scope| {
        let threads = PARALLEL.min(items.len());
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let join = |t: std::thread::ScopedJoinHandle<'_, _>| t.join().expect("asking panicked");
        threads.into_iter().flat_map(join).collect()
    });
    answers.sort_unstable_by_key(|&(i, _)| i);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// Nothing if the file isn't there or can't be read: it's only a cache.
fn read_answers(path: &Path) -> HashMap<String, Answer> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn write_answers(path: &Path, answers: &HashMap<String, Answer>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string(answers)?)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pilot_names() {
        for name in [
            "Ana",
            "Ana Prime",
            "Jean-Luc O'Neill",
            "A B C",
            "x 1 2",
            "007",
        ] {
            assert!(is_pilot_name(name), "{name}");
        }
        for name in [
            "", "ab", " Ana", "Ana ", "-Ana", "Ana'", "a  b", "a b c d", "Ana!", "Ana_B", "Zoé",
        ] {
            assert!(!is_pilot_name(name), "{name}");
        }
        assert!(!is_pilot_name(&"a".repeat(26)));
        assert!(!is_pilot_name(&format!("Ana {}", "a".repeat(36))));
    }

    #[test]
    fn remembers_answers_for_a_while() {
        let dir = std::env::temp_dir().join(format!("dopamisk-api-{}", std::process::id()));
        let path = dir.join("pilots.json");
        let pilot = |activity| {
            Some(Pilot {
                id: 7,
                name: "Ana Prime".into(),
                activity,
            })
        };
        let now = now();
        let asked = now - 2 * DAY;
        let answers = HashMap::from([
            (
                "ana prime".to_string(),
                Answer {
                    pilot: pilot(Activity::Active),
                    asked,
                },
            ),
            ("nobody".to_string(), Answer { pilot: None, asked }),
        ]);
        write_answers(&path, &answers).unwrap();
        let api = Api::new(&path);
        // Never ask the network in a test.
        *api.quiet_until.lock().unwrap() = Some(Instant::now() + Duration::from_secs(60));
        let names = ["Ana PRIME", "nobody", "somebody", "!"].map(String::from);
        let found = api.pilots(&names);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found["Ana PRIME"], pilot(Activity::Active));
        assert_eq!(found["nobody"], None);
        assert!(!found.contains_key("somebody"), "not asked, so not known");
        assert_eq!(found["!"], None);

        let fresh = |activity, days| {
            let asked = now - days * DAY;
            Answer {
                pilot: pilot(activity),
                asked,
            }
            .is_fresh(now)
        };
        assert!(fresh(Activity::Active, 29) && !fresh(Activity::Active, 31));
        assert!(fresh(Activity::Inactive, 0) && !fresh(Activity::Inactive, 2));
        assert!(fresh(Activity::Dormant, 6) && !fresh(Activity::Dormant, 8));
    }

    #[test]
    fn parallel_answers_are_in_order() {
        let items: Vec<u32> = (0..100).collect();
        assert_eq!(in_parallel(&items, |n| n * 2)[..3], [0, 2, 4]);
        assert_eq!(in_parallel(&items, |n| n * 2).len(), 100);
        assert!(in_parallel(&[0; 0], |n| *n).is_empty());
    }

    /// Asks the real servers. `cargo test -- --ignored eve_api`
    #[test]
    #[ignore]
    fn real_answers() {
        let dir = std::env::temp_dir().join(format!("dopamisk-api-real-{}", std::process::id()));
        let api = Api::new(&dir.join("pilots.json"));
        let names = ["chribba", "Zzqqxx Nobody Here"].map(String::from);
        let found = api.pilots(&names);
        assert_eq!(found["Zzqqxx Nobody Here"], None);
        let pilot = found["chribba"].as_ref().unwrap();
        println!("{pilot:?}");
        assert_eq!(pilot.name, "Chribba");
        assert!(api.answers.lock().unwrap()["chribba"].asked > 0);
        let flies_for = api.affiliations(&[pilot.id])[&pilot.id];
        let names = api.names(&[flies_for.corporation, flies_for.corporation]);
        println!("{names:?}");
        assert_eq!(names.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
