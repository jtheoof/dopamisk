//! Who is in Local in the systems a website watches, as it tells it in one of
//! the JSON formats of `docs/intel-sources.md`: Dopamisk's own, or streams.
//! What it says comes from strangers, and is only as good as they are: names
//! that can't be one and ships that don't exist are left out, and what can't
//! be read is unknown, never empty.

mod news;
mod sides;
mod streams;

pub use news::{Change, Seen, Watch, BLIND};
pub use sides::{judged, Count, Side, Sides};

use crate::eve_api::{is_pilot_name, Pilot};
use crate::eve_data::{types, universe};
use crate::intel::read::Names;
use crate::intel::state::Found;
use crate::intel::watched::Read;
use crate::mining::time::instant;
use crate::source::ask::{Failed, Format, Trouble};
use crate::source::keys::Keys;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The longest answer read. A website may tell more of each stream and
/// pilot than Dopamisk reads: 4 MiB is some 80 streams of 50 pilots with
/// 1 KiB of words each. Read in the background, it's a few times that
/// while it is.
pub const LONGEST: u64 = 4 << 20;
/// The most pieces of JSON (values, keys and what holds them) read in an
/// answer: each is a few hundred bytes once read, and 80 streams of 50 pilots
/// are some 60 000. More would cost far more memory than the answer is long.
const PIECES: usize = 250_000;
const SYSTEMS: usize = 500;
const PILOTS: usize = 200;
/// Of all systems together.
const ALL_PILOTS: usize = 2000;
/// A clock may be so many seconds ahead of the website's.
const AHEAD: i64 = 5;
/// More than there ever were in a system.
const OTHERS: u32 = 10_000;
/// How often an address is asked, in seconds: what a website in Dopamisk's
/// format says, between these, or as often as it says if it doesn't. Never
/// more often than `FLOOR`. Streams don't say: they're asked every `STREAMS`.
const EVERY: (i64, i64) = (2, 60);
const USUALLY: i64 = 5;
pub const FLOOR: i64 = 2;
const STREAMS: i64 = 4;
/// After it fails it's left alone for twice as long as usual, and twice as
/// long each time again, up to this; or as long as it says, a day at most.
const BACK_OFF: i64 = 120;
const LONGEST_WAIT: i64 = 24 * 3600;
const FORMAT: Format = Format {
    field: "dopamisk_intel",
    version: 1,
    what: "intel",
};
pub const KEYS: Keys = Keys {
    service: "dopamisk-intel-source",
    what: "login of the intel watcher",
};

#[derive(Deserialize)]
struct File {
    now: String,
    every: Option<f64>,
    watched: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Which {
    Id(u32),
    Name(String),
}

/// `pilots` has to be there: that nobody is has to be said.
#[derive(Deserialize)]
struct Entry {
    system: Which,
    read: String,
    pilots: Vec<Value>,
    others: Option<u32>,
}

#[derive(Deserialize)]
struct Sent {
    name: String,
    id: Option<u64>,
    /// Whatever it is, the pilot counts.
    ship: Option<Value>,
}

/// A hostile in Local.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub name: String,
    pub id: Option<u64>,
    pub ship: Option<u32>,
    /// What the website says they are, until EVE does.
    pub side: Option<Side>,
}

/// Who was in a system's Local when it was last read.
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    /// Unix time, by our clock.
    pub read: i64,
    pub pilots: Vec<Named>,
    /// Hostiles whose names aren't certain.
    pub others: u32,
}

/// How a website's clock stands to ours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    /// What it said last, and how far behind ours that was.
    site: i64,
    behind: i64,
}

/// The format an address answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dopamisk,
    Streams,
}

/// What an address told.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    /// By the system's index in the universe.
    pub watched: BTreeMap<usize, Local>,
    /// Systems that couldn't be read, or that are too many.
    pub unread: usize,
    /// How often it wants to be asked, in seconds, if it says.
    pub every: Option<i64>,
    pub clock: Clock,
    pub kind: Kind,
}

/// What `text` tells, in whichever format it is. `now`: when it was made, or
/// before that, by our clock: a read must never seem newer than it is.
/// `last`: the clock of the answer before.
pub fn read(text: &str, now: i64, last: Option<Clock>) -> Result<Told, Trouble> {
    // Counted in strings too: that only refuses sooner.
    let pieces = text
        .bytes()
        .filter(|b| matches!(b, b',' | b':' | b'{' | b'['))
        .count();
    if pieces > PIECES {
        return Err(Trouble::TooLong);
    }
    let mut value: Value =
        serde_json::from_str(text).map_err(|_| match text.trim_start().starts_with('<') {
            true => Trouble::Page,
            false => Trouble::NotJson,
        })?;
    if value.get(FORMAT.field).is_some() {
        FORMAT.check(&value)?;
        return ours(value, now, last);
    }
    match value.get_mut("streams").map(Value::take) {
        Some(Value::Array(all)) => Ok(streams::read(all, now)),
        _ => Err(Trouble::Unknown(FORMAT.what)),
    }
}

/// What's in Dopamisk's own format.
fn ours(value: Value, now: i64, last: Option<Clock>) -> Result<Told, Trouble> {
    let ours = Trouble::NotOurs(FORMAT.what);
    let file: File = serde_json::from_value(value).map_err(|_| ours.clone())?;
    let site = to_the_second(&file.now).ok_or(ours)?;
    let clock = match last {
        // An answer that was made before, kept by something in between: it
        // is as old as it was then, and older.
        Some(last) if site <= last.site => last,
        _ => Clock {
            site,
            behind: now - site,
        },
    };
    let all = file.watched.len();
    let entries = file.watched.into_iter().map(|entry| local(entry, clock));
    let (watched, unread) = gather(entries, all);
    if watched.is_empty() && all > 0 {
        return Err(Trouble::Unreadable("systems"));
    }
    let every = file.every.filter(|e| e.is_finite());
    let every = every.map(|e| (e.ceil() as i64).clamp(EVERY.0, EVERY.1));
    Ok(Told {
        watched,
        unread,
        every,
        clock,
        kind: Kind::Dopamisk,
    })
}

/// The systems of `all` there are, as many as may be, and how many of
/// them can't be read or are too many.
fn gather(
    entries: impl Iterator<Item = Option<(usize, Local)>>,
    all: usize,
) -> (BTreeMap<usize, Local>, usize) {
    let mut watched: BTreeMap<usize, Local> = BTreeMap::new();
    let mut unread = all.saturating_sub(SYSTEMS);
    let mut room = ALL_PILOTS;
    for entry in entries.take(SYSTEMS) {
        let Some((system, mut local)) = entry else {
            unread += 1;
            continue;
        };
        local.others += local.pilots.len().saturating_sub(room) as u32;
        local.pilots.truncate(room);
        room -= local.pilots.len();
        // Of two that are as new, the one with somebody there.
        let of = |l: &Local| (l.read, l.pilots.len() as u32 + l.others);
        let newer = |there: &Local| of(there) >= of(&local);
        if !watched.get(&system).is_some_and(newer) {
            watched.insert(system, local);
        }
    }
    (watched, unread)
}

/// A time without its seconds would be up to a minute off.
fn to_the_second(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = |t: &[u8]| t.iter().all(u8::is_ascii_digit);
    let seconds = |t: &[u8]| t.len() >= 19 && t[16] == b':' && digits(&t[17..19]);
    let said = digits(text.as_bytes()) || seconds(text.as_bytes());
    instant(text).filter(|_| said)
}

fn local(entry: Value, clock: Clock) -> Option<(usize, Local)> {
    let entry: Entry = serde_json::from_value(entry).ok()?;
    let system = match entry.system {
        Which::Id(id) => universe().with_id(id)?,
        Which::Name(name) => universe().find(&name)?,
    };
    // Nobody reads it later than now. If a clock is that wrong, nobody can
    // tell how old the read is: it would seem new until the time comes.
    let read = to_the_second(&entry.read)?;
    if read > clock.site + AHEAD {
        return None;
    }
    let read = read.min(clock.site) + clock.behind;
    let all = entry.pilots.len();
    let mut pilots: Vec<Named> = Vec::new();
    let mut twice = 0;
    for pilot in entry.pilots.into_iter().take(PILOTS).filter_map(named) {
        let same = |p: &Named| p.name.eq_ignore_ascii_case(&pilot.name);
        match pilots.iter().any(same) {
            true => twice += 1,
            false => pilots.push(pilot),
        }
    }
    // Whoever can't be read is there all the same.
    let unnamed = (all - pilots.len() - twice) as u32;
    let others = entry.others.unwrap_or(0).min(OTHERS) + unnamed.min(OTHERS);
    let local = Local {
        read,
        pilots,
        others,
    };
    Some((system, local))
}

fn named(pilot: Value) -> Option<Named> {
    let Sent { name, id, ship } = serde_json::from_value(pilot).ok()?;
    let name = name.trim();
    let ship = ship.and_then(|ship| match ship {
        Value::String(name) => types().ship(&name).map(|t| t.id),
        ship => {
            let id = u32::try_from(ship.as_u64()?).ok()?;
            types().is_ship(id).then_some(id)
        }
    });
    is_pilot_name(name).then(|| Named {
        name: name.to_string(),
        // EVE has no higher ones, and refuses to be asked.
        id: id.filter(|&id| id > 0 && id <= i32::MAX as u64),
        ship,
        side: None,
    })
}

/// Names without an ID are looked up, so many of them in so many seconds, and
/// so many pilots are asked about: whatever a website sends, it can't have us
/// keep EVE's API busy.
const NAMES: usize = 300;
const IDS: usize = 2000;
const WHILE: i64 = 600;
/// A name EVE didn't answer for is asked about again after so long, and what
/// it said counts for so long.
const AGAIN: i64 = 60;
const KEPT: i64 = 3600;

/// The pilots a website tells of, as EVE knows them.
#[derive(Default)]
pub struct Who {
    /// What EVE said of a name, if it did, and when it was asked.
    names: HashMap<String, (Option<Option<Pilot>>, i64)>,
    /// Whom somebody was asked about by their ID, and when.
    ids: HashMap<u64, i64>,
    /// When counting began, and how many names and IDs there were since.
    since: i64,
    used: (usize, usize),
}

impl Who {
    fn count(&mut self, now: i64) {
        if now - self.since >= WHILE || now < self.since {
            (self.since, self.used) = (now, (0, 0));
        }
        self.names.retain(|_, (_, asked)| now - *asked < KEPT);
        self.ids.retain(|_, asked| now - *asked < KEPT);
    }

    /// The names to look up now.
    pub fn unknown(&mut self, watched: &BTreeMap<usize, Local>, now: i64) -> Vec<String> {
        self.count(now);
        let pilots = watched.values().flat_map(|l| &l.pilots);
        let names = pilots.filter(|p| p.id.is_none()).map(|p| &p.name);
        let asks = |name: &&String| match self.names.get(*name) {
            Some((None, asked)) => now - asked >= AGAIN,
            Some(_) => false,
            None => true,
        };
        let names: BTreeSet<&String> = names.filter(asks).collect();
        let room = NAMES.saturating_sub(self.used.0);
        let names: Vec<String> = names.into_iter().take(room).cloned().collect();
        self.used.0 += names.len();
        for name in &names {
            self.names.insert(name.clone(), (None, now));
        }
        names
    }

    pub fn learn(&mut self, said: Names) {
        for (name, pilot) in said {
            if let Some((known, _)) = self.names.get_mut(&name) {
                *known = Some(pilot);
            }
        }
    }

    /// The pilots in `reads` nobody was asked about lately.
    pub fn new_pilots(&mut self, reads: &BTreeMap<usize, Read>, now: i64) -> Vec<u64> {
        self.count(now);
        let mut new = Vec::new();
        for found in reads.values().flat_map(|r| &r.found) {
            let Found::Pilot { id, .. } = found else {
                continue;
            };
            if self.used.1 < IDS && !self.ids.contains_key(id) {
                self.ids.insert(*id, now);
                self.used.1 += 1;
                new.push(*id);
            }
        }
        new
    }

    /// Who was in the systems, for the map. Nobody is left out: whoever isn't
    /// known, or not yet, is one of the others.
    pub fn reads(&self, watched: &BTreeMap<usize, Local>) -> BTreeMap<usize, Read> {
        let read = |local: &Local| Read {
            read: local.read,
            found: self.found(&local.pilots, local.others),
        };
        watched.iter().map(|(&s, l)| (s, read(l))).collect()
    }

    /// `pilots` and so many `others`, as intel: whoever isn't known is one
    /// of the others. The ships of those it says what they fly are counted,
    /// as in a report.
    /// What the website says those of `pilots` are who are known.
    pub fn sides<'a>(&self, pilots: impl IntoIterator<Item = &'a Named>) -> Sides {
        let id = |p: &Named| {
            p.id.or_else(|| Some(self.names.get(&p.name)?.0.clone()??.id))
        };
        (pilots.into_iter())
            .filter_map(|p| Some((id(p)?, p.side?)))
            .collect()
    }

    pub fn found(&self, pilots: &[Named], mut others: u32) -> Vec<Found> {
        let mut found: Vec<Found> = Vec::new();
        for Named { name, id, ship, .. } in pilots {
            let known = || self.names.get(name)?.0.clone()?;
            let pilot = match id {
                Some(id) => Some((*id, name.clone())),
                None => known().map(|p| (p.id, p.name)),
            };
            let ship = *ship;
            match pilot {
                Some((id, name)) => found.push(Found::Pilot { id, name, ship }),
                None => others += 1,
            }
        }
        if others > 0 {
            found.push(Found::Others(others));
        }
        crate::intel::state::with_ships(&mut found);
        found
    }
}

/// How often a source is asked when it answers, in seconds: as often as the
/// user chose, or as suits its format, if it's known; never more often than
/// a website in Dopamisk's format says, nor than every `FLOOR`.
pub fn every(chosen: Option<u32>, kind: Option<Kind>, said: Option<i64>) -> i64 {
    let usual = match kind {
        Some(Kind::Streams) => STREAMS,
        Some(Kind::Dopamisk) | None => said.unwrap_or(USUALLY),
    };
    let every = chosen.map_or(usual, i64::from);
    every.max(said.unwrap_or(0)).max(FLOOR)
}

/// How long to wait before asking again, in seconds, after it failed so many
/// times in a row: twice as long as usual, and twice that each time again, up
/// to `BACK_OFF`; or as long as it said. `jitter`, from 0 to 1, makes it a
/// little sooner, so that those that failed together don't ask together.
pub fn wait(failed: Option<&Failed>, times: u32, every: i64, jitter: f64) -> i64 {
    if let Some(said) = failed.and_then(|f| f.wait) {
        // Not sooner than usual, even if it's chosen past the longest.
        return said.min(LONGEST_WAIT).max(every);
    }
    let twice = times.saturating_sub(1).min(10);
    let wait = (2 * every).saturating_mul(1 << twice).min(BACK_OFF);
    let sooner = wait as f64 * 0.1 * jitter.clamp(0.0, 1.0);
    (wait - sooner as i64).max(every)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-21 16:05:29, as in the example.
    const SITE: i64 = 1_797_869_129;
    /// The one in the documentation.
    const EXAMPLE: &str = include_str!("../../docs/intel-sources.example.json");

    fn at(system: &str) -> usize {
        universe().find(system).unwrap()
    }

    #[test]
    fn the_example() {
        // Our clock is an hour ahead: that changes nothing.
        let now = SITE + 3600;
        let told = read(EXAMPLE, now, None).unwrap();
        assert_eq!(
            (told.unread, told.every, told.watched.len()),
            (0, Some(5), 3)
        );
        assert_eq!(told.kind, Kind::Dopamisk);
        let hed = &told.watched[&at("HED-GP")];
        assert_eq!((hed.read, hed.others), (now - 4, 1));
        let sabre = types().ship("Sabre").map(|t| t.id);
        let named = |name: &str, id, ship| Named {
            name: name.into(),
            id,
            ship,
            side: None,
        };
        assert_eq!(
            hed.pilots,
            [
                named("Ana Prime", Some(1001), sabre),
                named("Bob Prime", None, None)
            ]
        );
        let empty = &told.watched[&at("V-3YG7")];
        assert_eq!((empty.pilots.len(), empty.others), (0, 0));
        assert_eq!(now - empty.read, 13 * 60 + 19);
        // The page has the same.
        let page = include_str!("../../docs/intel-sources.md");
        assert!(page.contains(EXAMPLE.trim()));
    }

    fn file(watched: &str) -> Result<Told, Trouble> {
        let now = r#""now":"2026-12-21T16:05:29Z""#;
        read(
            &format!(r#"{{"dopamisk_intel":1,{now},"watched":[{watched}]}}"#),
            SITE,
            None,
        )
    }

    fn jita(more: &str) -> Local {
        let read = r#""system":"Jita","read":"2026-12-21T16:05:20Z""#;
        let told = file(&format!("{{{read},{more}}}")).unwrap();
        told.watched[&at("Jita")].clone()
    }

    #[test]
    fn what_is_not_said_is_not_empty() {
        let good = r#"{"system":30000142,"read":"2026-12-21T16:05:20Z","pilots":[]}"#;
        for bad in [
            r#"{"system":"HED-GP","read":"2026-12-21T16:05:20Z"}"#,
            r#"{"system":"HED-GP","read":"2026-12-21T16:05:20Z","pilots":null}"#,
            r#"{"system":"HED-GP","read":"2026-12-21T16:05:20Z","pilots":[],"others":-1}"#,
            r#"{"system":"HED-GP","read":"soon","pilots":[]}"#,
            r#"{"system":"HED-GP","pilots":[]}"#,
            r#"{"system":"Nowhere","read":"2026-12-21T16:05:20Z","pilots":[]}"#,
            "7",
        ] {
            let told = file(&format!("{good},{bad}")).unwrap();
            assert_eq!((told.watched.len(), told.unread), (1, 1), "{bad}");
            assert_eq!(file(bad), Err(Trouble::Unreadable("systems")));
        }
        assert!(file("").unwrap().watched.is_empty());
        let ours = Err(Trouble::NotOurs("intel"));
        // Without the format's field, it's in none.
        let none = read(r#"{"watched":[]}"#, SITE, None);
        assert_eq!(none, Err(Trouble::Unknown("intel")));
        // Without its clock nothing says how old the reads are.
        let no_clock = r#"{"dopamisk_intel":1,"watched":[]}"#;
        assert_eq!(read(no_clock, SITE, None), ours);
    }

    #[test]
    fn says_which_format_an_answer_is_not_in() {
        let page = "\n  <!DOCTYPE html><html><body>Log in</body></html>";
        assert_eq!(read(page, SITE, None).err(), Some(Trouble::Page));
        assert_eq!(
            read(r#"{"streams":"#, SITE, None).err(),
            Some(Trouble::NotJson)
        );
        // A list of something else, or streams that aren't a list.
        for other in ["[]", r#"[{"stream":"HED-GP"}]"#, r#"{"streams":{}}"#] {
            let told = read(other, SITE, None);
            assert_eq!(told.err(), Some(Trouble::Unknown("intel")), "{other}");
        }
        // None watched is no fault.
        let told = read(r#"{"streams":[]}"#, SITE, None).unwrap();
        assert_eq!((told.watched.len(), told.unread), (0, 0));
    }

    #[test]
    fn whoever_cannot_be_read_still_counts() {
        let local = jita(
            r#""others":2,"pilots":[{"name":"Ana Prime","ship":"Bicycle"},{"name":"ana prime"},
               {"name":"<b>Bob</b>"},{"name":"Cleo\nPrime"},{"name":"Dee \u202e Prime"},{"id":7},8]"#,
        );
        assert_eq!(local.pilots.len(), 1);
        assert_eq!(
            (&*local.pilots[0].name, local.pilots[0].ship),
            ("Ana Prime", None)
        );
        assert_eq!(local.others, 7);
        let many: Vec<String> = (0..PILOTS + 5)
            .map(|i| format!(r#"{{"name":"Pilot {i}"}}"#))
            .collect();
        let local = jita(&format!(r#""pilots":[{}]"#, many.join(",")));
        assert_eq!((local.pilots.len(), local.others), (PILOTS, 5));
        let most = jita(r#""pilots":[],"others":4294967295"#);
        assert_eq!(most.others, OTHERS);
    }

    #[test]
    fn too_many_systems_are_left_out() {
        let one = |s: &crate::eve_data::universe::System| {
            let id = s.id;
            format!(r#"{{"system":{id},"read":"2026-12-21T16:05:20Z","pilots":[]}}"#)
        };
        let all: Vec<String> = universe().systems[..SYSTEMS + 3].iter().map(one).collect();
        let told = file(&all.join(",")).unwrap();
        assert_eq!((told.watched.len(), told.unread), (SYSTEMS, 3));
    }

    #[test]
    fn an_answer_of_crumbs_is_not_read() {
        // Short, but each crumb would be a few hundred bytes once read.
        let crumbs = format!(r#"{{"streams":[{}{{}}]}}"#, "{},".repeat(PIECES));
        assert!(crumbs.len() < LONGEST as usize);
        assert_eq!(read(&crumbs, 0, None).err(), Some(Trouble::TooLong));
    }

    #[test]
    fn an_old_answer_is_not_a_new_one() {
        let first = read(EXAMPLE, SITE + 10, None).unwrap();
        // The same again, a minute later, from something that kept it.
        let again = read(EXAMPLE, SITE + 70, Some(first.clock)).unwrap();
        assert_eq!(again.watched, first.watched);
        // A new one, by a clock that was set right.
        let newer = EXAMPLE.replace("16:05:29Z", "16:06:29Z");
        let newer = read(&newer, SITE + 60, Some(first.clock)).unwrap();
        assert_eq!(newer.watched[&at("HED-GP")].read, SITE - 4);
    }

    #[test]
    fn the_ships_it_says_are_counted() {
        let sabre = types().ship("Sabre").map(|t| t.id);
        let named = |name: &str, id, ship| Named {
            name: name.into(),
            id: Some(id),
            ship,
            side: None,
        };
        let pilots = [
            named("Ana Prime", 1, sabre),
            named("Bob Prime", 2, sabre),
            named("Cyd Prime", 3, None),
        ];
        let found = Who::default().found(&pilots, 0);
        let ships: Vec<&Found> = found
            .iter()
            .filter(|f| matches!(f, Found::Ship { .. }))
            .collect();
        assert_eq!(
            ships,
            [&Found::Ship {
                ship: sabre.unwrap(),
                count: 2
            }]
        );
    }

    #[test]
    fn who_is_not_known_is_one_of_the_others() {
        let mut told = read(EXAMPLE, SITE, None).unwrap().watched;
        let hed = told.get_mut(&at("HED-GP")).unwrap();
        for name in ["Cleo Prime", "Dee Prime"] {
            let (name, id, ship) = (name.to_string(), None, None);
            hed.pilots.push(Named {
                name,
                id,
                ship,
                side: None,
            });
        }
        let mut who = Who::default();
        // Before EVE says who they are, they're there all the same.
        let first = who.reads(&told);
        assert_eq!(
            first[&at("HED-GP")]
                .found
                .iter()
                .find(|f| matches!(f, Found::Others(_))),
            Some(&Found::Others(4))
        );
        let names = who.unknown(&told, SITE);
        assert_eq!(names, ["Bob Prime", "Cleo Prime", "Dee Prime"]);
        let bob = Pilot {
            id: 7,
            name: "Bob Prime".into(),
            activity: crate::eve_api::Activity::Active,
        };
        // EVE has no Cleo, and didn't say of Dee.
        who.learn([(names[0].clone(), Some(bob)), (names[1].clone(), None)].into());
        assert!(who.unknown(&told, SITE + 5).is_empty());
        assert_eq!(who.unknown(&told, SITE + AGAIN), ["Dee Prime"]);
        let reads = who.reads(&told);
        let new = who.new_pilots(&reads, SITE);
        assert_eq!(new, [1001, 7]);
        assert!(who.new_pilots(&reads, SITE + 5).is_empty());
        let found = &reads[&at("HED-GP")].found;
        let ids: Vec<u64> = found
            .iter()
            .filter_map(|f| match f {
                Found::Pilot { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [1001, 7]);
        assert_eq!(
            found.iter().find(|f| matches!(f, Found::Others(_))),
            Some(&Found::Others(3))
        );
        assert!(reads[&at("V-3YG7")].found.is_empty());
    }

    #[test]
    fn a_website_cannot_keep_eve_busy() {
        let mut who = Who::default();
        let mut asked = (0, 0);
        for n in 0..100 {
            let pilot = |i: usize| {
                let (name, ship) = (format!("Pilot {}", n * 1000 + i), None);
                let id = (i >= 100).then_some((n * 1000 + i) as u64);
                Named {
                    name,
                    id,
                    ship,
                    side: None,
                }
            };
            let local = Local {
                read: SITE,
                pilots: (0..200).map(pilot).collect(),
                others: 0,
            };
            let watched = BTreeMap::from([(1, local)]);
            let now = SITE + 5 * n as i64;
            asked.0 += who.unknown(&watched, now).len();
            let reads = who.reads(&watched);
            asked.1 += who.new_pilots(&reads, now).len();
        }
        assert_eq!(asked, (NAMES, IDS));
    }

    #[test]
    fn a_read_from_the_future_is_unknown() {
        let read = |time: &str| {
            let good = r#"{"system":"Jita","read":"2026-12-21T16:05:20Z","pilots":[]}"#;
            let read = format!(r#"{{"system":"HED-GP","read":"{time}","pilots":[]}}"#);
            let told = file(&format!("{good},{read}")).unwrap();
            told.watched.get(&at("HED-GP")).map(|l| l.read - SITE)
        };
        // A second or two is only how clocks are.
        assert_eq!(read("2026-12-21T16:05:32Z"), Some(0));
        assert_eq!(read("2026-12-21T16:15:29Z"), None);
        // Local time, without saying so.
        assert_eq!(read("2026-12-21T18:05:20"), None);
        assert_eq!(read("2026-12-21T18:05:20+02:00"), Some(-9));
        for vague in ["2026-12-21T16:05Z", "2026-12-21T16:05:xxZ"] {
            assert_eq!(read(vague), None, "{vague}");
        }
    }

    #[test]
    fn how_often_it_is_asked() {
        let every = |every: &str| {
            let text = EXAMPLE.replace(r#""every": 5"#, &format!(r#""every": {every}"#));
            read(&text, SITE, None).unwrap().every
        };
        let said = ["0", "3.2", "30", "1e300", "null"].map(every);
        assert_eq!(said, [Some(2), Some(4), Some(30), Some(60), None]);
        // What the user chose, but never more often than the website says,
        // nor than every 2 seconds.
        let streams = Some(Kind::Streams);
        assert_eq!(super::every(None, streams, None), 4);
        assert_eq!(super::every(None, Some(Kind::Dopamisk), Some(10)), 10);
        assert_eq!(super::every(None, None, None), 5);
        assert_eq!(super::every(Some(15), streams, None), 15);
        assert_eq!(super::every(Some(2), Some(Kind::Dopamisk), Some(10)), 10);
        assert_eq!(super::every(Some(0), streams, None), FLOOR);
        // Twice as long after an error, and twice that again, up to 2
        // minutes, whatever went wrong; a little sooner with jitter.
        let failed = |trouble, wait| Failed { trouble, wait };
        let gone = failed(Trouble::NoAnswer, None);
        let waits = [1, 2, 3, 4, 5, 40].map(|times| wait(Some(&gone), times, 4, 0.0));
        assert_eq!(waits, [8, 16, 32, 64, 120, 120]);
        assert_eq!(wait(Some(&failed(Trouble::Says(500), None)), 1, 4, 0.0), 8);
        assert_eq!(wait(None, 1, 4, 0.0), 8);
        assert_eq!(wait(Some(&gone), 5, 4, 1.0), 108);
        assert_eq!(wait(Some(&gone), 1, 4, 1.0), 8);
        // What it asks for wins.
        let busy = |wait_for| wait(Some(&failed(Trouble::Says(429), Some(wait_for))), 1, 4, 0.5);
        assert_eq!(
            [busy(-5), busy(900), busy(i64::MAX)],
            [4, 900, LONGEST_WAIT]
        );
        let rare = failed(Trouble::Says(503), Some(60));
        assert_eq!(
            wait(Some(&rare), 1, LONGEST_WAIT + 1, 0.0),
            LONGEST_WAIT + 1
        );
    }
}
