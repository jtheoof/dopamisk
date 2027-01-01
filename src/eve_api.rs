//! EVE's API (ESI). Without a login: who a pilot's name belongs to, and
//! their corporation and alliance. Only names seen in chat, read from the
//! game's windows or pasted for a scan are sent, and the IDs in what EVE
//! notifies the player's characters of, for their names. As a character that's logged in: go through
//! `crate::eve_login`, which has the tokens.
//!
//! Answers about pilots are remembered on disk, as most of the names
//! asked about are asked about again: half of a chat message's words
//! could be one.
//!
//! Everything here waits for the network: call it from a worker thread.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::eve_login::Token;

const ESI: &str = "https://esi.evetech.net";
/// The API as it was on that day: CCP keeps it answering so.
const ESI_DATE: &str = "2026-12-01";
const IMAGES: &str = "https://images.evetech.net";
const ZKILLBOARD: &str = "https://zkillboard.com/api";
const TIMEOUT: Duration = Duration::from_secs(10);
/// `url` for the log: the IDs in it may say what the player has, and where.
fn without_ids(url: &reqwest::Url) -> String {
    let path = url.path().split('/').map(|part| {
        let is_id = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if is_id {
            "…"
        } else {
            part
        }
    });
    let path: Vec<&str> = path.collect();
    format!("{}{}", url.host_str().unwrap_or_default(), path.join("/"))
}

/// The same for all that ESI counts together, whoever and whatever is in the
/// path: no ID of anything is left in it.
fn route_of(url: &reqwest::Url) -> String {
    let part = |part: &str| match part.bytes().any(|b| b.is_ascii_digit()) {
        true => "…".to_string(),
        false => part.to_string(),
    };
    let path: Vec<String> = url.path().split('/').map(part).collect();
    path.join("/")
}

/// Names per request: ESI takes 500, but about 40 ms for each, and more
/// than 10 s is too long.
const NAMES: usize = 25;
/// IDs per request, at most what ESI takes.
const IDS: usize = 1000;
/// So many lists of IDs may be refused in a row of questions: ESI allows 100
/// errors in a minute, for everything that asks.
const REFUSED: usize = 20;
/// Requests at the same time.
const PARALLEL: usize = 8;
const DAY: u64 = 24 * 3600;
/// Answers to a character are kept so long after they stopped counting, as
/// ESI may say that nothing changed since.
const KEPT: Duration = Duration::from_secs(3600);
/// How long who a pilot flies for counts: ESI has nothing newer before.
const FLYING: Duration = Duration::from_secs(3600);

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

/// Whose ID it is, as ESI's `universe/names` has it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Named {
    pub id: u64,
    pub name: String,
    /// "character", "corporation", "faction"...
    #[serde(default)]
    pub category: String,
}

/// What ESI said of a list of IDs.
#[derive(Debug, Clone, Default)]
pub struct Called {
    pub named: Vec<Named>,
    /// Nobody's: it doesn't know them.
    pub unknown: Vec<u64>,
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

/// Why ESI didn't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silent {
    /// It's offline, busy, or it refused.
    NoAnswer,
    /// The character may not see it, such as a structure they can't dock at.
    Forbidden,
    /// There's nothing there, such as the fleet of one who isn't in any.
    Nothing,
}

/// What ESI last told a character.
struct Kept {
    body: Arc<str>,
    etag: Option<String>,
    /// How many pages the whole has.
    pages: u32,
    /// Since when it's been so, as ESI says it: the same for all the pages
    /// of one list.
    modified: Option<String>,
    /// It isn't asked again before then.
    until: Instant,
}

#[derive(Default)]
struct Told {
    kept: Option<Kept>,
    /// When ESI last didn't say, and why.
    failed: Option<(Instant, Silent)>,
}

/// A whole list that has pages.
#[derive(Debug, PartialEq)]
pub struct Listed<T> {
    pub items: Vec<T>,
    /// Since when it's been so, in Unix time.
    pub modified: Option<i64>,
    /// ESI has nothing newer before then.
    pub until: Instant,
}

/// A page, and what tells whether it goes with another.
struct Page<T> {
    items: Vec<T>,
    pages: u32,
    modified: Option<String>,
    until: Instant,
}

/// The same question waits for its answer instead of being asked twice.
type Question = Arc<Mutex<Told>>;

/// At most so many pages of a list: ESI has a thousand items on each.
const PAGES: u32 = 1000;

/// What ESI didn't answer isn't asked again for that long: each one who asks
/// would wait in turn.
const FAILED: Duration = Duration::from_secs(10);

pub struct Api {
    /// Where ESI is.
    esi: String,
    client: reqwest::blocking::Client,
    /// For what's asked with a token: see [`careful_client`].
    careful: reqwest::blocking::Client,
    /// By character and path. In memory only: it's the character's.
    told: Mutex<HashMap<(u64, String), Question>>,
    cache: PathBuf,
    /// By lowercase name.
    answers: Mutex<HashMap<String, Answer>>,
    /// Who pilots fly for, and when that was asked.
    flying: Mutex<HashMap<u64, (Affiliation, Instant)>>,
    /// Who was on a killmail lately, and when that was asked.
    active: Mutex<Option<(Instant, Option<HashSet<u64>>)>>,
    /// The ETag of the portrait a pilot without one has.
    blank: OnceLock<String>,
    /// Nothing is asked before then: the servers said to slow down.
    quiet_until: Mutex<Option<Instant>>,
    limits: Mutex<Limits>,
}

/// ESI counts what each character asks by groups of routes. Who asked for too
/// much of one gets nothing of that one, and the rest as before.
#[derive(Default)]
struct Limits {
    /// The groups, by route: ESI says them with its answers.
    groups: HashMap<String, String>,
    /// Who isn't to ask for which group before when. 0: without a login.
    quiet: HashMap<(u64, String), Instant>,
}

impl Limits {
    fn is_quiet(&self, who: u64, route: &str) -> bool {
        let group = self.groups.get(route);
        let until = group.and_then(|group| self.quiet.get(&(who, group.clone())));
        until.is_some_and(|until| Instant::now() < *until)
    }
}

impl Api {
    /// The one everything in this process shares.
    pub fn shared() -> &'static Api {
        static API: OnceLock<Api> = OnceLock::new();
        API.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            let mut api = Api::new(&dir.join("dopamisk").join("pilots.json"));
            if let Some(fake) = fake_eve() {
                api.esi = fake;
            }
            api
        })
    }

    /// One that asks `esi`, a made-up server.
    #[cfg(test)]
    pub fn of(esi: &str) -> Api {
        let mut api = Api::new(Path::new("/nonexistent/pilots.json"));
        api.esi = esi.to_string();
        api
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
            esi: ESI.into(),
            client,
            careful: careful_client(),
            told: Mutex::default(),
            cache: cache.to_path_buf(),
            answers: Mutex::new(read_answers(cache)),
            flying: Mutex::default(),
            active: Mutex::default(),
            blank: OnceLock::new(),
            quiet_until: Mutex::default(),
            limits: Mutex::default(),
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
        // Who they fly for is wanted next, so it's asked for meanwhile.
        let activity = std::thread::scope(|scope| {
            scope.spawn(|| self.affiliations(&ids));
            self.activity(&ids)
        });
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
        if !answers.is_empty() {
            self.remember(answers, now);
        }
    }

    fn remember(&self, answers: HashMap<String, Answer>, now: u64) {
        let mut all = self.answers.lock().unwrap();
        all.extend(answers);
        // Another Dopamisk may have learnt other names since.
        for (name, answer) in read_answers(&self.cache) {
            let known = all.entry(name).or_insert_with(|| answer.clone());
            if known.asked == 0 {
                *known = answer;
            }
        }
        // Those to ask again next time count until then, here only.
        all.retain(|_, a| a.is_fresh(now) || a.asked == 0);
        let settled = all.iter().filter(|(_, a)| a.asked > 0);
        let settled = settled.map(|(n, a)| (n.clone(), a.clone())).collect();
        if let Err(e) = write_answers(&self.cache, &settled) {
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

    /// Who these pilots fly for, as ESI says once an hour. Those that
    /// couldn't be asked about aren't in the answer.
    pub fn affiliations(&self, pilots: &[u64]) -> HashMap<u64, Affiliation> {
        let mut known: HashMap<u64, Affiliation> = {
            let mut all = self.flying.lock().unwrap();
            all.retain(|_, (_, asked)| asked.elapsed() < FLYING);
            let of = |id: &u64| Some((*id, all.get(id)?.0));
            pilots.iter().filter_map(of).collect()
        };
        let mut unknown = pilots.to_vec();
        unknown.retain(|id| !known.contains_key(id));
        // ESI refuses a list that has an ID twice.
        unknown.sort_unstable();
        unknown.dedup();
        let asked = Instant::now();
        for ids in unknown.chunks(IDS) {
            let answer: Option<Vec<Affiliation>> = self.post("characters/affiliation", &ids);
            for who in answer.into_iter().flatten() {
                known.insert(who.pilot, who);
                (self.flying.lock().unwrap()).insert(who.pilot, (who, asked));
            }
        }
        known
    }

    /// The same, of those asked about lately, without asking.
    pub fn known_affiliations(&self, pilots: &[u64]) -> Vec<Affiliation> {
        let all = self.flying.lock().unwrap();
        let fresh = |id: &u64| all.get(id).filter(|(_, asked)| asked.elapsed() < FLYING);
        pilots.iter().filter_map(|id| Some(fresh(id)?.0)).collect()
    }

    /// The names of pilots, corporations, alliances...
    pub fn names(&self, ids: &[u64]) -> HashMap<u64, String> {
        let named = self.named(ids).named.into_iter();
        named.map(|n| (n.id, n.name)).collect()
    }

    /// The same, with what each is. ESI refuses a whole list for one ID it
    /// doesn't know: it's halved until that one is found.
    pub fn named(&self, ids: &[u64]) -> Called {
        // It also refuses one that has an ID twice.
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let (mut called, mut refused) = (Called::default(), 0);
        let mut lists: Vec<&[u64]> = ids.chunks(IDS).collect();
        while let Some(ids) = lists.pop() {
            match self.named_at_once(ids) {
                Some(Some(named)) => {
                    called.named.extend(named);
                    continue;
                }
                // The others may be answered.
                None => continue,
                Some(None) if ids.len() == 1 => called.unknown.push(ids[0]),
                Some(None) => {
                    let (some, others) = ids.split_at(ids.len() / 2);
                    lists.extend([some, others]);
                }
            }
            refused += 1;
            if refused >= REFUSED {
                break;
            }
        }
        called
    }

    /// None without an answer, and none in it if ESI refuses them all.
    fn named_at_once(&self, ids: &[u64]) -> Option<Option<Vec<Named>>> {
        let request = self.client.post(format!("{}/universe/names", self.esi));
        let request = request.header("X-Compatibility-Date", ESI_DATE);
        let answer = self.answer(request.json(ids))?;
        match answer.status() {
            status if status.is_success() => Some(Some(answer.json().ok()?)),
            status if matches!(status.as_u16(), 400 | 404) => Some(None),
            status => {
                eprintln!("{} answered {status}", without_ids(answer.url()));
                None
            }
        }
    }

    /// Ask ESI anything else: `path` without the slash before it. None if
    /// it didn't answer, which is logged.
    pub fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        self.get_of(path, ESI_DATE)
    }

    /// The same, of ESI as it was on another day.
    pub fn get_of<T: serde::de::DeserializeOwned>(&self, path: &str, date: &str) -> Option<T> {
        let request = self.client.get(format!("{}/{path}", self.esi));
        self.json(request.header("X-Compatibility-Date", date))
    }

    /// The same, of zKillboard: `path` as in its API's documentation.
    pub fn zkillboard<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        self.json(self.client.get(format!("{ZKILLBOARD}/{path}")))
    }

    /// A picture from EVE's image server: `path` as in its documentation.
    /// Nothing in it: the server has none.
    pub fn image(&self, path: &str) -> Option<Vec<u8>> {
        let answer = self.answer(self.client.get(format!("{IMAGES}/{path}")))?;
        match answer.status().as_u16() {
            200 => Some(answer.bytes().ok()?.to_vec()),
            // It doesn't know the ID, or has no such picture of it.
            400 | 404 => Some(Vec::new()),
            status => {
                eprintln!("{IMAGES} answered {status}");
                None
            }
        }
    }

    /// How long nothing is asked, as the servers said to slow down: what's
    /// asked meanwhile gets no answer.
    pub fn quiet_for(&self) -> Option<Duration> {
        let until = (*self.quiet_until.lock().unwrap())?;
        until.checked_duration_since(Instant::now())
    }

    /// Ask as `character`. `token` gives theirs, once it's needed: an
    /// answer that still counts is given again without asking. It's called
    /// again, with true, when ESI doesn't take the first one.
    ///
    /// Call it through `eve_login::Logins::get`.
    pub fn get_as<T: serde::de::DeserializeOwned, E: From<Silent>>(
        &self,
        character: u64,
        path: &str,
        mut token: impl FnMut(bool) -> Result<Token, E>,
    ) -> Result<T, E> {
        let token = |again| token(again).map(Some);
        self.told(character, path, token, |kept| kept.body.clone())
            .and_then(|body| Ok(read(&body)?))
    }

    /// Ask what anybody may, again and again: what didn't change isn't sent
    /// again. Also until when it counts: before that the same is given
    /// without asking.
    pub fn watch<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<(T, Instant), Silent> {
        let token = |_| Ok::<_, Silent>(None);
        let (body, until) = self.told(0, path, token, |k| (k.body.clone(), k.until))?;
        Ok((read(&body)?, until))
    }

    /// The same, of a list that comes in pages: all of them.
    ///
    /// Call it through `eve_login::Logins::list`.
    pub fn list_as<T, E>(
        &self,
        character: u64,
        path: &str,
        token: impl Fn(bool) -> Result<Token, E> + Sync,
    ) -> Result<Listed<T>, E>
    where
        T: serde::de::DeserializeOwned + Send,
        E: From<Silent> + Send,
    {
        let token = |again| token(again).map(Some);
        let page = |n: &u32| -> Result<Page<T>, E> {
            let path = format!("{path}?page={n}");
            let kept = self.told(character, &path, &token, |k| {
                (k.body.clone(), k.pages, k.modified.clone(), k.until)
            });
            let (body, pages, modified, until) = kept?;
            Ok(Page {
                items: read(&body)?,
                pages,
                modified,
                until,
            })
        };
        for _ in 0..2 {
            let first = page(&1)?;
            let rest: Vec<u32> = (2..=first.pages).collect();
            // One that's missing is enough to give up: the others would only
            // count against the limits.
            let gave_up = AtomicBool::new(false);
            let next = |n: &u32| {
                if gave_up.load(Ordering::Relaxed) {
                    return Err(Silent::NoAnswer.into());
                }
                let page = page(n);
                gave_up.fetch_or(page.is_err(), Ordering::Relaxed);
                page
            };
            let rest: Result<Vec<Page<T>>, E> = in_parallel(&rest, next).into_iter().collect();
            let rest = rest?;
            // ESI made a new list meanwhile: something could be missing, or
            // there twice.
            let same = |p: &Page<T>| p.modified == first.modified && p.pages == first.pages;
            if !rest.iter().all(same) {
                self.forget_list(character, path);
                continue;
            }
            let modified = first.modified.as_deref();
            let modified = modified.and_then(|m| httpdate::parse_http_date(m).ok());
            let modified = modified.and_then(|m| m.duration_since(UNIX_EPOCH).ok());
            let until = rest.iter().map(|p| p.until).fold(first.until, Instant::min);
            let rest = rest.into_iter().flat_map(|p| p.items);
            return Ok(Listed {
                items: first.items.into_iter().chain(rest).collect(),
                modified: modified.map(|m| m.as_secs() as i64),
                until,
            });
        }
        Err(Silent::NoAnswer.into())
    }

    /// What `character` was told about `path`, after asking if that doesn't
    /// count any more. 0, who has no token: what anybody may ask.
    fn told<R, E: From<Silent>>(
        &self,
        character: u64,
        path: &str,
        mut token: impl FnMut(bool) -> Result<Option<Token>, E>,
        take: impl FnOnce(&Kept) -> R,
    ) -> Result<R, E> {
        let question = {
            let mut told = self.told.lock().unwrap();
            let now = Instant::now();
            // One that's locked is being asked.
            told.retain(|_, q| {
                let kept = q.try_lock().map(|t| t.kept.as_ref().map(|k| k.until));
                kept.map_or(true, |k| k.is_none_or(|until| now < until + KEPT))
            });
            told.entry((character, path.to_string()))
                .or_default()
                .clone()
        };
        // Poisoned: the one who asked panicked, and kept nothing half done.
        let mut told = question.lock().unwrap_or_else(|e| e.into_inner());
        if told.kept.as_ref().is_none_or(|k| Instant::now() >= k.until) {
            if let Some((_, why)) = told.failed.filter(|(at, _)| at.elapsed() < FAILED) {
                return Err(why.into());
            }
            self.ask_as(character, path, &mut told, &mut token)?;
        }
        let kept = told.kept.as_ref().ok_or(Silent::NoAnswer)?;
        Ok(take(kept))
    }

    fn ask_as<E: From<Silent>>(
        &self,
        character: u64,
        path: &str,
        told: &mut Told,
        token: &mut impl FnMut(bool) -> Result<Option<Token>, E>,
    ) -> Result<(), E> {
        for again in [false, true] {
            let token = token(again)?;
            let Told { kept, failed } = &mut *told;
            let mut request = (self.careful.get(format!("{}/{path}", self.esi)))
                .header("X-Compatibility-Date", ESI_DATE);
            if let Some(token) = &token {
                request = request.bearer_auth(token.reveal());
            }
            let etag = kept.as_ref().and_then(|k| k.etag.as_ref());
            if let Some(etag) = etag {
                request = request.header("If-None-Match", etag);
            }
            let answer = self.answer_to(character, request);
            // Until it turns out to be one.
            *failed = Some((Instant::now(), Silent::NoAnswer));
            let answer = answer.ok_or(Silent::NoAnswer)?;
            let until = Instant::now() + good_for(answer.headers());
            let header = |name: &str| {
                let value = answer.headers().get(name)?.to_str().ok()?;
                Some(value.to_string())
            };
            let modified = header("last-modified");
            match (answer.status().as_u16(), kept.as_mut()) {
                (304, Some(kept)) => {
                    kept.until = until;
                    if modified.is_some() {
                        kept.modified = modified;
                    }
                }
                (200, _) => {
                    let etag = header("etag");
                    let pages = header("x-pages").and_then(|p| p.parse().ok());
                    let body = body_of(answer)?;
                    *kept = Some(Kept {
                        body: body.into(),
                        etag,
                        pages: pages.unwrap_or(1).min(PAGES),
                        modified,
                        until,
                    });
                }
                (401, _) if !again && token.is_some() => continue,
                (403, _) => {
                    *failed = Some((Instant::now(), Silent::Forbidden));
                    return Err(Silent::Forbidden.into());
                }
                // Whoever asked says it, if it isn't as it should be.
                (404, _) => {
                    *failed = Some((Instant::now(), Silent::Nothing));
                    return Err(Silent::Nothing.into());
                }
                (status, _) => {
                    match token {
                        Some(_) => refused(status),
                        None => eprintln!("ESI answered {status} about {path}"),
                    }
                    return Err(Silent::NoAnswer.into());
                }
            }
            *failed = None;
            return Ok(());
        }
        Err(Silent::NoAnswer.into())
    }

    /// Send something as a character, and give what's answered: nothing is
    /// kept. The rest is as for [`Api::get_as`]. It's sent again only
    /// if ESI didn't take the token, and so did nothing with it.
    ///
    /// Call it through `eve_login::Logins::post`.
    pub fn post_as<E: From<Silent>>(
        &self,
        character: u64,
        path: &str,
        body: Option<&serde_json::Value>,
        mut token: impl FnMut(bool) -> Result<Token, E>,
    ) -> Result<String, E> {
        for again in [false, true] {
            let mut request = (self.careful.post(format!("{}/{path}", self.esi)))
                .header("X-Compatibility-Date", ESI_DATE)
                .bearer_auth(token(again)?.reveal());
            request = match body {
                Some(body) => request.json(body),
                // The server wants to hear that there's none.
                None => request.header("Content-Length", "0"),
            };
            let answer = self.answer_to(character, request).ok_or(Silent::NoAnswer)?;
            match answer.status().as_u16() {
                200..=299 => return Ok(body_of(answer)?),
                401 if !again => continue,
                403 => return Err(Silent::Forbidden.into()),
                status => {
                    refused(status);
                    return Err(Silent::NoAnswer.into());
                }
            }
        }
        Err(Silent::NoAnswer.into())
    }

    /// Forget the pages of a list.
    fn forget_list(&self, character: u64, path: &str) {
        let mut told = self.told.lock().unwrap();
        told.retain(|(c, p), _| *c != character || p.split('?').next() != Some(path));
    }

    /// Forget what `character` was told.
    pub fn forget(&self, character: u64) {
        self.told
            .lock()
            .unwrap()
            .retain(|(c, _), _| *c != character);
    }

    /// Forget what anybody was told about the paths that `gone` picks.
    pub fn forget_paths(&self, gone: impl Fn(&str) -> bool) {
        let mut told = self.told.lock().unwrap();
        told.retain(|(_, path), _| !gone(path));
    }

    /// The paths of which something is kept.
    #[cfg(test)]
    pub fn kept_paths(&self) -> Vec<String> {
        let told = self.told.lock().unwrap();
        told.keys().map(|(_, path)| path.clone()).collect()
    }

    pub fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Option<T> {
        let request = self.client.post(format!("{}/{path}", self.esi));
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
        let answer = self.answer(request)?;
        let status = answer.status();
        if !status.is_success() {
            eprintln!("{} answered {status}", without_ids(answer.url()));
            return None;
        }
        Some(answer)
    }

    /// What's answered, be it an error. None if there's no answer, or
    /// nothing may be asked now.
    fn answer(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> Option<reqwest::blocking::Response> {
        self.answer_to(0, request)
    }

    /// The same, for what's asked as `who`.
    fn answer_to(
        &self,
        who: u64,
        request: reqwest::blocking::RequestBuilder,
    ) -> Option<reqwest::blocking::Response> {
        let quiet = *self.quiet_until.lock().unwrap();
        if quiet.is_some_and(|until| Instant::now() < until) {
            return None;
        }
        let (client, request) = request.build_split();
        let request = request.ok()?;
        let route = route_of(request.url());
        if self.limits.lock().unwrap().is_quiet(who, &route) {
            return None;
        }
        let answer = match client.execute(request) {
            Ok(answer) => answer,
            Err(e) => {
                let offline = e.is_connect();
                // The path may say who the user's characters are.
                let host = e.url().and_then(|u| u.host_str()).unwrap_or_default();
                let host = host.to_string();
                eprintln!("Couldn't ask {host}: {}", e.without_url());
                if offline {
                    // Offline: don't make everyone wait to hear the same.
                    *self.quiet_until.lock().unwrap() = Some(Instant::now() + TIMEOUT);
                }
                return None;
            }
        };
        let header = |name: &str| answer.headers().get(name)?.to_str().ok();
        let group = header("x-ratelimit-group").map(String::from);
        if let Some(group) = &group {
            let mut limits = self.limits.lock().unwrap();
            if limits.groups.get(&route) != Some(group) {
                limits.groups.insert(route, group.clone());
            }
        }
        let status = answer.status().as_u16();
        if matches!(status, 420 | 429) {
            let seconds = |name| header(name)?.parse().ok();
            let wait = seconds("retry-after").or_else(|| seconds("x-esi-error-limit-reset"));
            let until = Instant::now() + Duration::from_secs(wait.unwrap_or(60).min(900));
            match group.filter(|_| status == 429) {
                Some(group) => {
                    let mut limits = self.limits.lock().unwrap();
                    limits.quiet.insert((who, group), until);
                }
                // It may be about anything.
                None => *self.quiet_until.lock().unwrap() = Some(until),
            }
        }
        Some(answer)
    }
}

/// For requests with a token in them: it goes to the server they're for, and
/// nowhere else that one may say.
pub fn careful_client() -> reqwest::blocking::Client {
    careful()
        .https_only(!cfg!(test) && fake_eve().is_none())
        .build()
        // The default one wouldn't be careful.
        .expect("a client for HTTPS")
}

/// The same, for a website on this computer: plain HTTP may go there, and
/// never through a proxy, which would read it.
pub fn careful_client_here() -> reqwest::blocking::Client {
    careful()
        .no_proxy()
        .build()
        .expect("a client for this computer")
}

fn careful() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("dopamisk")
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
}

/// A made-up EVE on this computer, to try Dopamisk with, at the address in
/// `DOPAMISK_FAKE_EVE` ("http://127.0.0.1:8080"). Never in a release: tokens
/// would go there.
pub fn fake_eve() -> Option<String> {
    if !cfg!(debug_assertions) || cfg!(test) {
        return None;
    }
    let fake = std::env::var("DOPAMISK_FAKE_EVE").ok()?;
    let port = fake.strip_prefix("http://127.0.0.1:")?;
    port.parse::<u16>().ok().map(|_| fake)
}

/// What's in an answer, if it isn't absurdly long.
fn body_of(answer: reqwest::blocking::Response) -> Result<String, Silent> {
    // A page of a thousand assets is 250 KB.
    const LONGEST: u64 = 16 << 20;
    let mut body = String::new();
    let read = answer.take(LONGEST + 1).read_to_string(&mut body);
    match read {
        Ok(n) if n as u64 <= LONGEST => Ok(body),
        _ => Err(Silent::NoAnswer),
    }
}

/// What ESI told a character, or sent back to them.
pub fn read<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, Silent> {
    serde_json::from_str(body).map_err(|e| {
        // Not what it says: that's the character's.
        eprintln!("Couldn't read EVE's answer, at its column {}", e.column());
        Silent::NoAnswer
    })
}

/// Without the address: it says whose character it is.
pub fn refused(status: u16) {
    eprintln!("ESI answered {status} to a character");
}

/// For how long an answer counts, by the server's own clock.
fn good_for(headers: &reqwest::header::HeaderMap) -> Duration {
    let text = |name: &str| headers.get(name)?.to_str().ok();
    let max_age = || {
        let cache = text("cache-control")?;
        let age = cache
            .split(',')
            .find_map(|p| p.trim().strip_prefix("max-age="))?;
        // What it has spent in a cache on the way.
        let spent = text("age").and_then(|a| a.parse().ok()).unwrap_or(0);
        Some(Duration::from_secs(
            age.parse::<u64>().ok()?.saturating_sub(spent),
        ))
    };
    let expires = || {
        let date = |name: &str| httpdate::parse_http_date(text(name)?).ok();
        date("expires")?.duration_since(date("date")?).ok()
    };
    let good = expires().or_else(max_age).unwrap_or_default();
    good.min(Duration::from_secs(DAY))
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
    fn no_ids_in_the_log() {
        let said = |url: &str| without_ids(&url.parse().unwrap());
        assert_eq!(
            said("https://esi.evetech.net/universe/planets/40000002?a=1"),
            "esi.evetech.net/universe/planets/…"
        );
        assert_eq!(
            said("https://esi.evetech.net/universe/ids/"),
            "esi.evetech.net/universe/ids/"
        );
    }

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
    fn who_pilots_fly_for_is_asked_once_an_hour() {
        // Nobody answers there.
        let api = Api::of("http://127.0.0.1:1");
        let who = Affiliation {
            pilot: 1,
            corporation: 98_000_001,
            alliance: None,
            faction: None,
        };
        api.flying.lock().unwrap().insert(1, (who, Instant::now()));
        assert_eq!(api.affiliations(&[1, 2, 2]), [(1, who)].into());
        assert_eq!(api.known_affiliations(&[1, 2]), [who]);
        let old = Instant::now().checked_sub(FLYING).unwrap();
        api.flying.lock().unwrap().insert(1, (who, old));
        assert!(api.known_affiliations(&[1]).is_empty());
        assert!(api.affiliations(&[1]).is_empty());
    }

    #[test]
    fn remembers_answers_for_a_while() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("cache/pilots.json");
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
    fn believes_in_a_pilot_whose_activity_is_not_known() {
        // Nobody answers there: zKillboard may be down alone, too.
        let api = Api::of("http://127.0.0.1:1");
        let pilot = Some(Pilot {
            id: 7,
            name: "Jane Example".into(),
            activity: Activity::Active,
        });
        let answer = Answer { pilot, asked: 0 };
        api.remember(HashMap::from([("jane example".into(), answer)]), now());
        let found = api.pilots(&["Jane Example".to_string()]);
        assert_eq!(found["Jane Example"].as_ref().unwrap().id, 7);
    }

    #[test]
    fn an_answer_counts_as_long_as_the_server_says() {
        let good = |headers: &[(&'static str, &str)]| {
            let headers = headers.iter().map(|(name, value)| {
                let name = reqwest::header::HeaderName::from_static(name);
                (name, value.parse().unwrap())
            });
            good_for(&headers.collect()).as_secs()
        };
        let date = ("date", "Fri, 18 Dec 2026 10:00:00 GMT");
        let expires = ("expires", "Fri, 18 Dec 2026 10:00:05 GMT");
        assert_eq!(good(&[date, expires]), 5);
        assert_eq!(good(&[date, expires, ("cache-control", "max-age=9")]), 5);
        assert_eq!(good(&[("cache-control", "private, max-age=60")]), 60);
        assert_eq!(good(&[("cache-control", "max-age=60"), ("age", "20")]), 40);
        assert_eq!(good(&[("expires", "0"), date]), 0);
        assert_eq!(good(&[]), 0);
    }

    #[test]
    fn parallel_answers_are_in_order() {
        let items: Vec<u32> = (0..100).collect();
        assert_eq!(in_parallel(&items, |n| n * 2)[..3], [0, 2, 4]);
        assert_eq!(in_parallel(&items, |n| n * 2).len(), 100);
        assert!(in_parallel(&[0; 0], |n| *n).is_empty());
    }

    /// An ESI that knows all IDs but 13, and how many lists it was asked for.
    fn names_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let line = line.trim().to_lowercase();
                    if let Some(n) = line.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let ids: Vec<u64> = serde_json::from_slice(&body).unwrap();
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let named =
                    |id: &u64| format!(r#"{{"id":{id},"name":"N{id}","category":"character"}}"#);
                let (status, body) = match ids.contains(&13) {
                    true => ("404 Not Found", "{}".to_string()),
                    false => {
                        let all: Vec<String> = ids.iter().map(named).collect();
                        ("200 OK", format!("[{}]", all.join(",")))
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let stream = stream.get_mut();
                stream.write_all((head + &body).as_bytes()).unwrap();
            }
        });
        (address, asked)
    }

    #[test]
    fn one_unknown_id_costs_no_other_its_name() {
        let (esi, asked) = names_server();
        let ids: Vec<u64> = (1..=2500).collect();
        let called = Api::of(&esi).named(&ids);
        assert_eq!(called.unknown, [13]);
        assert_eq!(called.named.len(), 2499);
        let asked = asked.load(std::sync::atomic::Ordering::Relaxed);
        assert!(asked < 25, "{asked}");
    }

    /// An ESI that had enough questions about projects, but of nothing else.
    /// `group`: whether it says what it counts them with.
    fn full_server(group: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let paths = asked.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut lines = stream.by_ref().lines().map_while(Result::ok);
                let first = lines.next().unwrap();
                let path = first.split(' ').nth(1).unwrap().to_string();
                let _ = lines.find(|l| l.is_empty());
                let (status, group) = match (path.contains("projects"), group) {
                    (true, true) => ("429 No", "X-Ratelimit-Group: corp-project\r\n"),
                    (true, false) => ("429 No", ""),
                    (false, _) => ("200 OK", "X-Ratelimit-Group: char-notification\r\n"),
                };
                paths.lock().unwrap().push(path);
                let answer = format!(
                    "HTTP/1.1 {status}\r\n{group}Retry-After: 900\r\n\
                     Content-Length: 2\r\nConnection: close\r\n\r\n[]"
                );
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        (address, asked)
    }

    #[test]
    fn too_many_questions_of_one_kind_silence_only_those() {
        let ask = |api: &Api, who: u64, path: &str| {
            let token = |_| Ok::<_, Silent>(Token::new("access".into()));
            api.get_as::<Vec<u8>, _>(who, path, token)
        };
        let (esi, asked) = full_server(true);
        let api = Api::of(&esi);
        let count = || asked.lock().unwrap().len();
        let no_answer = Err(Silent::NoAnswer);
        assert_eq!(ask(&api, 7, "corporations/98000001/projects"), no_answer);
        // Another path of the same kind, which isn't sent.
        assert_eq!(ask(&api, 7, "corporations/98000002/projects"), no_answer);
        assert_eq!(count(), 1);
        assert_eq!(ask(&api, 7, "characters/7/notifications"), Ok(vec![]));
        assert_eq!((count(), api.quiet_for()), (2, None));
        // ESI counts the others by themselves.
        assert_eq!(ask(&api, 8, "corporations/98000001/projects"), no_answer);
        assert_eq!(count(), 3);
        // What's sent counts for whoever sends it, too.
        let send = |who: u64| {
            let token = |_| Ok::<_, Silent>(Token::new("access".into()));
            api.post_as(who, "corporations/98000001/projects", None, token)
        };
        assert_eq!((send(7), count()), (Err(Silent::NoAnswer), 3));
        assert_eq!((send(9), count()), (Err(Silent::NoAnswer), 4));
        assert_eq!((send(9), count()), (Err(Silent::NoAnswer), 4));
        assert_eq!(api.quiet_for(), None);

        let (esi, _) = full_server(false);
        let api = Api::of(&esi);
        assert_eq!(ask(&api, 7, "corporations/98000001/projects"), no_answer);
        assert!(api.quiet_for().is_some());
        assert_eq!(ask(&api, 7, "characters/7/notifications"), no_answer);
    }

    /// An ESI whose answer has an ETag and counts for no time at all: 200 once,
    /// then 304 to who has it, then an error. What it was asked, in order.
    fn tagged_server() -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let requests = asked.clone();
        std::thread::spawn(move || {
            for (i, stream) in server.incoming().enumerate() {
                let mut stream = BufReader::new(stream.unwrap());
                let lines = stream.by_ref().lines().map_while(Result::ok);
                let head: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
                let head = head.join("\n").to_lowercase();
                let (status, body) = match i {
                    0 => ("200 OK", "[1,2]"),
                    1 if head.contains("if-none-match: \"a1\"") => ("304 Not Modified", ""),
                    _ => ("500 No", "{}"),
                };
                requests.lock().unwrap().push(head);
                let answer = format!(
                    "HTTP/1.1 {status}\r\nETag: \"a1\"\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        (address, asked)
    }

    #[test]
    fn what_anybody_may_ask_is_sent_again_only_if_it_changed() {
        let (esi, asked) = tagged_server();
        let api = Api::of(&esi);
        let ask = || {
            api.watch::<Vec<u8>>("sovereignty/campaigns")
                .map(|(a, _)| a)
        };
        assert_eq!(ask(), Ok(vec![1, 2]));
        assert_eq!(ask(), Ok(vec![1, 2]));
        // An error isn't the last answer again.
        assert_eq!(ask(), Err(Silent::NoAnswer));
        // Nor is it asked again at once.
        assert_eq!(ask(), Err(Silent::NoAnswer));
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 3);
        assert!(!asked.iter().any(|head| head.contains("authorization")));
    }

    #[test]
    fn a_route_has_nothing_in_it_that_tells_what_was_asked_for() {
        let route =
            |path: &str| route_of(&format!("https://esi.evetech.net{path}").parse().unwrap());
        assert_eq!(route("/characters/7/location"), "/characters/…/location");
        assert_eq!(
            route("/corporations/98000001/projects/aaaaaaaa-0000-4000-8000-000000000001?a=b"),
            "/corporations/…/projects/…"
        );
    }

    /// Asks the real servers. `cargo test -- --ignored eve_api`
    #[test]
    #[ignore]
    fn real_answers() {
        let dir = crate::test_dir::TestDir::new();
        let api = Api::new(&dir.join("cache/pilots.json"));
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
    }
}
