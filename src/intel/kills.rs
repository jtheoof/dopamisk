//! The kills of all of New Eden as zKillboard gets them, in the order it
//! does: each has a number, and the next one isn't there until it
//! happens. It's a minute or two behind the game.

use super::chat_log::parse_time;
use super::positions::now;
use crate::assets::load::{read, write};
use crate::eve_api::{Affiliation, Api};
use crate::eve_data;
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

const FEED: &str = "https://r2z2.zkillboard.com/ephemeral";
/// Before looking again for a kill that isn't there yet, at least: that much
/// longer each time, up to `MAX_POLL`. Its documentation asks for both
/// (<https://zkillboard.com/api/docs/>).
const POLL: Duration = Duration::from_secs(6);
const MAX_POLL: Duration = Duration::from_secs(30);
/// Between an answer and the next question, whatever is asked: four a second
/// at most. It blocks an address that asks 15 times a second, and others may
/// ask from the same one.
const PACE: Duration = Duration::from_millis(250);
/// After a failure, twice as long after each one more, up to `MAX_RETRY`.
/// zKillboard blocks those who ask on.
const RETRY: Duration = Duration::from_secs(10);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// It may ask for longer, but no more than this counts.
const MAX_ASKED: Duration = Duration::from_secs(24 * 3600);
/// The file with the Unix time until which it asked to wait, for the next
/// start.
const WAIT: &str = "zkillboard-wait";
/// With no new kill for this long, the count may have moved on. Asking for
/// the count more than every few minutes gets one blocked too.
const STALLED: Duration = Duration::from_secs(300);
/// Without an answer for this long, kills are missing.
const MISSING: Duration = Duration::from_secs(180);
/// How far back to read to begin with, at most, in seconds. The same after a
/// gap longer than that: what's older is no news any more.
const MAX_PAST: i64 = 900;
/// The same in kills, if their times or the clock can't be right: far more than
/// there are in that time.
const MOST_PAST: u32 = 1000;
/// The count may be a little behind. By so many kills, the one it's looking for
/// can't be right.
const FAR: u64 = 10_000;
/// A gap is no shorter than this, in seconds, however little is read back.
const GAP: i64 = 300;
/// The clock went on by so many seconds more than Dopamisk did: the computer
/// slept.
const SLEPT: i64 = 5;
/// After that the network isn't up yet, and everybody asks at once.
const WAKING: Duration = Duration::from_secs(5);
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
    /// When it last answered, or failed to.
    answered: Arc<Mutex<Option<Instant>>>,
    /// The folder a wait is kept in, if it is.
    dir: Option<PathBuf>,
}

/// Failures in a row, from when on kills are missing for them, and until when
/// nothing at all is asked.
#[derive(Default)]
struct Refusals {
    failed: u32,
    missing_from: Option<Instant>,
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
            answered: Arc::default(),
            dir: None,
        }
    }

    /// The real one, with the wait it asked for before Dopamisk started.
    pub fn kept() -> Source {
        Source::at(FEED).kept_in(&crate::paths::log_dir())
    }

    /// Keep a wait in `dir`, and go on with the one that's there. One that's
    /// longer than any it keeps is from a broken file, or the clock was set
    /// back: it would be as long again at each start.
    fn kept_in(mut self, dir: &Path) -> Source {
        self.dir = Some(dir.to_path_buf());
        let until = read::<i64>(&dir.join(format!("{WAIT}.json")));
        let left = until.map_or(0, |until| until.saturating_sub(now()));
        let left = Duration::from_secs(left.max(0) as u64);
        if left.is_zero() || left > MAX_ASKED {
            self.forget_wait();
            return self;
        }
        eprintln!("Kills: zKillboard asked to wait, {} more", minutes(left));
        let now = Instant::now();
        *self.refusals() = Refusals {
            failed: 1,
            missing_from: Some(now),
            quiet_until: Some(now + left),
        };
        self
    }

    fn keep_wait(&self, wait: Duration) {
        let Some(dir) = &self.dir else { return };
        if let Err(e) = write(dir, WAIT, &(now() + wait.as_secs() as i64)) {
            eprintln!("Kills: couldn't keep how long to wait: {e}");
        }
    }

    fn forget_wait(&self) {
        let Some(dir) = &self.dir else { return };
        match std::fs::remove_file(dir.join(format!("{WAIT}.json"))) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                eprintln!("Kills: couldn't forget the wait: {e}");
            }
            _ => {}
        }
    }

    fn refusals(&self) -> MutexGuard<'_, Refusals> {
        self.refusals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn quiet_until(&self) -> Option<Instant> {
        self.refusals().quiet_until
    }

    fn answered(&self) -> MutexGuard<'_, Option<Instant>> {
        self.answered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// When anything may be asked again. None if it's never been asked.
    fn free_at(&self) -> Option<Instant> {
        let paced = self.answered().map(|at| at + PACE);
        paced.max(self.quiet_until())
    }

    /// When it's asked again, if it hasn't answered for so long that kills are
    /// missing.
    fn next_try(&self, now: Instant) -> Option<Instant> {
        let refusals = self.refusals();
        let long = now >= refusals.missing_from?;
        refusals.quiet_until.filter(|_| long)
    }

    /// One that nobody answers at, and that has been refusing.
    #[cfg(test)]
    pub fn silent(since: Instant, quiet_until: Instant) -> Source {
        let source = Source::at("http://127.0.0.1:1");
        *source.refusals() = Refusals {
            failed: 9,
            missing_from: Some(since + MISSING),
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
        let from = source.clone();
        let spawned = std::thread::Builder::new()
            .name("kills".into())
            .spawn(move || run(&wanted, &sender, past.min(MAX_PAST), from));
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

fn run(wanted: &Weak<()>, kills: &Sender<Kill>, back: i64, source: Source) {
    let systems: HashMap<u32, usize> = (eve_data::universe().systems.iter().enumerate())
        .map(|(i, s)| (s.id, i))
        .collect();
    let send = |posted: Posted| {
        let names = Api::shared().names(&posted.pilots());
        if let Some(kill) = posted.read(&systems, &names) {
            let _ = kills.send(kill);
        }
    };
    let mut feed = Feed::new(source, back, Instant::now());
    while wanted.strong_count() > 0 {
        feed.look(&Instant::now, now(), &send);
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
    /// The kill of the past to read, back to `since`, in Unix time: `back`
    /// seconds before the count was asked for.
    past: Option<u64>,
    since: i64,
    back: i64,
    /// How many of the past may still be read.
    left: u32,
    missing: u32,
    /// After a gap, the first kill that wasn't read before it.
    unread: Option<u64>,
    /// The kills of the past since a gap, the last first. They're told in
    /// their order, before any newer one: only at the start can they be taken
    /// in backwards.
    held: Vec<Posted>,
    /// When it was last asked and answered, also in Unix time: `Instant`
    /// leaves out the time the computer sleeps.
    reached: Option<(Instant, i64)>,
    /// The same of the last look.
    looked: Option<(Instant, i64)>,
    awake_at: Instant,
}

/// How many seconds passed since `then`. The clock may have been set back.
fn passed(then: (Instant, i64), at: Instant, unix: i64) -> i64 {
    let awake = at.saturating_duration_since(then.0).as_secs() as i64;
    awake.max(unix.saturating_sub(then.1))
}

impl Feed {
    fn new(source: Source, back: i64, now: Instant) -> Feed {
        Feed {
            source,
            next: None,
            next_at: now,
            not_yet: 0,
            unreadable: 0,
            moved: now,
            past: None,
            since: 0,
            back,
            left: 0,
            missing: 0,
            unread: None,
            held: Vec::new(),
            reached: None,
            looked: None,
            awake_at: now,
        }
    }

    /// When there's something to ask again.
    fn look_at(&self) -> Instant {
        // The past only waits until it may be asked.
        let next = self.next_at.max(self.awake_at);
        let next = self.past.map_or(next, |_| self.awake_at);
        self.source.free_at().map_or(next, |at| at.max(next))
    }

    /// Ask one thing, if it's time: what's new before the past, except after
    /// a gap. The waits count from the answers, which may take a while: `now`
    /// is asked for the time again after them. `unix` is the time as well.
    fn look(&mut self, now: Clock, unix: i64, send: &impl Fn(Posted)) {
        let at = now();
        if let Some(looked) = self.looked.replace((at, unix)) {
            let awake = at.saturating_duration_since(looked.0).as_secs() as i64;
            if unix.saturating_sub(looked.1) >= awake + SLEPT {
                self.awake_at = at + WAKING;
            }
        }
        if at < self.look_at() {
            return;
        }
        let gap = self.reached.map_or(0, |then| passed(then, at, unix));
        if self.next.is_none() || gap > self.back.max(GAP) {
            self.begin(now, unix, send);
        } else if self.past.is_some() && (self.unread.is_some() || at < self.next_at) {
            self.look_back(now, unix, send);
        } else {
            self.look_ahead(now, unix, send);
        }
    }

    /// Go on from the last kill there is, and read the past before it: to
    /// begin with, and after a gap, but then only what wasn't read.
    fn begin(&mut self, now: Clock, unix: i64, send: &impl Fn(Posted)) {
        let Some(last) = self.count(now, unix) else {
            return;
        };
        if self.next.is_some() {
            let back = minutes(Duration::from_secs(self.back.max(0) as u64));
            eprintln!("Kills: not read for a while. Going on with those of the last {back}");
        }
        self.tell_held(send);
        self.unread = self.next;
        self.past = Some(last).filter(|&id| Some(id) >= self.unread);
        (self.since, self.missing) = (unix - self.back, 0);
        self.left = MOST_PAST;
        (self.not_yet, self.unreadable) = (0, 0);
        self.next = self.next.max(Some(last + 1));
    }

    fn tell_held(&mut self, send: &impl Fn(Posted)) {
        self.held.drain(..).rev().for_each(send);
    }

    /// The number of the last kill, or one a little before it: it's told once
    /// in many kills.
    fn count(&mut self, now: Clock, unix: i64) -> Option<u64> {
        #[derive(Deserialize)]
        struct Last {
            sequence: u64,
        }
        // Without a count in it that can be, it's as good as a failure.
        match self.ask::<Last>("sequence", now, unix) {
            Answer::Is(last) if last.sequence < u64::MAX => {
                self.moved = now();
                self.next_at = now();
                Some(last.sequence)
            }
            Answer::Is(_) | Answer::NotThere | Answer::Unreadable => {
                self.fail(now, None, "there's no count of the kills");
                None
            }
            Answer::Failed => None,
        }
    }

    fn look_ahead(&mut self, now: Clock, unix: i64, send: &impl Fn(Posted)) {
        let Some(id) = self.next else { return };
        if now().saturating_duration_since(self.moved) >= STALLED {
            if let Some(last) = self.count(now, unix) {
                // Begin again if the count was wrong before.
                let wrong = id - id.min(last) > FAR;
                self.next = (!wrong).then_some(id.max(last + 1));
            }
            return;
        }
        match self.ask::<Posted>(&id.to_string(), now, unix) {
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
        self.next_at = now();
    }

    fn look_back(&mut self, now: Clock, unix: i64, send: &impl Fn(Posted)) {
        let Some(id) = self.past else { return };
        self.left = self.left.saturating_sub(1);
        let answer = self.ask::<Posted>(&id.to_string(), now, unix);
        let go_on = match answer {
            Answer::Is(posted) => {
                self.missing = 0;
                // Those posted before it happened before it was.
                let end = posted.uploaded_at < self.since;
                match self.unread {
                    Some(_) => self.held.push(posted),
                    None => send(posted),
                }
                !end
            }
            Answer::NotThere | Answer::Unreadable => {
                self.missing += 1;
                self.missing < MAX_MISSING
            }
            // The same one again, later.
            Answer::Failed => return,
        };
        let before = id.checked_sub(1).filter(|_| go_on && self.left > 0);
        self.past = before.filter(|&id| Some(id) >= self.unread);
        if self.past.is_none() {
            self.tell_held(send);
        }
    }

    fn ask<T: DeserializeOwned>(&mut self, name: &str, now: Clock, unix: i64) -> Answer<T> {
        let url = format!("{}/{name}.json", self.source.url);
        // Not when it answered: the computer may sleep in between.
        let asked = (now(), unix);
        let answer = Api::shared().client().get(url).send();
        *self.source.answered() = Some(now());
        let answer = match answer {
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
        if name == "sequence" && !matches!(answer, Answer::Is(_)) {
            return answer;
        }
        self.reached = Some(asked);
        let mut refusals = self.source.refusals();
        if refusals.failed > 0 {
            eprintln!("Kills: zKillboard answers again");
            *refusals = Refusals::default();
            self.source.forget_wait();
        }
        answer
    }

    /// Ask nothing for a while, `asked` at least. Only the first failure in a
    /// row is logged, and one that asks for longer than it would wait anyway.
    fn fail(&mut self, now: Clock, asked: Option<Duration>, why: &str) {
        let mut refusals = self.source.refusals();
        let wait = (RETRY * 2u32.pow(refusals.failed.min(10))).min(MAX_RETRY);
        match asked {
            Some(asked) if refusals.failed == 0 || asked > wait => {
                eprintln!("Kills: {why}, and to wait {}", minutes(asked))
            }
            None if refusals.failed == 0 => {
                eprintln!("Kills: {why}. Trying again, less and less often")
            }
            _ => {}
        }
        let wait = wait.max(asked.unwrap_or_default().min(MAX_ASKED));
        if asked.is_some() {
            self.source.keep_wait(wait);
        }
        refusals.failed += 1;
        let failed_at = now();
        let until = failed_at + wait;
        (refusals.missing_from).get_or_insert(failed_at + MISSING);
        refusals.quiet_until = Some(until);
        // The kills of the meantime come first, not a look at the count: that's
        // after them all.
        self.moved = until;
    }
}

/// A wait, for the log: "30 min".
fn minutes(wait: Duration) -> String {
    match wait.as_secs() {
        secs @ ..60 => format!("{secs} s"),
        secs => format!("{} min", secs.div_ceil(60)),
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

    /// When the tests' feeds begin, in Unix time, and how far back they read:
    /// to 1000.
    const START: i64 = 1900;
    const BACK: i64 = 900;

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
        (Feed::new(Source::at(&url), BACK, Instant::now()), asked)
    }

    /// What's asked in the next `secs`, and after how many of them. No time
    /// passes for that.
    fn follow(
        feed: &mut Feed,
        asked: &Receiver<String>,
        from: Instant,
        secs: u64,
    ) -> Vec<(u64, String)> {
        follow_by(feed, asked, from, secs, 0, &mut Vec::new())
    }

    /// The same, when the clock is `off` by so many seconds from the time that
    /// passed: the computer slept, or it was set. `told` gets when each kill
    /// was posted.
    fn follow_by(
        feed: &mut Feed,
        asked: &Receiver<String>,
        from: Instant,
        secs: u64,
        off: i64,
        told: &mut Vec<i64>,
    ) -> Vec<(u64, String)> {
        let sent = std::cell::RefCell::new(told);
        let mut all = Vec::new();
        loop {
            let at = feed.look_at().max(from);
            let after = at.duration_since(from);
            if after >= Duration::from_secs(secs) {
                return all;
            }
            let unix = START + after.as_secs() as i64 + off;
            let send = |posted: Posted| sent.borrow_mut().push(posted.uploaded_at);
            feed.look(&|| at, unix, &send);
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

    #[test]
    fn asks_four_times_a_second_at_most_and_catches_up() {
        // Refused at kill 52, for no longer than it reads back. There were 300
        // more meanwhile, and some of the past are left to read.
        let refused = std::sync::atomic::AtomicBool::new(false);
        let (mut feed, asked) = server(move |name| match name.parse::<u64>() {
            Err(_) => count(50),
            Ok(52) if !refused.swap(true, std::sync::atomic::Ordering::Relaxed) => {
                ("429 No\r\nRetry-After: 800", String::new())
            }
            Ok(20) => kill(999),
            Ok(21..=352) => kill(2000),
            Ok(_) => (NONE, String::new()),
        });
        let start = feed.next_at;
        let (mut times, mut names) = (Vec::new(), Vec::new());
        while feed.look_at() < start + Duration::from_secs(800 + 120) {
            let at = feed.look_at();
            let unix = START + at.duration_since(start).as_secs() as i64;
            feed.look(&|| at, unix, &|_| {});
            for name in asked.try_iter() {
                times.push(at);
                names.push(name);
            }
        }
        let second = Duration::from_secs(1);
        assert!(times.windows(5).all(|t| t[4] - t[0] >= second));
        let missed: Vec<u64> = (20..=352)
            .filter(|n| !names.contains(&n.to_string()))
            .collect();
        assert_eq!(missed, [0; 0], "all of them in two minutes");
        // Whoever follows them next keeps to it too.
        let next = Feed::new(feed.source.clone(), BACK, start);
        assert!(next.look_at() >= *times.last().unwrap() + PACE);
    }

    /// A feed that's read up to kill 51 and has more once the number is set to
    /// that of the last: each was posted at `posted`. Its fifth answer is
    /// `fifth`, if there's one, once 50 and 51 are read.
    fn quiet_evening(
        fifth: Option<&'static str>,
        posted: fn(i64) -> i64,
    ) -> (Feed, Receiver<String>, Arc<std::sync::atomic::AtomicU64>) {
        use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
        let last = Arc::new(AtomicU64::new(51));
        let (there, answers) = (last.clone(), AtomicU32::new(0));
        let (feed, asked) = server(move |name| {
            let last = there.load(Ordering::Relaxed);
            let answers = answers.fetch_add(1, Ordering::Relaxed);
            match (name.parse::<u64>(), fifth) {
                (_, Some(refusal)) if answers == 4 => (refusal, String::new()),
                (Err(_), _) => count(last.max(51) - u64::from(last == 51)),
                (Ok(50), _) => kill(999),
                (Ok(n), _) if n <= last => kill(posted(n as i64)),
                _ => (NONE, String::new()),
            }
        });
        (feed, asked, last)
    }

    fn names(all: &[(u64, String)]) -> Vec<&str> {
        all.iter().map(|a| a.1.as_str()).collect()
    }

    /// Kills 52 to 400 came meanwhile, and only the last four are recent.
    fn after_a_gap(all: &[(u64, String)], told: &[i64], recent: i64) {
        let after = ["sequence", "400", "399", "398", "397", "396", "401"];
        assert_eq!(names(all)[..7], after, "{all:?}");
        // The one before tells that it's far enough. In their order.
        let told_then: Vec<i64> = (396..=400).map(|n| recent + n).collect();
        assert_eq!(told[0], told_then[0] - 100_000);
        assert_eq!(told[1..], told_then[1..]);
    }

    #[test]
    fn a_night_asleep_is_not_read() {
        use std::sync::atomic::Ordering;
        const NIGHT: i64 = 9 * 3600;
        const RECENT: i64 = START + NIGHT - 500;
        let posted = |n| RECENT + n - if n > 396 { 0 } else { 100_000 };
        let (mut feed, asked, last) = quiet_evening(None, posted);
        let start = feed.next_at;
        let evening = follow(&mut feed, &asked, start, 60);
        assert_eq!(names(&evening)[..4], ["sequence", "51", "52", "50"]);
        last.store(400, Ordering::Relaxed);
        let mut told = Vec::new();
        let woke = feed.look_at().duration_since(start).as_secs();
        let morning = follow_by(&mut feed, &asked, start, 120, NIGHT, &mut told);
        after_a_gap(&morning, &told, RECENT);
        assert!(morning[0].0 >= woke + 5, "not at once: {morning:?}");
        let counts = names(&morning).iter().filter(|&&n| n == "sequence").count();
        assert_eq!(counts, 1);
    }

    #[test]
    fn what_came_in_a_wait_of_an_hour_is_not_all_read() {
        use std::sync::atomic::Ordering;
        const RECENT: i64 = START + 3600 - 500;
        let posted = |n| RECENT + n - if n > 396 { 0 } else { 100_000 };
        let hour = Some("429 No\r\nRetry-After: 3600");
        let (mut feed, asked, last) = quiet_evening(hour, posted);
        let start = feed.next_at;
        let before = follow(&mut feed, &asked, start, 60);
        assert_eq!(names(&before), ["sequence", "51", "52", "50", "52"]);
        last.store(400, Ordering::Relaxed);
        let mut told = Vec::new();
        let after = follow_by(&mut feed, &asked, start, 3700, 0, &mut told);
        after_a_gap(&after, &told, RECENT);
    }

    #[test]
    fn a_short_sleep_leaves_nothing_out() {
        use std::sync::atomic::Ordering;
        let (mut feed, asked, last) = quiet_evening(None, |n| n + 2000);
        let start = feed.next_at;
        follow(&mut feed, &asked, start, 60);
        last.store(60, Ordering::Relaxed);
        let mut told = Vec::new();
        let after = follow_by(&mut feed, &asked, start, 120, 600, &mut told);
        let one_by_one = ["52", "53", "54", "55", "56", "57", "58", "59", "60", "61"];
        assert_eq!(names(&after)[..10], one_by_one, "{after:?}");
        assert_eq!(told, (2052..=2060).collect::<Vec<_>>());
    }

    #[test]
    fn a_clock_that_is_set_tells_nothing_twice() {
        use std::sync::atomic::Ordering;
        // Back by an hour: nothing happened.
        let (mut feed, asked, last) = quiet_evening(None, |n| n + 1_000_000);
        let start = feed.next_at;
        follow(&mut feed, &asked, start, 60);
        last.store(53, Ordering::Relaxed);
        let mut told = Vec::new();
        let after = follow_by(&mut feed, &asked, start, 100, -3600, &mut told);
        assert_eq!(names(&after)[..3], ["52", "53", "54"], "{after:?}");
        // Forward again looks like a gap, but what was read stays read.
        last.store(55, Ordering::Relaxed);
        let after = follow_by(&mut feed, &asked, start, 200, 0, &mut told);
        assert_eq!(names(&after)[..4], ["sequence", "55", "54", "56"]);
        assert_eq!(told, (1_000_052..=1_000_055).collect::<Vec<_>>());
        // Back by an hour in a night asleep: that's still a night.
        last.store(57, Ordering::Relaxed);
        let after = follow_by(&mut feed, &asked, start, 300, 8 * 3600, &mut told);
        assert_eq!(names(&after)[..4], ["sequence", "57", "56", "58"]);
        assert_eq!(told, (1_000_052..=1_000_057).collect::<Vec<_>>());
    }

    #[test]
    fn a_count_that_cannot_be_right_does_not_stop_it() {
        use std::sync::atomic::{AtomicU32, Ordering};
        for wrong in [u64::MAX, u64::MAX - 1, 1 << 40] {
            let counts = AtomicU32::new(0);
            let (mut feed, asked) = server(move |name| match name.parse::<u64>() {
                Err(_) if counts.fetch_add(1, Ordering::Relaxed) == 0 => count(wrong),
                Err(_) => count(50),
                Ok(50) => kill(999),
                Ok(51) => kill(2000),
                Ok(_) => (NONE, String::new()),
            });
            let start = feed.next_at;
            let all = follow(&mut feed, &asked, start, 400);
            assert!(names(&all).contains(&"51"), "{wrong}: {all:?}");
            assert_eq!(feed.next, Some(52), "{wrong}");
        }
    }

    #[test]
    fn reads_no_more_of_the_past_than_there_can_be() {
        // As if all of them were new.
        let (mut feed, asked) = server(|name| match name.parse::<u64>() {
            Err(_) => count(5000),
            Ok(..=5000) => kill(1_000_000),
            Ok(_) => (NONE, String::new()),
        });
        let start = feed.next_at;
        let all = follow(&mut feed, &asked, start, 290);
        let past = names(&all)
            .into_iter()
            .filter(|n| !["sequence", "5001"].contains(n));
        assert_eq!(past.count(), MOST_PAST as usize);
    }

    #[test]
    fn a_wait_outlasts_a_restart() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let dir = crate::test_dir::TestDir::new();
        let file = dir.join("zkillboard-wait.json");
        let refusals = AtomicU32::new(0);
        let (mut feed, asked) =
            server(
                move |name| match (refusals.fetch_add(1, Ordering::Relaxed), name) {
                    (0, _) => ("429 No\r\nRetry-After: 3600", String::new()),
                    (_, "sequence") => count(50),
                    _ => (NONE, String::new()),
                },
            );
        feed.source = feed.source.kept_in(&dir);
        let start = feed.next_at;
        follow(&mut feed, &asked, start, 1);
        let until: i64 = read(&file).unwrap();
        assert!((3590..=3600).contains(&(until - now())), "{until}");

        // Dopamisk starts again.
        let source = Source::at(&feed.source.url).kept_in(&dir);
        let mut feed = Feed::new(source, BACK, Instant::now());
        let start = feed.next_at;
        let next_try = feed.source.next_try(start).expect("kills are missing");
        let left = next_try.duration_since(start).as_secs();
        assert!((3580..=3600).contains(&left), "{left}");
        assert!(follow(&mut feed, &asked, start, left).is_empty());
        assert!(file.exists());
        assert!(!follow(&mut feed, &asked, start, 3602).is_empty());
        assert_eq!(feed.source.next_try(start + MAX_ASKED), None);
        assert!(!file.exists(), "it answered");
    }

    #[test]
    fn only_a_wait_that_makes_sense_counts_after_a_restart() {
        let dir = crate::test_dir::TestDir::new();
        let file = dir.join("zkillboard-wait.json");
        let quiet_until = || Source::at("").kept_in(&dir).quiet_until();
        assert_eq!(quiet_until(), None, "there's none");
        let day = MAX_ASKED.as_secs() as i64;
        let [past, far] = [now() - 5, now() + day + 60].map(|t| t.to_string());
        let (least, most) = (i64::MIN.to_string(), i64::MAX.to_string());
        for text in [&past, &far, &least, &most, "soon", "", "[1]"] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(quiet_until(), None, "{text}");
            assert!(!file.exists(), "{text}");
        }
        std::fs::write(&file, (now() + day).to_string()).unwrap();
        assert!(quiet_until().is_some(), "the longest it keeps");
    }

    #[test]
    fn tells_a_wait_in_minutes() {
        let told = [45, 60, 1741, 1800].map(|s| minutes(Duration::from_secs(s)));
        assert_eq!(told, ["45 s", "1 min", "30 min", "30 min"]);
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
