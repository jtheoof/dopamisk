//! The kills of all of New Eden as zKillboard gets them, in the order it
//! does: each has a number, and the next one isn't there until it
//! happens. It's a minute or two behind the game.

use super::chat_log::parse_time;
use super::positions::now;
use crate::eve_api::{Affiliation, Api};
use crate::eve_data;
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

const FEED: &str = "https://r2z2.zkillboard.com/ephemeral";
/// Before looking again for a kill that isn't there yet, at least: that much
/// longer each time, up to `MAX_POLL`. Its documentation asks for both
/// (<https://zkillboard.com/api/docs/>).
const POLL: Duration = Duration::from_secs(6);
const MAX_POLL: Duration = Duration::from_secs(30);
/// Between two kills that are there already.
const NEXT: Duration = Duration::from_millis(100);
/// Between two kills of the past, read to know what happened just before.
const PAST: Duration = Duration::from_millis(500);
/// After a failure, twice as long after each one more, up to `MAX_RETRY`.
/// zKillboard blocks those who ask on.
const RETRY: Duration = Duration::from_secs(10);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// It may ask for longer, but no more than this counts.
const MAX_ASKED: Duration = Duration::from_secs(24 * 3600);
/// With no new kill for this long, the count may have moved on. Asking for
/// the count more than every few minutes gets one blocked too.
const STALLED: Duration = Duration::from_secs(300);
/// Without an answer for this long, kills are missing.
const MISSING: Duration = Duration::from_secs(180);
/// How far back to read to begin with, at most, in seconds.
const MAX_PAST: i64 = 900;
/// Answers for a kill that can't be read before going on without it.
const MAX_UNREADABLE: u32 = 2;
/// Kills of the past missing in a row before giving up on them.
const MAX_MISSING: u32 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Kill {
    /// As in `https://zkillboard.com/kill/<id>/`.
    pub id: u64,
    /// Unix time.
    pub time: i64,
    /// Index in the universe.
    pub system: usize,
    /// The type of what was lost, mostly a ship.
    pub lost: u32,
    /// Nobody for a structure.
    pub victim: Option<Pilot>,
    pub attackers: Vec<Pilot>,
    /// The attackers' ships: their type, and how many.
    pub ships: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pilot {
    pub id: u64,
    pub name: String,
    pub corporation: Option<u64>,
    pub alliance: Option<u64>,
    /// What they flew, if it's a ship: for the victim, it's what was lost.
    pub ship: Option<u32>,
}

impl Pilot {
    pub fn who(&self) -> Option<Affiliation> {
        Some(Affiliation {
            pilot: self.id,
            corporation: self.corporation?,
            alliance: self.alliance,
            faction: None,
        })
    }

    /// Nobody in particular, for tests.
    #[cfg(test)]
    pub fn made_up(id: u64, name: &str) -> Pilot {
        Pilot {
            id,
            name: name.into(),
            corporation: None,
            alliance: None,
            ship: None,
        }
    }
}

#[derive(Deserialize)]
struct Posted {
    killmail_id: u64,
    /// When zKillboard got it, in Unix time.
    uploaded_at: i64,
    esi: Killmail,
}

#[derive(Deserialize)]
struct Killmail {
    killmail_time: String,
    solar_system_id: u32,
    victim: Party,
    attackers: Vec<Party>,
}

#[derive(Deserialize)]
struct Party {
    /// Nobody for rats and structures.
    character_id: Option<u64>,
    corporation_id: Option<u64>,
    alliance_id: Option<u64>,
    ship_type_id: Option<u32>,
}

impl Posted {
    fn pilots(&self) -> Vec<u64> {
        let all = self.esi.attackers.iter().chain([&self.esi.victim]);
        all.filter_map(|p| p.character_id).collect()
    }

    /// None for a system there's no telling about.
    fn read(self, systems: &HashMap<u32, usize>, names: &HashMap<u64, String>) -> Option<Kill> {
        let types = eve_data::types();
        let pilot = |p: &Party| {
            let id = p.character_id?;
            Some(Pilot {
                id,
                name: names.get(&id)?.clone(),
                corporation: p.corporation_id,
                alliance: p.alliance_id,
                ship: p.ship_type_id.filter(|&s| types.is_ship(s)),
            })
        };
        let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
        for attacker in &self.esi.attackers {
            let ship = (attacker.ship_type_id).filter(|_| attacker.character_id.is_some());
            let ship = ship.filter(|&s| types.is_ship(s));
            if let Some(ship) = ship {
                *ships.entry(ship).or_default() += 1;
            }
        }
        Some(Kill {
            id: self.killmail_id,
            time: parse_time(&self.esi.killmail_time)?,
            system: *systems.get(&self.esi.solar_system_id)?,
            lost: self.esi.victim.ship_type_id?,
            victim: pilot(&self.esi.victim),
            attackers: self.esi.attackers.iter().filter_map(pilot).collect(),
            ships: ships.into_iter().collect(),
        })
    }
}

/// Where the kills come from, and whether it may be asked. Whoever begins to
/// follow them again hands it on, or a wait would be over with that.
#[derive(Clone)]
pub struct Source {
    url: String,
    refusals: Arc<Mutex<Refusals>>,
}

/// Failures in a row, since when, and until when nothing at all is asked.
#[derive(Default)]
struct Refusals {
    failed: u32,
    since: Option<Instant>,
    quiet_until: Option<Instant>,
}

impl Default for Source {
    fn default() -> Self {
        Source::at(FEED)
    }
}

impl Source {
    pub fn at(url: &str) -> Source {
        Source {
            url: url.into(),
            refusals: Arc::default(),
        }
    }

    fn refusals(&self) -> MutexGuard<'_, Refusals> {
        self.refusals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn quiet_until(&self) -> Option<Instant> {
        self.refusals().quiet_until
    }

    /// When it's asked again, if it hasn't answered for so long that kills are
    /// missing.
    fn next_try(&self, now: Instant) -> Option<Instant> {
        let refusals = self.refusals();
        let long = now.saturating_duration_since(refusals.since?) >= MISSING;
        refusals.quiet_until.filter(|_| long)
    }

    /// One that nobody answers at, and that has been refusing.
    #[cfg(test)]
    pub fn silent(since: Instant, quiet_until: Instant) -> Source {
        let source = Source::at("http://127.0.0.1:1");
        *source.refusals() = Refusals {
            failed: 9,
            since: Some(since),
            quiet_until: Some(quiet_until),
        };
        source
    }
}

/// Follows the kills on a thread of its own, until dropped.
pub struct Watch {
    kills: Receiver<Kill>,
    source: Source,
    _running: Arc<()>,
}

impl Watch {
    /// `past`: how far back to begin, in seconds.
    pub fn start(past: i64, source: Source) -> Watch {
        let (sender, kills) = channel();
        let running = Arc::new(());
        let wanted = Arc::downgrade(&running);
        let since = now() - past.min(MAX_PAST);
        let from = source.clone();
        let spawned = std::thread::Builder::new()
            .name("kills".into())
            .spawn(move || run(&wanted, &sender, since, from));
        if let Err(e) = spawned {
            eprintln!("Kills: couldn't start: {e}");
        }
        Watch {
            kills,
            source,
            _running: running,
        }
    }

    /// Those since the last call.
    pub fn new_kills(&self) -> Vec<Kill> {
        self.kills.try_iter().collect()
    }

    /// When zKillboard is asked again, if it hasn't answered for minutes.
    pub fn next_try(&self) -> Option<Instant> {
        self.source.next_try(Instant::now())
    }
}

fn run(wanted: &Weak<()>, kills: &Sender<Kill>, since: i64, source: Source) {
    let systems: HashMap<u32, usize> = (eve_data::universe().systems.iter().enumerate())
        .map(|(i, s)| (s.id, i))
        .collect();
    let send = |posted: Posted| {
        let names = Api::shared().names(&posted.pilots());
        if let Some(kill) = posted.read(&systems, &names) {
            let _ = kills.send(kill);
        }
    };
    let mut feed = Feed::new(source, since, Instant::now());
    while wanted.strong_count() > 0 {
        feed.look(&Instant::now, &send);
        let wait = feed.look_at().saturating_duration_since(Instant::now());
        std::thread::sleep(wait.min(Duration::from_secs(1)));
    }
}

/// What time it is, which tests make up.
type Clock<'a> = &'a dyn Fn() -> Instant;

/// Where the reading is, and when it goes on.
struct Feed {
    source: Source,
    /// The number of the next kill. None until the count is known.
    next: Option<u64>,
    next_at: Instant,
    /// How often in a row it wasn't there yet.
    not_yet: u32,
    /// How often it couldn't be read.
    unreadable: u32,
    /// The last kill, or look at the count, or the end of a wait: there may
    /// be many to read then.
    moved: Instant,
    /// The kill of the past to read, back to `since`, in Unix time.
    past: Option<u64>,
    past_at: Instant,
    since: i64,
    missing: u32,
}

impl Feed {
    fn new(source: Source, since: i64, now: Instant) -> Feed {
        Feed {
            source,
            next: None,
            next_at: now,
            not_yet: 0,
            unreadable: 0,
            moved: now,
            past: None,
            past_at: now,
            since,
            missing: 0,
        }
    }

    /// When there's something to ask again.
    fn look_at(&self) -> Instant {
        let next = match self.past {
            Some(_) => self.next_at.min(self.past_at),
            None => self.next_at,
        };
        self.once_asked(next)
    }

    /// `at`, or when the wait is over.
    fn once_asked(&self, at: Instant) -> Instant {
        self.source.quiet_until().map_or(at, |until| at.max(until))
    }

    /// Ask what's to be asked by now. The waits count from the answers, which
    /// may take a while: `now` is asked for the time again after them.
    fn look(&mut self, now: Clock, send: &impl Fn(Posted)) {
        if now() >= self.once_asked(self.next_at) {
            self.look_ahead(now, send);
        }
        if now() >= self.once_asked(self.past_at) {
            self.look_back(now, send);
        }
    }

    fn look_ahead(&mut self, now: Clock, send: &impl Fn(Posted)) {
        #[derive(Deserialize)]
        struct Last {
            sequence: u64,
        }
        let stalled = now().saturating_duration_since(self.moved) >= STALLED;
        let Some(id) = self.next.filter(|_| !stalled) else {
            // Without a count in it, it's as good as a failure.
            match self.ask::<Last>("sequence", now) {
                Answer::Is(last) => {
                    if self.next.is_none() {
                        self.past = Some(last.sequence);
                    }
                    // It's told once in many kills: it may be behind.
                    self.next = self.next.max(Some(last.sequence + 1));
                    self.moved = now();
                    self.next_at = now() + NEXT;
                }
                Answer::NotThere | Answer::Unreadable => {
                    self.fail(now, None, "there's no count of the kills")
                }
                Answer::Failed => {}
            }
            return;
        };
        match self.ask::<Posted>(&id.to_string(), now) {
            Answer::Is(posted) => {
                self.go_on_after(id, now);
                send(posted);
            }
            // It would be in the way of all that come after it.
            Answer::Unreadable if self.unreadable + 1 >= MAX_UNREADABLE => {
                eprintln!("Kills: going on without number {id}");
                self.go_on_after(id, now);
            }
            Answer::Unreadable => {
                self.unreadable += 1;
                self.next_at = now() + POLL;
            }
            Answer::NotThere => {
                self.not_yet += 1;
                self.next_at = now() + (POLL * self.not_yet).min(MAX_POLL);
            }
            Answer::Failed => {}
        }
    }

    fn go_on_after(&mut self, id: u64, now: Clock) {
        self.next = Some(id + 1);
        (self.not_yet, self.unreadable) = (0, 0);
        self.moved = now();
        self.next_at = now() + NEXT;
    }

    fn look_back(&mut self, now: Clock, send: &impl Fn(Posted)) {
        let Some(id) = self.past else { return };
        let answer = self.ask::<Posted>(&id.to_string(), now);
        self.past_at = now() + PAST;
        let go_on = match answer {
            Answer::Is(posted) => {
                self.missing = 0;
                // Those posted before it happened before it was.
                let end = posted.uploaded_at < self.since;
                send(posted);
                !end
            }
            Answer::NotThere | Answer::Unreadable => {
                self.missing += 1;
                self.missing < MAX_MISSING
            }
            // The same one again, later.
            Answer::Failed => return,
        };
        self.past = id.checked_sub(1).filter(|_| go_on);
    }

    fn ask<T: DeserializeOwned>(&mut self, name: &str, now: Clock) -> Answer<T> {
        let url = format!("{}/{name}.json", self.source.url);
        let answer = match Api::shared().client().get(url).send() {
            Ok(answer) => answer,
            Err(e) => {
                self.fail(now, None, &format!("couldn't ask zKillboard: {e}"));
                return Answer::Failed;
            }
        };
        let status = answer.status();
        if !status.is_success() && status.as_u16() != 404 {
            let after = answer.headers().get("retry-after");
            let after = after.and_then(|s| s.to_str().ok()?.trim().parse().ok());
            let after = after.map(Duration::from_secs);
            self.fail(now, after, &format!("zKillboard answered {status}"));
            return Answer::Failed;
        }
        let answer = match status.is_success() {
            true => match answer.json() {
                Ok(answer) => Answer::Is(answer),
                Err(e) => {
                    eprintln!("Kills: couldn't read zKillboard's answer: {e}");
                    Answer::Unreadable
                }
            },
            false => Answer::NotThere,
        };
        // An answer without a count is no end of the trouble.
        let mut refusals = self.source.refusals();
        if refusals.failed > 0 && (name != "sequence" || matches!(answer, Answer::Is(_))) {
            eprintln!("Kills: zKillboard answers again");
            *refusals = Refusals::default();
        }
        answer
    }

    /// Ask nothing for a while, `asked` at least. Only the first failure in a
    /// row is logged.
    fn fail(&mut self, now: Clock, asked: Option<Duration>, why: &str) {
        let mut refusals = self.source.refusals();
        if refusals.failed == 0 {
            eprintln!("Kills: {why}. Trying again, less and less often");
        }
        let wait = (RETRY * 2u32.pow(refusals.failed.min(10))).min(MAX_RETRY);
        let wait = wait.max(asked.unwrap_or_default().min(MAX_ASKED));
        refusals.failed += 1;
        let failed_at = now();
        let until = failed_at + wait;
        refusals.since.get_or_insert(failed_at);
        refusals.quiet_until = Some(until);
        // The kills of the meantime come first, not a look at the count: that's
        // after them all.
        self.moved = until;
    }
}

enum Answer<T> {
    Is(T),
    NotThere,
    /// There's something, but not what it should be.
    Unreadable,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn reads_a_kill() {
        // Two pilots, one of them in a ship of the same type as the
        // other's, a rat and a structure.
        let posted = r#"{"killmail_id": 7, "uploaded_at": 1797603156, "hash": "", "zkb": {},
            "esi": {"killmail_time": "2026-12-18T14:11:24Z", "solar_system_id": 30002187,
                "victim": {"character_id": 1, "ship_type_id": 22456, "damage_taken": 3},
                "attackers": [{"character_id": 2, "ship_type_id": 587,
                        "corporation_id": 8, "alliance_id": 9},
                    {"character_id": 3, "ship_type_id": 587, "corporation_id": 8},
                    {"character_id": 4},
                    {"ship_type_id": 587}, {"ship_type_id": 35832}]}}"#;
        let posted: Posted = serde_json::from_str(posted).unwrap();
        assert_eq!(posted.pilots(), [2, 3, 4, 1]);
        let names = [(1, "Ana"), (2, "Bob"), (3, "Cyd")];
        let names = names.map(|(id, name)| (id, name.to_string())).into();
        let kill = posted.read(&[(30002187, 5)].into(), &names).unwrap();
        assert_eq!((kill.id, kill.time, kill.system), (7, 1_797_603_084, 5));
        assert_eq!(
            (kill.lost, kill.victim.unwrap().name),
            (22456, "Ana".into())
        );
        let attackers: Vec<&str> = kill.attackers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(attackers, ["Bob", "Cyd"]);
        assert_eq!(kill.ships, [(587, 2)]);
        assert_eq!(kill.attackers[0].ship, Some(587));
        let who = kill.attackers[0].who().unwrap();
        assert_eq!((who.corporation, who.alliance), (8, Some(9)));
    }

    /// A feed that gives each question to `answer`, by its name ("sequence" or
    /// a number): the status with other headers, and what's in it.
    fn server(
        answer: impl Fn(&str) -> (&'static str, String) + Send + 'static,
    ) -> (Feed, Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let (tell, asked) = channel();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut lines = stream.by_ref().lines().map_while(Result::ok);
                let first = lines.next().unwrap();
                let _ = lines.find(|l| l.is_empty());
                let name = first.split(['/', '.']).nth(1).unwrap().to_string();
                let (status, body) = answer(&name);
                if tell.send(name).is_err() {
                    break;
                }
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        (Feed::new(Source::at(&url), 1000, Instant::now()), asked)
    }

    /// What's asked in the next `secs`, and after how many of them. No time
    /// passes for that.
    fn follow(
        feed: &mut Feed,
        asked: &Receiver<String>,
        from: Instant,
        secs: u64,
    ) -> Vec<(u64, String)> {
        let mut all = Vec::new();
        loop {
            let at = feed.look_at().max(from);
            let after = at.duration_since(from);
            if after >= Duration::from_secs(secs) {
                return all;
            }
            feed.look(&|| at, &|_| {});
            all.extend(asked.try_iter().map(|name| (after.as_secs(), name)));
        }
    }

    fn kill(uploaded_at: i64) -> (&'static str, String) {
        let kill = format!(
            r#"{{"killmail_id": 7, "uploaded_at": {uploaded_at}, "esi": {{"killmail_time": "",
                "solar_system_id": 1, "victim": {{}}, "attackers": []}}}}"#
        );
        ("200 OK", kill)
    }

    fn count(sequence: u64) -> (&'static str, String) {
        ("200 OK", format!(r#"{{"sequence": {sequence}}}"#))
    }

    const NONE: &str = "404 Not Found";

    #[test]
    fn asks_less_and_less_when_refused() {
        let (mut feed, asked) = server(|_| ("429 No", String::new()));
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 3600);
        let times: Vec<u64> = all.iter().map(|a| a.0).collect();
        assert_eq!(times[..7], [0, 10, 30, 70, 150, 310, 610]);
        assert_eq!(times.len(), 16, "every five minutes from then on");
    }

    #[test]
    fn waits_as_long_as_it_is_told_to() {
        let (mut feed, asked) = server(|_| ("429 No\r\nRetry-After: 900", String::new()));
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 1000);
        assert_eq!(all.iter().map(|a| a.0).collect::<Vec<_>>(), [0, 900]);
        // Not for ever, nor so long that there's no such time.
        let (mut feed, asked) = server(|_| {
            let forever = "429 No\r\nRetry-After: 18446744073709551615";
            (forever, String::new())
        });
        let start = feed.next_at;
        follow(&mut feed, &asked, start, 1);
        assert_eq!(feed.look_at(), start + MAX_ASKED);
    }

    #[test]
    fn kills_are_missing_after_minutes_until_it_answers() {
        use std::sync::atomic::{AtomicU32, Ordering};
        // Refused seven times, the last for as long as it says.
        let refusals = AtomicU32::new(0);
        let (mut feed, asked) =
            server(
                move |name| match (refusals.fetch_add(1, Ordering::Relaxed), name) {
                    (..6, _) => ("429 No", String::new()),
                    (6, _) => ("429 No\r\nRetry-After: 900", String::new()),
                    (_, "sequence") => count(50),
                    _ => (NONE, String::new()),
                },
            );
        let start = feed.next_at;
        let secs = Duration::from_secs;
        let next_try = |feed: &Feed, at: u64| {
            let next = feed.source.next_try(start + secs(at))?;
            Some(next.duration_since(start).as_secs())
        };
        assert_eq!(next_try(&feed, 1000), None, "nothing failed yet");
        follow(&mut feed, &asked, start, 300);
        assert_eq!(next_try(&feed, 179), None, "it may be back soon");
        assert_eq!(next_try(&feed, 180), Some(310));
        follow(&mut feed, &asked, start, 611);
        assert_eq!(next_try(&feed, 611), Some(610 + 900), "as it asked for");
        follow(&mut feed, &asked, start, 1511);
        assert_eq!(next_try(&feed, 1511), None, "it answered");
    }

    #[test]
    fn the_past_waits_as_well_and_goes_on_where_it_was() {
        use std::sync::atomic::{AtomicU32, Ordering};
        // Once it's asked for the second kill of the past, three refusals of
        // whatever is asked.
        let refusals = AtomicU32::new(0);
        let (mut feed, asked) = server(move |name| {
            let refused = refusals.load(Ordering::Relaxed);
            if (name == "49" || refused > 0) && refused < 3 {
                refusals.fetch_add(1, Ordering::Relaxed);
                return ("429 No", String::new());
            }
            match name {
                "sequence" => count(50),
                "50" => kill(2000),
                "49" => kill(999),
                _ => (NONE, String::new()),
            }
        });
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 80);
        let times: Vec<u64> = all.iter().map(|a| a.0).collect();
        // Those of the first second, then the refusals' waits.
        assert!(times.contains(&10) && times.contains(&30), "{all:?}");
        let quiet = |t: &u64| (1..10).contains(t) || (11..30).contains(t) || (31..70).contains(t);
        assert!(!times.iter().any(quiet), "{all:?}");
        assert!(all.iter().any(|a| a.0 >= 70 && a.1 == "49"), "{all:?}");
        assert_eq!(feed.past, None, "it was from before the start");
        assert_eq!(feed.source.refusals().failed, 0, "back to normal");
    }

    #[test]
    fn what_was_killed_while_it_refused_is_read_afterwards() {
        use std::sync::atomic::{AtomicU32, Ordering};
        // Refused for ten minutes, in steps or as long as it says.
        for (times, refusal) in [(6, "429 No"), (1, "429 No\r\nRetry-After: 610")] {
            let refusals = AtomicU32::new(0);
            let (mut feed, asked) = server(move |name| {
                let number = name.parse::<u64>();
                let refused = refusals.load(Ordering::Relaxed);
                if (name == "52" || refused > 0) && refused < times {
                    refusals.fetch_add(1, Ordering::Relaxed);
                    return (refusal, String::new());
                }
                match number {
                    // Those from 52 on were posted meanwhile.
                    Err(_) if refused > 0 => count(60),
                    Err(_) => count(50),
                    Ok(50) => kill(999),
                    Ok(51..=60) => kill(2000),
                    Ok(_) => (NONE, String::new()),
                }
            });
            let start = feed.next_at;
            let all = follow(&mut feed, &asked, start, 620);
            let after: Vec<&str> = (all.iter().filter(|a| a.0 >= 610))
                .map(|a| a.1.as_str())
                .collect();
            let missed = ["52", "53", "54", "55", "56", "57", "58", "59", "60"];
            assert_eq!(after[..9], missed, "{refusal}: {all:?}");
        }
    }

    #[test]
    fn goes_on_after_a_kill_it_cannot_read() {
        let (mut feed, asked) = server(|name| match name {
            "sequence" => count(50),
            "50" => kill(999),
            "51" => ("200 OK", r#"{"killmail_id": "?"}"#.into()),
            "52" => kill(2000),
            _ => (NONE, String::new()),
        });
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 10);
        let of =
            |name: &str| -> Vec<u64> { all.iter().filter(|a| a.1 == name).map(|a| a.0).collect() };
        assert_eq!((of("51"), of("52")), (vec![0, 6], vec![6]), "{all:?}");
    }

    #[test]
    fn looks_for_a_kill_less_often_the_longer_there_is_none() {
        let (mut feed, asked) = server(|name| match name {
            // As it's told: behind the kills there are.
            "sequence" => count(50),
            "51" | "52" => kill(2000),
            _ => (NONE, String::new()),
        });
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 900);
        let next: Vec<u64> = (all.iter().filter(|a| a.1 == "53").map(|a| a.0)).collect();
        assert_eq!(next[..6], [0, 6, 18, 36, 60, 90]);
        let counts = all.iter().filter(|a| a.1 == "sequence").count();
        assert_eq!(counts, 3, "every five minutes: {all:?}");
        let again = all.iter().filter(|a| a.1 == "51").count();
        assert_eq!(again, 1, "no kill is told twice");
    }

    /// `DOPAMISK_TEST_PAST=300 cargo test real_kills -- --ignored --nocapture`
    #[test]
    #[ignore = "asks zKillboard and EVE's servers"]
    fn real_kills() {
        let past = std::env::var("DOPAMISK_TEST_PAST").map_or(60, |s| s.parse().unwrap());
        let watch = Watch::start(past, Source::default());
        std::thread::sleep(Duration::from_secs(45));
        let kills = watch.new_kills();
        for k in &kills {
            println!(
                "{} {} s ago, {}: {} of {:?}, by {} in {:?}",
                k.id,
                now() - k.time,
                eve_data::universe().systems[k.system].name,
                eve_data::types().get(k.lost).map_or("?", |t| &t.name),
                k.victim.as_ref().map(|p| &p.name),
                k.attackers.len(),
                k.ships
            );
        }
        assert!(!kills.is_empty());
    }
}
