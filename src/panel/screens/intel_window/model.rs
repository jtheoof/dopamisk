//! What an Intel window lists, worked out from what's known and from the
//! window's own filters: a row for each system with something going on or
//! quiet since, and all that came in, a line each.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::crowds::{self, groups, Group};
use crate::config::{IntelWindow, Near};
use crate::eve_data::{self, types, universe::Space};
use crate::feed::entry::{self, Entry, What};
use crate::intel::follow::Heard;
use crate::intel::kills::Kill;
use crate::intel::range::Range;
use crate::intel::read::{Keyword, Kind as Word};
use crate::intel::source::Source;
use crate::intel::state::{Dated, Flown, Found, Known};
use crate::intel::wormholes::Wormhole;
use crate::panel::screens::intel_rows::{ship_name, CLEAR};
use crate::panel::screens::intel_search::Flying;
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// The most of what happened to my characters, or EVE notified of, that a
/// system's row says. All of it is in Messages.
const EVENTS: usize = 2;

/// All there is to list.
pub struct Told<'a> {
    pub known: &'a Known,
    /// The last ship each pilot was seen in: only a hint of what they fly.
    pub flown: &'a Flown,
    /// What happened, the newest first.
    pub entries: &'a [Rc<Entry>],
    pub heard: &'a [Rc<Heard>],
    pub kills: &'a [Rc<Kill>],
    /// The wormholes that may still be there.
    pub wormholes: &'a [(usize, Wormhole)],
    pub alerts_for: &'a dyn Fn(usize, i64) -> Vec<String>,
}

/// What a window asks for.
pub struct Asked<'a> {
    pub window: &'a IntelWindow,
    /// Lowercase.
    pub term: &'a str,
    /// Who flies for it.
    pub flying: &'a Flying,
    pub jumps: &'a HashMap<usize, u32>,
    pub range: &'a Range,
    pub who: &'a Standings,
    pub now: i64,
    /// How long what's said counts, in seconds.
    pub expires: i64,
}

/// A system's row.
#[derive(Debug, Clone, PartialEq)]
pub struct System {
    pub system: usize,
    /// From the nearest character, if one can get there.
    pub jumps: Option<u32>,
    /// When something was last said of it.
    pub time: i64,
    /// What alerts ask for it, in their sentences.
    pub alerts: Vec<String>,
    /// The entries it's from, for its alert.
    pub entries: Vec<u64>,
    /// When a wormhole there was reported and by whom, if what's said now
    /// doesn't tell.
    pub wormhole: Option<(i64, Vec<Source>)>,
    pub says: Says,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Says {
    /// It still counts: what each source said, the newest first.
    Now(Vec<Part>),
    /// Nothing but a wormhole that may still be there: who told of it.
    Wormhole(Vec<Source>),
    /// It's been quiet since: who told of it, and in a few words what it was.
    Earlier(Vec<Source>, String),
}

/// What one source says.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub from: Source,
    /// Who said it there, or whose client saw it.
    pub by: Option<String>,
    pub time: i64,
    pub what: Line,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Groups(Vec<Group>),
    /// Something that happened, and whether it's a danger to my own.
    Event(entry::Said, bool),
}

/// One thing that came in.
#[derive(Debug, Clone)]
pub struct Message {
    pub from: Source,
    pub time: i64,
    pub alerts: Vec<String>,
    pub what: Words,
}

#[derive(Debug, Clone)]
pub enum Words {
    Heard(Rc<Heard>),
    Kill(Rc<Kill>),
    Event(Rc<Entry>),
}

/// What's listed, and what isn't.
#[derive(Debug)]
pub struct Listed<T> {
    pub rows: Vec<T>,
    /// How many have something from each source, shown or not.
    pub counts: HashMap<Source, usize>,
    /// How many the sources and the search leave out.
    pub filtered: usize,
    /// How many are too far.
    pub farther: usize,
    /// Of those, how many have what's searched for.
    pub found_farther: usize,
}

impl<T> Listed<T> {
    fn new() -> Self {
        Listed {
            rows: Vec::new(),
            counts: HashMap::new(),
            filtered: 0,
            farther: 0,
            found_farther: 0,
        }
    }

    fn count(&mut self, sources: &[Source]) {
        for source in sources {
            *self.counts.entry(source.clone()).or_default() += 1;
        }
    }
}

impl System {
    pub fn is_now(&self) -> bool {
        matches!(self.says, Says::Now(_))
    }

    fn sources(&self) -> Vec<Source> {
        match &self.says {
            Says::Earlier(from, _) | Says::Wormhole(from) => from.clone(),
            Says::Now(parts) => {
                let mut all: Vec<Source> = Vec::new();
                for part in parts {
                    if !all.contains(&part.from) {
                        all.push(part.from.clone());
                    }
                }
                all
            }
        }
    }

    /// The pilots and ships it shows, for their pictures.
    pub fn named(&self) -> Vec<Picture> {
        let Says::Now(parts) = &self.says else {
            return Vec::new();
        };
        parts.iter().flat_map(Part::named).collect()
    }

    /// The times it shows how long ago they were.
    pub fn times(&self) -> Vec<i64> {
        let mut times = vec![self.time];
        if let Says::Now(parts) = &self.says {
            times.extend(parts.iter().map(|p| p.time));
            for part in parts {
                if let Line::Groups(groups) = &part.what {
                    times.extend(groups.iter().map(|g| g.time));
                }
            }
        }
        times
    }
}

impl Part {
    pub fn named(&self) -> Vec<Picture> {
        match &self.what {
            Line::Groups(groups) => crowds::named(groups),
            Line::Event(..) => Vec::new(),
        }
    }
}

impl Asked<'_> {
    fn shows(&self, source: &Source) -> bool {
        source.is_shown(self.window)
    }

    /// Whether how near it is lets it in. What an alert asked for is, however
    /// far.
    fn is_near(&self, systems: &[usize], alerted: bool) -> bool {
        if alerted {
            return true;
        }
        if self.window.near == Near::Alerts {
            return false;
        }
        // Nobody can follow them into the Abyss.
        let reached = |system: usize| {
            let universe = eve_data::universe();
            let region = universe.region(universe.systems[system].region);
            region.is_none_or(|r| r.space() != Space::Abyssal)
        };
        let near = |&s: &usize| self.range.has(s, self.jumps) && reached(s);
        systems.is_empty() || systems.iter().any(near)
    }

    /// Whether the window has an entry in one of its tabs, whatever is
    /// searched for.
    pub fn lists(&self, entry: &Entry) -> bool {
        let sources = entry.sources();
        let system: Vec<usize> = entry.system.into_iter().collect();
        !self.is_over(entry)
            && sources.iter().any(|s| self.shows(s))
            && self.is_near(&system, entry.alerted.is_some())
    }

    fn is_called(&self, system: usize) -> bool {
        let has = |text: &str| text.to_lowercase().contains(self.term);
        let universe = eve_data::universe();
        let at = &universe.systems[system];
        has(&at.name) || universe.region(at.region).is_some_and(|r| has(&r.name))
    }

    fn is_over(&self, entry: &Entry) -> bool {
        entry.alerted.is_none() && entry.is_old(self.now)
    }

    /// What an entry says, in a few words.
    fn words(&self, entry: &Entry) -> entry::Said {
        entry.said(eve_data::universe(), types(), self.who)
    }
}

pub fn joined(said: &entry::Said) -> String {
    let first = std::iter::once(said.first.clone());
    let all = first.chain(said.friendly.clone()).chain(said.rest.clone());
    all.filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// Who last said something about each system in each channel.
type Authors<'a> = HashMap<(usize, &'a str), &'a str>;

fn authors(heard: &[Rc<Heard>]) -> Authors<'_> {
    let mut authors = Authors::new();
    for heard in heard {
        let report = &heard.report;
        for system in about(heard) {
            authors.insert((system, &report.channel), &report.author);
        }
    }
    authors
}

/// The systems a message is about.
pub fn about(heard: &Heard) -> Vec<usize> {
    let mut all = heard.sense.systems.clone();
    for system in heard.system.into_iter().chain(heard.sense.moved_to) {
        if !all.contains(&system) {
            all.push(system);
        }
    }
    all
}

/// The systems with something going on, then those quiet since.
pub fn systems(told: &Told, asked: &Asked) -> Listed<System> {
    let mut by_system: BTreeMap<usize, (&[Dated], Vec<&Rc<Entry>>)> = BTreeMap::new();
    for (&system, known) in told.known {
        by_system.insert(system, (known, Vec::new()));
    }
    for entry in told.entries.iter().filter(|e| !asked.is_over(e)) {
        if let Some(system) = entry.system {
            by_system.entry(system).or_default().1.push(entry);
        }
    }
    for (system, _) in told.wormholes {
        by_system.entry(*system).or_default();
    }
    let wormholes: HashMap<usize, &Wormhole> =
        (told.wormholes.iter()).map(|(s, w)| (*s, w)).collect();
    let authors = authors(told.heard);
    let mut listed = Listed::new();
    for (system, (known, entries)) in by_system {
        let row = |shows: &dyn Fn(&Source) -> bool| {
            let row = row(system, known, &entries, &authors, told.flown, shows, asked);
            let Some(hole) = wormholes.get(&system) else {
                return row;
            };
            with_wormhole(row, system, known, hole, shows, asked)
        };
        let Some(all) = row(&|_| true) else {
            continue;
        };
        if !asked.is_near(&[system], !all.alerts.is_empty()) {
            listed.farther += 1;
            if !asked.term.is_empty() && has(&all, known, &entries, asked) {
                listed.found_farther += 1;
            }
            continue;
        }
        listed.count(&all.sources());
        match row(&|s| asked.shows(s)) {
            // An alert may have asked for what's left out alone.
            Some(row)
                if asked.is_near(&[system], !row.alerts.is_empty())
                    && has(&row, known, &entries, asked) =>
            {
                listed.rows.push(row)
            }
            _ => listed.filtered += 1,
        }
    }
    let far = |row: &System| row.jumps.unwrap_or(u32::MAX);
    let nearest = asked.window.nearest_first;
    listed.rows.sort_by_key(|row| {
        let time = Reverse(row.time);
        let group = match row.says {
            Says::Now(_) => 0,
            Says::Wormhole(_) => 1,
            Says::Earlier(..) => 2,
        };
        match nearest && group < 2 {
            true => (group, far(row), time, 0),
            false => (group, 0, time, far(row)),
        }
    });
    listed
}

/// Whether a system's row has what's searched for.
fn has(row: &System, known: &[Dated], entries: &[&Rc<Entry>], asked: &Asked) -> bool {
    let term = asked.term;
    let is_hole = row.wormhole.is_some() || matches!(row.says, Says::Wormhole(_));
    let is_hole = is_hole && "wormhole".contains(term);
    if term.is_empty() || is_hole || asked.is_called(row.system) {
        return true;
    }
    let shown = |d: &&Dated| d.mentions.iter().any(|m| asked.shows(&m.by));
    let mut known = known.iter().filter(shown);
    let of_row = |e: &&&Rc<Entry>| row.entries.contains(&e.id);
    (row.is_now() && known.any(|d| crowds::matches(d, term, asked.flying)))
        || (entries.iter().filter(of_row)).any(|e| says(e, term, asked))
}

/// Whether an entry has `term` in what's shown of it.
fn says(entry: &Entry, term: &str, asked: &Asked) -> bool {
    let Some(entry) = entry.told_by(|s| asked.shows(s)) else {
        return false;
    };
    let said = joined(&asked.words(&entry)).to_lowercase();
    said.contains(term)
        || (entry.place(eve_data::universe()).to_lowercase()).contains(term)
        || entry.pilots().any(|id| asked.flying.has(id))
}

/// A system's `row` with the wormhole there: on a line of its own while
/// something goes on, else it's all the row says.
fn with_wormhole(
    row: Option<System>,
    system: usize,
    known: &[Dated],
    hole: &Wormhole,
    shows: &dyn Fn(&Source) -> bool,
    asked: &Asked,
) -> Option<System> {
    let from = hole.mentions.iter().map(|m| m.by.clone());
    let from: Vec<Source> = from.filter(|s| shows(s)).collect();
    if from.is_empty() {
        return row;
    }
    let said = |d: &Dated| d.found == Found::Wormhole && d.cleared.is_none();
    let time = hole.time;
    Some(match row {
        Some(row) if row.is_now() => System {
            wormhole: (!known.iter().any(said)).then_some((time, from)),
            ..row
        },
        row => {
            let (alerts, entries) = row.map(|r| (r.alerts, r.entries)).unwrap_or_default();
            System {
                system,
                jumps: asked.jumps.get(&system).copied(),
                time,
                alerts,
                entries,
                wormhole: None,
                says: Says::Wormhole(from),
            }
        }
    })
}

fn row(
    system: usize,
    known: &[Dated],
    entries: &[&Rc<Entry>],
    authors: &Authors,
    flown: &Flown,
    shows: &dyn Fn(&Source) -> bool,
    asked: &Asked,
) -> Option<System> {
    let mut parts = said(system, known, authors, shows, asked.who, flown);
    // What's going on there: its alerts are the row's. The last may be a
    // "clear", which has none.
    let is_intel = |e: &&Rc<Entry>| matches!(e.what, What::Intel(_)) && !e.is_clear();
    let mut current: Vec<Entry> = Vec::new();
    if let Some(oldest) = parts.iter().map(|p| p.time).min() {
        let last = entries.iter().copied().find(is_intel);
        let last = last.filter(|e| e.time >= oldest - crowds::TOGETHER);
        current.extend(last.and_then(|e| e.told_by(shows)));
    }
    let mut events: HashMap<Source, usize> = HashMap::new();
    // A watcher's are in Messages: here it has a line of its own.
    let is_event = |e: &&&Rc<Entry>| !matches!(e.what, What::Intel(_) | What::Watch(_));
    for entry in entries.iter().filter(is_event) {
        let Some(from) = entry.sources().into_iter().next().filter(shows) else {
            continue;
        };
        if asked.now - entry.time >= asked.expires {
            continue;
        }
        let count = events.entry(from.clone()).or_default();
        *count += 1;
        if *count <= EVENTS {
            parts.push(Part {
                by: whose(entry),
                from,
                time: entry.time,
                what: Line::Event(asked.words(entry), entry.is_danger(asked.who)),
            });
        }
        current.push((***entry).clone());
    }
    let says = if parts.is_empty() {
        let told = entries.iter().filter_map(|e| e.told_by(shows));
        current = told.collect();
        let first = current.iter().find(|e| !e.is_clear())?;
        let mut from: Vec<Source> = Vec::new();
        for source in current.iter().flat_map(|e| e.sources()).filter(shows) {
            if !from.contains(&source) {
                from.push(source);
            }
        }
        Says::Earlier(from, joined(&asked.words(first)))
    } else {
        parts.sort_by_key(|p| Reverse(p.time));
        Says::Now(parts)
    };
    let time = match &says {
        Says::Now(parts) => parts.first()?.time,
        Says::Earlier(..) | Says::Wormhole(_) => current.first()?.time,
    };
    let mut alerts: Vec<String> = Vec::new();
    for alert in current.iter().flat_map(|e| &e.alerts) {
        if !alerts.contains(alert) {
            alerts.push(alert.clone());
        }
    }
    Some(System {
        system,
        jumps: asked.jumps.get(&system).copied(),
        time,
        alerts,
        entries: current.iter().map(|e| e.id).collect(),
        wormhole: None,
        says,
    })
}

/// What's known there, each thing on the line of who last said it.
fn said(
    system: usize,
    known: &[Dated],
    authors: &Authors,
    shows: &dyn Fn(&Source) -> bool,
    who: &Standings,
    flown: &Flown,
) -> Vec<Part> {
    let mut by: BTreeMap<Source, Vec<Dated>> = BTreeMap::new();
    for dated in known {
        let last = (dated.mentions.iter())
            .filter(|m| shows(&m.by))
            .max_by_key(|m| m.time);
        let Some(last) = last else { continue };
        let from = match &dated.cleared_by {
            Some(by) if dated.cleared.is_some() => by,
            _ => &last.by,
        };
        if shows(from) {
            by.entry(from.clone()).or_default().push(Dated {
                time: last.time,
                ..dated.clone()
            });
        }
    }
    let parts = by.into_iter().filter_map(|(from, known)| {
        let groups = groups(&known.iter().collect::<Vec<_>>(), who, flown);
        let time = groups.iter().map(|g| g.time).max()?;
        let by = match &from {
            Source::Channel(name) => authors.get(&(system, &**name)).map(|a| a.to_string()),
            Source::Kind(_) | Source::Website(_) => None,
        };
        Some(Part {
            from,
            by,
            time,
            what: Line::Groups(groups),
        })
    });
    parts.collect()
}

/// Which of my characters saw it, or it happened to, or who wrote it.
pub fn whose(entry: &Entry) -> Option<String> {
    match &entry.what {
        What::Note(note) => {
            let own = note.own.as_ref().map(|own| own.character.clone());
            own.or_else(|| note.author.clone())
        }
        What::Threat(threat) => threat.note.own.as_ref().map(|own| own.character.clone()),
        What::Eve(message) => message.owner().map(String::from),
        _ => None,
    }
}

/// The kinds of ship a message says of a scan it links to: the rest is
/// counted.
pub const SCANNED: usize = 3;

impl Message {
    /// Tells it from the others.
    pub fn key(&self) -> usize {
        // Neither has as many as an address has bits.
        const KILL: usize = 1 << (usize::BITS - 1);
        const EVENT: usize = 1 << (usize::BITS - 2);
        match &self.what {
            Words::Heard(heard) => heard.id as usize,
            Words::Kill(kill) => KILL | kill.id as usize,
            Words::Event(entry) => EVENT | entry.id as usize,
        }
    }

    pub fn is_same(&self, other: &Message) -> bool {
        let same = match (&self.what, &other.what) {
            (Words::Heard(a), Words::Heard(b)) => Rc::ptr_eq(a, b),
            (Words::Kill(a), Words::Kill(b)) => Rc::ptr_eq(a, b),
            (Words::Event(a), Words::Event(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        same && self.alerts == other.alerts
    }

    pub fn systems(&self) -> Vec<usize> {
        match &self.what {
            Words::Heard(heard) => about(heard),
            Words::Kill(kill) => vec![kill.system],
            Words::Event(entry) => entry.system.into_iter().collect(),
        }
    }

    /// The entry it is, for what's new.
    pub fn entry(&self) -> Option<u64> {
        match &self.what {
            Words::Event(entry) => Some(entry.id),
            _ => None,
        }
    }

    /// Whether who saw it knows what an entry says: it's that, or the last
    /// that was told of what goes on in a system.
    pub fn tells(&self, entry: &Entry) -> bool {
        match &self.what {
            Words::Event(own) => own.id == entry.id,
            _ => {
                let here = || entry.system.is_some_and(|s| self.systems().contains(&s));
                matches!(entry.what, What::Intel(_)) && self.time >= entry.time && here()
            }
        }
    }

    /// The pilots and ships it names, for their pictures.
    pub fn named(&self) -> Vec<Picture> {
        match &self.what {
            Words::Heard(heard) => {
                let kinds = heard.report.tokens.iter().filter_map(|t| t.kind.as_ref());
                let named = kinds.flat_map(|kind| match kind {
                    Word::Pilot(id) => vec![Picture::Pilot(*id)],
                    Word::Ship { ship, .. } => vec![Picture::Item(*ship)],
                    Word::DScan {
                        scan: Some(scan), ..
                    } => {
                        let ships = scan.ships.iter().take(SCANNED);
                        ships.map(|(ship, _)| Picture::Item(*ship)).collect()
                    }
                    _ => Vec::new(),
                });
                named.collect()
            }
            Words::Kill(kill) => {
                let ship = ship_name(kill.lost).map(|_| Picture::Item(kill.lost));
                let victim = kill.victim.iter().map(|v| Picture::Pilot(v.id));
                ship.into_iter().chain(victim).collect()
            }
            Words::Event(_) => Vec::new(),
        }
    }

    /// Whether it has `term` (lowercase), as written or in what it means: a
    /// shortened system's name, a ship's, "clr", or who its pilots fly for.
    fn has(&self, asked: &Asked) -> bool {
        let term = asked.term;
        if term.is_empty() || self.systems().iter().any(|s| asked.is_called(*s)) {
            return true;
        }
        let has = |text: &str| text.to_lowercase().contains(term);
        match &self.what {
            Words::Heard(heard) => {
                let report = &heard.report;
                let text: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
                has(&text.join(" "))
                    || has(&report.author)
                    || report.tokens.iter().any(|t| match &t.kind {
                        Some(Word::Gate { to, .. }) => has(&eve_data::universe().systems[*to].name),
                        Some(Word::Ship { ship, .. }) => ship_name(*ship).is_some_and(has),
                        Some(Word::DScan {
                            scan: Some(scan), ..
                        }) => (scan.ships.iter()).any(|(s, _)| ship_name(*s).is_some_and(has)),
                        Some(Word::Pilot(id)) => asked.flying.has(*id),
                        Some(Word::Keyword(Keyword::Clear)) => has(CLEAR),
                        _ => false,
                    })
            }
            Words::Kill(kill) => {
                let victim = kill.victim.as_ref();
                let kill = Found::Kill {
                    id: kill.id,
                    lost: kill.lost,
                    victim: victim.map(|v| (v.id, v.name.clone())),
                };
                crowds::matches(&Dated::new(0, kill), term, asked.flying)
            }
            Words::Event(entry) => says(entry, term, asked),
        }
    }
}

/// The pilots a message names.
pub fn pilots(heard: &Heard) -> impl Iterator<Item = u64> + '_ {
    heard.report.tokens.iter().filter_map(|t| match t.kind {
        Some(Word::Pilot(id)) => Some(id),
        _ => None,
    })
}

/// All that came in, a line each, the oldest first, or `only` what's about a
/// system, however far it is.
pub fn messages(told: &Told, only: Option<usize>, asked: &Asked) -> Listed<Message> {
    let alerts = |systems: &[usize], time| {
        let all = systems.iter().flat_map(|s| (told.alerts_for)(*s, time));
        all.collect::<Vec<_>>()
    };
    // What an alert found in an intel channel, without a system: the channel
    // has the message itself.
    let found_in = |heard: &Heard| {
        let report = &heard.report;
        told.entries.iter().find(|e| match &e.what {
            What::Note(note) => {
                let is = |a: &str, b: &Option<String>| Some(a) == b.as_deref();
                note.time == report.time
                    && is(&report.author, &note.author)
                    && is(&report.channel, &note.channel)
            }
            _ => false,
        })
    };
    let mut repeated: Vec<u64> = Vec::new();
    let mut all: Vec<Message> = Vec::new();
    for heard in told.heard {
        let mut alerts = alerts(&about(heard), heard.report.time);
        if let Some(note) = found_in(heard) {
            repeated.push(note.id);
            alerts.extend(note.alerts.iter().cloned());
        }
        all.push(Message {
            from: Source::channel(&heard.report.channel),
            time: heard.report.time,
            alerts,
            what: Words::Heard(heard.clone()),
        });
    }
    all.extend(told.kills.iter().map(|kill| Message {
        from: Source::ZKILLBOARD,
        time: kill.time,
        alerts: alerts(&[kill.system], kill.time),
        what: Words::Kill(kill.clone()),
    }));
    let events = told.entries.iter().filter(|e| {
        let is_event = !matches!(e.what, What::Intel(_));
        is_event && !asked.is_over(e) && !repeated.contains(&e.id)
    });
    all.extend(events.map(|entry| Message {
        from: entry.sources().remove(0),
        time: entry.time,
        alerts: entry.alerts.clone(),
        what: Words::Event(entry.clone()),
    }));
    // From several files, and kills come late.
    all.sort_by_key(|m| m.time);

    let mut listed = Listed::new();
    for message in all {
        let systems = message.systems();
        match only {
            Some(only) if !systems.contains(&only) => continue,
            Some(_) => {}
            None => {
                if !asked.is_near(&systems, !message.alerts.is_empty()) {
                    listed.farther += 1;
                    if !asked.term.is_empty() && message.has(asked) {
                        listed.found_farther += 1;
                    }
                    continue;
                }
            }
        }
        listed.count(std::slice::from_ref(&message.from));
        match asked.shows(&message.from) && message.has(asked) {
            true => listed.rows.push(message),
            false => listed.filtered += 1,
        }
    }
    listed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IntelKind;
    use crate::eve_data::{types, universe};
    use crate::intel::source::Mention;
    use crate::intel::state::{Hole, Report};
    use crate::intel::wormholes::Wormholes;
    use crate::notifications::{Notification, Origin};

    const NOW: i64 = 100_000;

    fn channel() -> Source {
        Source::channel("test.intel")
    }

    fn at(name: &str) -> usize {
        universe().find(name).unwrap()
    }

    fn pilot(id: u64, said: &[(Source, i64)]) -> Dated {
        let name = format!("Pilot {id}");
        let mut dated = Dated::new(
            said.iter().map(|s| s.1).max().unwrap(),
            Found::Pilot {
                id,
                name,
                ship: None,
            },
        );
        let mentions = said.iter().cloned();
        dated.mentions = mentions.map(|(by, time)| Mention { by, time }).collect();
        dated
    }

    fn heard(time: i64, author: &str, text: &str) -> Rc<Heard> {
        let report = Report::new(time, "test.intel".into(), author.into(), Vec::new());
        let system = at(text);
        Rc::new(Heard::new(report.clone(), report.sense, Some(system)))
    }

    fn event(id: u64, time: i64, system: Option<usize>, origin: Origin) -> Rc<Entry> {
        Rc::new(Entry {
            id,
            time,
            began: time,
            system,
            alerts: Vec::new(),
            alerted: None,
            what: What::Note(Box::new(Notification::new(time, origin, "Something"))),
        })
    }

    #[derive(Default)]
    struct All {
        known: Known,
        flown: Flown,
        entries: Vec<Rc<Entry>>,
        heard: Vec<Rc<Heard>>,
        window: IntelWindow,
        term: String,
        flying: Flying,
        jumps: HashMap<usize, u32>,
        wormholes: Vec<(usize, Wormhole)>,
        alerted: Option<usize>,
    }

    impl All {
        fn with<R>(&self, list: impl FnOnce(&Told, &Asked) -> R) -> R {
            let asked = self.alerted;
            let alerts_for = |system, _| match asked == Some(system) {
                true => vec!["Somebody near".to_string()],
                false => Vec::new(),
            };
            let told = Told {
                known: &self.known,
                flown: &self.flown,
                entries: &self.entries,
                heard: &self.heard,
                kills: &[],
                wormholes: &self.wormholes,
                alerts_for: &alerts_for,
            };
            let range = Range::of(
                self.window.near,
                self.window.jumps,
                &crate::config::Config::build_default(1920, 1080),
                &[],
            );
            let asked = Asked {
                window: &self.window,
                term: &self.term,
                flying: &self.flying,
                jumps: &self.jumps,
                range: &range,
                who: &Standings::default(),
                now: NOW,
                expires: 600,
            };
            list(&told, &asked)
        }

        fn systems(&self) -> Listed<System> {
            self.with(systems)
        }

        fn messages(&self, only: Option<usize>) -> Listed<Message> {
            self.with(|told, asked| messages(told, only, asked))
        }
    }

    fn everywhere() -> All {
        let mut all = All::default();
        all.window.near = Near::Everywhere;
        all
    }

    /// What each line of the first row is from, and how many it names.
    fn lines(listed: &Listed<System>) -> Vec<(Source, usize)> {
        let Says::Now(parts) = &listed.rows[0].says else {
            panic!("it's quiet");
        };
        let lines = parts.iter().map(|p| (p.from.clone(), p.named().len()));
        lines.collect()
    }

    #[test]
    fn each_is_on_the_line_of_who_last_said_it() {
        let mut all = everywhere();
        let said = [
            pilot(1, &[(channel(), NOW - 60), (Source::ZKILLBOARD, NOW - 10)]),
            pilot(2, &[(channel(), NOW - 60)]),
        ];
        all.known.insert(at("HED-GP"), said.to_vec());
        all.heard.push(heard(NOW - 60, "Ana Prime", "HED-GP"));
        let listed = all.systems();
        let both = vec![(Source::ZKILLBOARD, 1), (channel(), 1)];
        assert_eq!(lines(&listed), both);
        let Says::Now(parts) = &listed.rows[0].says else {
            unreachable!()
        };
        assert_eq!(parts[1].by.as_deref(), Some("Ana Prime"));

        // Without zKillboard, the channel's line has what it said as well.
        let kills = Source::ZKILLBOARD;
        kills.show(&mut all.window, false);
        let listed = all.systems();
        assert_eq!(lines(&listed), vec![(channel(), 2)]);
        assert_eq!(listed.rows[0].time, NOW - 60);
        assert_eq!(listed.counts[&Source::ZKILLBOARD], 1, "still counted");

        // Without either, it's filtered.
        channel().show(&mut all.window, false);
        let listed = all.systems();
        assert_eq!((listed.rows.len(), listed.filtered), (0, 1));
    }

    #[test]
    fn what_is_far_is_counted_unless_an_alert_asked_for_it() {
        let mut all = All::default();
        let system = at("HED-GP");
        all.known
            .insert(system, vec![pilot(1, &[(channel(), NOW)])]);
        let listed = all.systems();
        assert_eq!((listed.rows.len(), listed.farther), (0, 1));
        all.jumps.insert(system, 2);
        assert_eq!(all.systems().rows[0].jumps, Some(2));

        all.jumps.clear();
        all.heard.push(heard(NOW, "Ana Prime", "HED-GP"));
        assert_eq!(all.messages(None).farther, 1);
        // A search says when it's only too far away.
        for (term, found) in [("", 0), ("hed-gp", 1), ("ana", 1), ("jita", 0)] {
            all.term = term.into();
            assert_eq!(all.messages(None).found_farther, found, "{term}");
        }
        all.term = "hed-gp".into();
        assert_eq!(all.systems().found_farther, 1);
        all.term.clear();
        // What's about one system is, however far.
        assert_eq!(all.messages(Some(system)).rows.len(), 1);
        assert_eq!(all.messages(Some(at("Jita"))).rows.len(), 0);
        all.alerted = Some(system);
        assert_eq!(all.messages(None).rows.len(), 1);
    }

    #[test]
    fn what_happened_is_going_on_then_earlier_then_gone() {
        let mut all = everywhere();
        let system = Some(at("HED-GP"));
        for (ago, there, now) in [(60, true, true), (601, true, false), (3600, false, false)] {
            all.entries = vec![event(1, NOW - ago, system, Origin::Game)];
            let listed = all.systems();
            assert_eq!(listed.rows.len(), usize::from(there), "{ago}");
            assert_eq!(listed.rows.iter().any(System::is_now), now, "{ago}");
        }
    }

    #[test]
    fn a_wormhole_is_listed_after_what_goes_on() {
        let hole = |by: &str| {
            let mut all = Wormholes::default();
            let said = Mention::new(Source::channel(by), NOW - 9000);
            all.said(0, Hole::Open, &said);
            all.at(0, 0).unwrap().clone()
        };
        let mut all = everywhere();
        let [hed, jita, amarr] = ["HED-GP", "Jita", "Amarr"].map(at);
        all.known
            .insert(jita, vec![pilot(1, &[(channel(), NOW - 30)])]);
        all.entries = vec![event(1, NOW - 700, Some(amarr), Origin::Game)];
        all.wormholes = vec![(hed, hole("test.intel")), (jita, hole("other.intel"))];
        let rows = all.systems().rows;
        let systems: Vec<usize> = rows.iter().map(|r| r.system).collect();
        assert_eq!(systems, [jita, hed, amarr]);
        let other = Source::channel("other.intel");
        assert_eq!(rows[0].wormhole, Some((NOW - 9000, vec![other])));
        assert_eq!(rows[1].says, Says::Wormhole(vec![channel()]));
        // It isn't said twice.
        let mut there = pilot(1, &[(channel(), NOW - 30)]);
        there.found = Found::Wormhole;
        all.known.insert(jita, vec![there]);
        assert_eq!(all.systems().rows[0].wormhole, None);
        // It's in place of what was there before.
        all.wormholes[1].0 = amarr;
        assert_eq!(all.systems().rows.len(), 3);
        all.term = "worm".into();
        assert_eq!(all.systems().rows.len(), 3);
        all.window.left_out_channels = vec!["test.intel".into()];
        let left: Vec<usize> = all.systems().rows.iter().map(|r| r.system).collect();
        assert_eq!(left, [amarr], "that one is from the other channel");
        // An alert asked for what was there before: it still does.
        let mut all = All {
            wormholes: vec![(amarr, hole("test.intel"))],
            ..everywhere()
        };
        let mut before = (*event(1, NOW - 700, Some(amarr), Origin::Game)).clone();
        before.alerts = vec!["Somebody near".into()];
        all.entries = vec![Rc::new(before)];
        all.window.near = Near::Alerts;
        let rows = all.systems().rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].says, Says::Wormhole(vec![channel()]));
        assert!(!rows[0].alerts.is_empty());
    }

    #[test]
    fn what_goes_on_is_first() {
        let mut all = everywhere();
        all.jumps = [(at("HED-GP"), 1), (at("Jita"), 9)].into();
        for (name, ago) in [("HED-GP", 90), ("Jita", 30)] {
            let said = pilot(1, &[(channel(), NOW - ago)]);
            all.known.insert(at(name), vec![said]);
        }
        let over = event(1, NOW - 700, Some(at("Amarr")), Origin::Game);
        all.entries.push(over);
        let order = |all: &All| {
            let rows = all.systems().rows;
            rows.iter().map(|r| r.system).collect::<Vec<_>>()
        };
        assert_eq!(order(&all), [at("Jita"), at("HED-GP"), at("Amarr")]);
        all.window.nearest_first = true;
        assert_eq!(order(&all), [at("HED-GP"), at("Jita"), at("Amarr")]);
    }

    #[test]
    fn what_has_no_system_is_in_messages() {
        let mut all = All::default();
        all.entries.push(event(1, NOW, None, Origin::Game));
        assert!(all.systems().rows.is_empty());
        assert_eq!(all.messages(None).rows.len(), 1);
        // But not what's asked of alerts alone.
        all.window.near = Near::Alerts;
        assert_eq!(all.messages(None).rows.len(), 0);
    }

    #[test]
    fn what_an_alert_found_in_a_channel_is_listed_once() {
        let mut all = everywhere();
        all.heard.push(heard(NOW, "Ana Prime", "HED-GP"));
        let mut note = Notification::new(NOW, Origin::Chat, "Something");
        note.author = Some("Ana Prime".into());
        note.channel = Some("test.intel".into());
        let mut found = event(1, NOW, None, Origin::Chat);
        let entry = Rc::make_mut(&mut found);
        entry.alerts = vec!["A word is said".into()];
        entry.what = What::Note(Box::new(note));
        all.entries.push(found);
        let rows = all.messages(None).rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].alerts, ["A word is said"]);
        assert!(matches!(rows[0].what, Words::Heard(_)));
    }

    #[test]
    fn a_search_finds_systems_and_who_is_there() {
        let mut all = everywhere();
        all.known
            .insert(at("HED-GP"), vec![pilot(1, &[(channel(), NOW)])]);
        for (term, found) in [("hed", 1), ("catch", 1), ("pilot 1", 1), ("jita", 0)] {
            all.term = term.into();
            let listed = all.systems();
            assert_eq!(listed.rows.len(), found, "{term}");
            assert_eq!(listed.filtered, 1 - found, "{term}");
        }
        // Who flies for a "Jita Group", say.
        all.flying = Flying::of([1]);
        assert_eq!(all.systems().rows.len(), 1);
    }

    #[test]
    fn news_is_what_the_window_lists() {
        let mut all = everywhere();
        let near = at("HED-GP");
        let lists = |all: &All, entry: &Entry| all.with(|_, asked| asked.lists(entry));
        let mut entry = (*event(1, NOW - 60, Some(near), Origin::Local)).clone();
        assert!(lists(&all, &entry));
        let threats = Source::Kind(IntelKind::Threats);
        threats.show(&mut all.window, false);
        assert!(!lists(&all, &entry));
        threats.show(&mut all.window, true);
        (all.window.near, all.window.jumps) = (Near::Jumps, 3);
        all.jumps.insert(near, 4);
        assert!(!lists(&all, &entry), "it's too far");
        entry.alerted = Some(NOW - 60);
        assert!(lists(&all, &entry), "an alert asked for it");
        entry.system = None;
        assert!(lists(&all, &entry));
        entry.alerted = None;
        entry.time = NOW - 3600;
        assert!(!lists(&all, &entry), "it's over");
    }

    #[test]
    fn who_read_the_last_message_knows_what_goes_on() {
        let mut entry = (*event(1, NOW - 60, Some(at("HED-GP")), Origin::Local)).clone();
        let message = |time| Message {
            from: channel(),
            time,
            alerts: Vec::new(),
            what: Words::Heard(heard(time, "Ana Prime", "HED-GP")),
        };
        assert!(!message(NOW - 60).tells(&entry), "it's from elsewhere");
        entry.what = What::Intel(Default::default());
        assert!(message(NOW - 60).tells(&entry));
        assert!(!message(NOW - 90).tells(&entry), "more was said since");
        entry.system = Some(at("Jita"));
        assert!(!message(NOW - 60).tells(&entry));
    }

    #[test]
    fn a_ship_remembered_is_in_systems_and_not_in_messages() {
        use crate::intel::popup::Flies;
        use crate::intel::state::Flew;
        let mut all = everywhere();
        all.known
            .insert(at("HED-GP"), vec![pilot(1, &[(channel(), NOW - 60)])]);
        all.heard.push(heard(NOW - 60, "Ana Prime", "HED-GP"));
        let messages = format!("{:?}", all.messages(None).rows);
        let endurance = types().ship("Endurance").unwrap().id;
        let flew = Flew {
            ship: endurance,
            time: NOW - 600,
            system: Some(at("SV5-8N")),
        };
        all.flown.insert(1, flew);
        let listed = all.systems();
        let Says::Now(parts) = &listed.rows[0].says else {
            panic!("it's quiet");
        };
        let Line::Groups(groups) = &parts[0].what else {
            panic!("{parts:?}");
        };
        let crowds::What::There(there) = &groups[0].what else {
            panic!("{groups:?}");
        };
        let hint = Flies {
            ship: endurance,
            last_seen: Some((NOW - 600, Some(at("SV5-8N")))),
        };
        assert_eq!(there.pilots[0].2, Some(hint));
        assert!(there.ships.is_empty(), "not counted");
        // What was said, as it was said.
        assert_eq!(format!("{:?}", all.messages(None).rows), messages);
    }

    /// Whatever happens: a line that was listed is there until it's an hour
    /// old, while its system is in the range.
    #[test]
    fn no_line_goes_before_its_hour_is_over() {
        use crate::config::Config;
        use crate::feed::{History, Message as Said};
        use crate::intel::kills::Pilot;
        use crate::intel::state::Sense;
        use crate::intel::website::{Sides, Watch};
        use crate::standings::Standings;

        // The same numbers each time.
        let mut seed = 7u64;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        let places = ["HED-GP", "SV5-8N", "GE-8JV", "V-3YG7", "Keberz", "Jita"].map(at);
        let mut config = Config::build_default(1920, 1080);
        config.main_character = Some("Ana Prime".into());
        config.map.regions = vec!["Catch".into()];
        let mut history = History::default();
        let (mut heard_all, mut kills) = (Vec::new(), Vec::new());
        let mut there: HashMap<usize, Vec<Found>> = HashMap::new();
        let mut positions = vec![("Ana Prime".to_string(), places[0])];
        let mut jumps = Rc::new(universe().jumps([places[0]], u32::MAX));
        let mut listed: HashMap<usize, Rc<Message>> = HashMap::new();
        let mut most = 0;
        let pilot = |id: usize| Found::Pilot {
            id: id as u64,
            name: format!("Pilot {id}"),
            ship: None,
        };
        // Two hours and more, with something every few seconds.
        let mut now = NOW;
        for step in 0..4000 {
            now += any(5) as i64;
            let system = places[any(places.len())];
            match any(40) {
                0 => {
                    let near = [Near::Map, Near::Regions, Near::Jumps, Near::Everywhere];
                    config.intel.windows[0].near = near[any(4)];
                    config.intel.windows[0].jumps = any(8) as u32;
                }
                1 => {
                    config.map.regions = match any(2) {
                        0 => vec!["Catch".into()],
                        _ => vec!["The Forge".into()],
                    }
                }
                2 => {
                    positions[0].1 = system;
                    jumps = Rc::new(universe().jumps([system], u32::MAX));
                }
                3 => {
                    let who = match any(2) {
                        0 => Standings::default(),
                        _ => crate::standings::tests::ana_and(),
                    };
                    history.know(Rc::new(who));
                }
                4 => history.restart(now - 600),
                5..=9 => {
                    let sense = Sense {
                        systems: vec![system],
                        found: (any(3) > 0).then(|| pilot(any(6))).into_iter().collect(),
                        clear: any(3) == 0,
                        ..Default::default()
                    };
                    let said = Said {
                        time: now,
                        author: "Scout".into(),
                        channel: "test.intel".into(),
                        text: "As it was said".into(),
                    };
                    history.report(said, system, &sense, now);
                    let name = &universe().systems[system].name;
                    heard_all.push(heard(now, "Scout", name));
                }
                10 => {
                    let kill = Kill {
                        id: step,
                        time: now,
                        system,
                        lost: types().ship("Loki").unwrap().id,
                        victim: None,
                        attackers: vec![Pilot::made_up(1, "Pilot 1")],
                        ships: Vec::new(),
                    };
                    history.kill(&kill, true, now);
                    kills.push(Rc::new(kill));
                }
                11 => {
                    let blind = Watch::Blind {
                        systems: vec![system],
                        since: now,
                    };
                    history.watched("Tower", &blind);
                }
                _ => {
                    let before = there.remove(&system).unwrap_or_default();
                    let mut found: Vec<Found> = Vec::new();
                    for id in 0..any(4) {
                        found.push(pilot(id + any(3) * 4));
                    }
                    there.insert(system, found.clone());
                    let watch = Watch::Local {
                        system,
                        read: now,
                        before,
                        there: found,
                        came: Vec::new(),
                        said: Sides::new(),
                    };
                    history.watched("Tower", &watch);
                    if any(4) == 0 {
                        history.asked_watch("Tower", &watch, &["Near".into()]);
                    }
                }
            }
            let range = Range::main(&config, &positions);
            history.choose(range.clone(), vec![range.clone()], &jumps, now);
            history.settle(now);
            let window = config.intel.main();
            let asked = Asked {
                window: &window,
                term: "",
                flying: &Flying::default(),
                jumps: &jumps,
                range: &range,
                who: &Standings::default(),
                now,
                expires: 600,
            };
            let told = Told {
                known: &Known::new(),
                flown: &Flown::new(),
                entries: history.kept(),
                heard: &heard_all,
                kills: &kills,
                wormholes: &[],
                alerts_for: &|_, _| Vec::new(),
            };
            let rows = messages(&told, None, &asked).rows;
            let here: HashMap<usize, Rc<Message>> =
                (rows.into_iter()).map(|m| (m.key(), Rc::new(m))).collect();
            listed.retain(|_, m| now - m.time < 3600);
            for (key, line) in &listed {
                let near = asked.is_near(&line.systems(), !line.alerts.is_empty());
                assert!(!near || here.contains_key(key), "step {step}: {line:?}");
            }
            most = most.max(here.values().filter(|m| m.entry().is_some()).count());
            listed.extend(here);
        }
        assert!(most > 500, "only {most} lines at once");
    }
}
