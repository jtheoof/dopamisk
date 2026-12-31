//! What's known of each system, from what's reported, after Rift: a new
//! report of a system replaces the last one, a pilot seen elsewhere has
//! moved, one killed is gone, and an answer is read with its question.
//!
//! All sources make one picture of a system: what one says replaces, moves
//! or clears what another said. Who said what is still there is kept with it.

use super::kills::Kill;
use super::own_local::{Here, Heres};
use super::read::{Keyword, Kind, Question, Token};
use super::source::{Mention, Source};
use super::watched::{Sight, Sights};
use crate::config::IntelKind;
use crate::eve_data::universe::Space;
use crate::standings::Standings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How long after a question another message may answer it, without
/// saying whose.
const ANSWER_WITHIN: i64 = 15;
/// The messages before one, in its channel, that it may follow on from.
pub const CONTEXT: usize = 10;
pub const CONTEXT_WITHIN: i64 = 300;
/// The most of what was replaced that's kept of a system: a busy channel
/// replaces a lot.
const EARLIER: usize = 12;
/// The last ship a pilot flew is remembered of so many pilots at most.
pub const FLOWN: usize = 500;

/// A message of an intel channel, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Unix time.
    pub time: i64,
    pub channel: String,
    pub author: String,
    pub tokens: Vec<Token>,
    /// By itself, without what was said before.
    pub sense: Sense,
}

impl Report {
    pub fn new(time: i64, channel: String, author: String, tokens: Vec<Token>) -> Self {
        Report {
            time,
            channel,
            author,
            sense: Sense::of(&tokens),
            tokens,
        }
    }

    /// Whether it's this message, whatever is known of it by now.
    pub fn is_same(&self, other: &Report) -> bool {
        let words = |r: &Report| r.tokens.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
        self.time == other.time
            && self.channel == other.channel
            && self.author == other.author
            && words(self) == words(other)
    }
}

/// Something in a system. Systems are indices in the universe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Found {
    Pilot {
        id: u64,
        name: String,
        /// What they fly, when that's known. It's also among the ships.
        ship: Option<u32>,
    },
    /// So many pilots nobody named.
    Others(u32),
    Ship {
        ship: u32,
        count: u32,
    },
    /// They're at the gate, or Ansiblex, to this system.
    Gate {
        #[serde(with = "crate::eve_data::by_id")]
        to: usize,
        ansiblex: bool,
    },
    NoVisual,
    Wormhole,
    Spike,
    Ess,
    Skyhook,
    GateCamp,
    CombatProbes,
    Bubbles,
    /// Something was lost there.
    Kill {
        /// zKillboard's, for its page.
        id: u64,
        /// Its type.
        lost: u32,
        /// Their ID and name.
        victim: Option<(u64, String)>,
    },
}

impl Found {
    /// Goes where the pilots go.
    pub fn with_pilots(&self) -> bool {
        use Found::*;
        matches!(
            self,
            Pilot { .. } | Others(_) | Ship { .. } | Gate { .. } | NoVisual
        )
    }

    /// Gone once the system is clear.
    pub fn clearable(&self) -> bool {
        self.with_pilots() || matches!(self, Found::Spike | Found::GateCamp)
    }

    pub fn is_pilot(&self) -> bool {
        matches!(self, Found::Pilot { .. })
    }

    /// What this pilot flies, if it's one and that's known.
    pub fn flown(&self) -> Option<u32> {
        match self {
            Found::Pilot { ship, .. } => *ship,
            _ => None,
        }
    }

    fn is_ship(&self) -> bool {
        matches!(self, Found::Ship { .. })
    }

    /// The same thing, maybe in another number.
    pub fn same(&self, other: &Found) -> bool {
        match (self, other) {
            (Found::Pilot { id: a, .. }, Found::Pilot { id: b, .. }) => a == b,
            (Found::Ship { ship: a, .. }, Found::Ship { ship: b, .. }) => a == b,
            (Found::Kill { id: a, .. }, Found::Kill { id: b, .. }) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }

    /// Whoever said one said the other: the same pilot, whatever they fly,
    /// or the same thing in the same number.
    fn agrees(&self, other: &Found) -> bool {
        self == other || self.is_pilot() && self.same(other)
    }
}

/// What a message means.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sense {
    pub systems: Vec<usize>,
    pub found: Vec<Found>,
    /// The names of those killed.
    pub kills: Vec<String>,
    pub questions: Vec<Question>,
    pub moved_to: Option<usize>,
    pub clear: bool,
    /// What it says of a wormhole, if that's sure enough to count for hours.
    pub wormhole: Option<Hole>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hole {
    Open,
    Closed,
}

/// Whether what's said before "clear" turns it round: "not clear", "no longer
/// clear", "isn't it clear".
fn is_turned_round(before: &[&str]) -> bool {
    /// How many words may be between: "not yet all clear".
    const NEAR: usize = 3;
    // What's before a comma or a full stop is another sentence.
    let same = |w: &&&str| !w.ends_with([',', '.', ';', '!', ':']);
    let near: Vec<String> = (before.iter().rev().take_while(same).take(NEAR))
        .map(|w| w.to_lowercase().replace(['\'', '’', '`'], ""))
        .collect();
    let nots = ["not", "isnt", "aint", "wasnt", "never", "nowhere", "hardly"];
    near.iter().any(|w| nots.contains(&w.as_str()))
        || near.windows(2).any(|two| two == ["longer", "no"])
}

impl Sense {
    pub fn of(tokens: &[Token]) -> Sense {
        let mut sense = Sense::default();
        let mut others = 0;
        let mut all = 0;
        let mut closed = false;
        let mut scanned: Vec<(u32, u32)> = Vec::new();
        let mut before: Vec<&str> = Vec::new();
        // "HED-GP clear now?" asks, also with words between.
        let asks = tokens
            .iter()
            .any(|t| t.kind.is_none() && t.text.contains('?'));
        for Token { text, kind } in tokens {
            let Some(kind) = kind else {
                before.extend(text.split_whitespace());
                continue;
            };
            let found = match kind {
                Kind::System(i) => {
                    sense.systems.push(*i);
                    continue;
                }
                Kind::Pilot(id) => Found::Pilot {
                    id: *id,
                    name: text.clone(),
                    ship: None,
                },
                Kind::Ship { ship, count } => Found::Ship {
                    ship: *ship,
                    count: *count,
                },
                Kind::Count { count, more } => {
                    *(if *more { &mut others } else { &mut all }) = *count;
                    continue;
                }
                Kind::Gate { to, ansiblex } => Found::Gate {
                    to: *to,
                    ansiblex: *ansiblex,
                },
                Kind::Movement { to } => {
                    sense.moved_to = Some(*to);
                    continue;
                }
                Kind::Question(question) => {
                    sense.questions.push(*question);
                    continue;
                }
                Kind::Kill { victim, .. } => {
                    sense.kills.push(victim.clone());
                    continue;
                }
                Kind::Url => continue,
                Kind::DScan { scan, .. } => {
                    scanned.extend(scan.iter().flat_map(|s| &s.ships));
                    continue;
                }
                Kind::Keyword(Keyword::Clear) => {
                    sense.clear |= !asks && !is_turned_round(&before);
                    continue;
                }
                Kind::Keyword(Keyword::NoVisual) => Found::NoVisual,
                Kind::Keyword(Keyword::Wormhole) => Found::Wormhole,
                Kind::Keyword(Keyword::WormholeClosed) => {
                    closed |= !asks;
                    continue;
                }
                Kind::Keyword(Keyword::Spike) => Found::Spike,
                Kind::Keyword(Keyword::Ess) => Found::Ess,
                Kind::Keyword(Keyword::Skyhook) => Found::Skyhook,
                Kind::Keyword(Keyword::GateCamp) => Found::GateCamp,
                Kind::Keyword(Keyword::CombatProbes) => Found::CombatProbes,
                Kind::Keyword(Keyword::Bubbles) => Found::Bubbles,
            };
            sense.found.push(found);
        }
        // "wh clr" may be of who came out of it.
        let sure = !asks && !sense.clear && sense.questions.is_empty() && sense.moved_to.is_none();
        sense.wormhole = match sense.found.contains(&Found::Wormhole) {
            true => sure.then_some(Hole::Open),
            false => (closed && sense.questions.is_empty()).then_some(Hole::Closed),
        };
        let named = sense.found.iter().filter(|f| f.is_pilot()).count() as u32;
        let others = others.max(u32::saturating_sub(all, named));
        if others > 0 {
            sense.found.push(Found::Others(others));
        }
        // "Ana (Sabre)": with words between, it may be what she ran into.
        let says = |t: &&Token| t.kind.is_some() || t.text.contains(char::is_alphanumeric);
        let said: Vec<&Token> = tokens.iter().filter(says).collect();
        let side_by_side = said.windows(2).any(|two| {
            let kinds = (&two[0].kind, &two[1].kind);
            matches!(
                kinds,
                (Some(Kind::Pilot(_)), Some(Kind::Ship { .. }))
                    | (Some(Kind::Ship { .. }), Some(Kind::Pilot(_)))
            )
        });
        if side_by_side {
            pair(&mut sense.found);
        }
        // One that's named as well, or in two scans, is there once.
        for (ship, count) in scanned {
            let there = sense.found.iter_mut().find_map(|f| match f {
                Found::Ship { ship: s, count } if *s == ship => Some(count),
                _ => None,
            });
            match there {
                Some(there) => *there = count.max(*there),
                None => sense.found.push(Found::Ship { ship, count }),
            }
        }
        sense
    }

    /// Whether it says that the system it's about is clear. Not if it names
    /// several: the word may be of any of them. Whoever shows or tells of a
    /// clear system asks this.
    pub fn clears(&self) -> bool {
        let one = self.systems.iter().all(|s| *s == self.systems[0]);
        self.clear && one && self.moved_to.is_none() && self.questions.is_empty()
    }

    /// What it says of a wormhole, and in which system, when it was about
    /// `about`: nothing if it names several of known space, as it may be in any
    /// of them, or only one that's in a wormhole itself.
    pub fn wormhole_in(&self, about: Option<usize>) -> Option<(usize, Hole)> {
        let says = self.wormhole?;
        let universe = crate::eve_data::universe();
        let known = |&s: &usize| {
            let region = universe.region(universe.systems[s].region);
            region.is_some_and(|r| r.space() == Space::Known)
        };
        let mut named = self.systems.iter().copied().filter(known);
        let at = match named.next() {
            Some(first) => named.all(|s| s == first).then_some(first)?,
            None if self.systems.is_empty() => about.filter(known)?,
            None => return None,
        };
        Some((at, says))
    }

    fn answers(&self, question: &Sense) -> bool {
        let same_systems = self.systems.is_empty()
            || question.systems.is_empty()
            || (self.systems.iter().all(|s| question.systems.contains(s))
                && question.systems.iter().all(|s| self.systems.contains(s)));
        let any = |f: fn(&Found) -> bool| self.found.iter().any(f);
        same_systems
            && question.questions.iter().any(|q| match q {
                Question::Location => any(|f| {
                    use Found::*;
                    matches!(f, Gate { .. } | Wormhole | Ess | Skyhook | NoVisual)
                }),
                Question::Ships => any(Found::is_ship),
                Question::Number => any(|f| {
                    matches!(f, Found::Others(_))
                        || matches!(f, Found::Ship { count, .. } if *count > 1)
                }),
                Question::Status => true,
            })
    }

    /// This, said after `before`: neither of the `authors` is the intel.
    fn after(&self, before: &Sense, authors: &[&str]) -> Sense {
        let is_author =
            |f: &Found| matches!(f, Found::Pilot { name, .. } if authors.contains(&name.as_str()));
        let mut merged = before.clone();
        merged
            .found
            .retain(|f| !is_author(f) && *f != Found::NoVisual);
        for found in self.found.iter().filter(|f| !is_author(f)) {
            let replaces = matches!(found, Found::Others(_) | Found::Ship { .. });
            if replaces {
                merged.found.retain(|f| !f.same(found));
            }
            match merged.found.iter_mut().find(|f| f.same(found)) {
                Some(Found::Pilot { ship, .. }) => *ship = found.flown().or(*ship),
                Some(there) if there == found => {}
                _ => merged.found.push(found.clone()),
            }
        }
        for &system in &self.systems {
            if !merged.systems.contains(&system) {
                merged.systems.push(system);
            }
        }
        for victim in &self.kills {
            if !merged.kills.contains(victim) {
                merged.kills.push(victim.clone());
            }
        }
        if before.questions.contains(&Question::Ships) {
            pair(&mut merged.found);
        }
        merged.questions = self.questions.clone();
        merged.moved_to = self.moved_to.or(before.moved_to);
        merged.clear = self.clear;
        merged.wormhole = self.wormhole;
        if self.wormhole == Some(Hole::Closed) {
            merged.found.retain(|f| *f != Found::Wormhole);
        }
        merged
    }
}

/// With one pilot named, one ship and nobody else, it's theirs.
fn pair(found: &mut [Found]) {
    let mut pilots = found.iter().filter(|f| f.is_pilot());
    let one_pilot = pilots.next().is_some() && pilots.next().is_none();
    let mut ships = found.iter().filter_map(|f| match f {
        Found::Ship { ship, count } => Some((*ship, *count)),
        _ => None,
    });
    let Some((theirs, 0..=1)) = ships.next() else {
        return;
    };
    let others = found.iter().any(|f| matches!(f, Found::Others(_)));
    if !one_pilot || ships.next().is_some() || others {
        return;
    }
    for found in found {
        if let Found::Pilot { ship, .. } = found {
            *ship = Some(theirs);
        }
    }
}

/// Something in a system, and when that was said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dated {
    pub time: i64,
    pub found: Found,
    /// When the system was said to be clear of it.
    pub cleared: Option<i64>,
    /// Who said that.
    pub cleared_by: Option<Source>,
    /// Each source that said it's there, and when it last did: none when
    /// that's told elsewhere, as for a notification.
    pub mentions: Vec<Mention>,
}

impl Dated {
    pub fn new(time: i64, found: Found) -> Self {
        Dated {
            time,
            found,
            cleared: None,
            cleared_by: None,
            mentions: Vec::new(),
        }
    }
}

/// What's known of each system, by its index in the universe.
pub type Known = BTreeMap<usize, Vec<Dated>>;

/// What a newer report replaced, as it was before.
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    pub dated: Dated,
    /// When it was replaced, and who said what replaced it.
    pub time: i64,
    pub by: Source,
}

/// What was replaced in each system, apart from what's known: nothing
/// that counts what's there now sees it.
pub type Earlier = BTreeMap<usize, Vec<Replaced>>;

/// What was last said of the systems and the pilots, also when nothing is
/// known of it any more: it tells what an old read of Local still says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    /// When each system was last said to be clear.
    clear: HashMap<usize, i64>,
    /// When each pilot was last seen, and where.
    seen: HashMap<u64, (i64, usize)>,
    /// When each was lost, by their name in lower case.
    lost: HashMap<String, i64>,
}

impl Said {
    fn clear(&mut self, system: usize, time: i64) {
        let last = self.clear.entry(system).or_insert(time);
        *last = time.max(*last);
    }

    fn seen<'a>(&mut self, found: impl Iterator<Item = &'a Found>, system: usize, time: i64) {
        for found in found {
            if let Found::Pilot { id, .. } = found {
                let last = self.seen.entry(*id).or_insert((time, system));
                *last = (time, system).max(*last);
            }
        }
    }

    fn lost(&mut self, name: &str, time: i64) {
        let last = self.lost.entry(name.to_lowercase()).or_insert(time);
        *last = time.max(*last);
    }

    fn forget(&mut self, since: i64) {
        self.clear.retain(|_, time| *time >= since);
        self.seen.retain(|_, (time, _)| *time >= since);
        self.lost.retain(|_, time| *time >= since);
    }

    /// Whether a pilot who was read in `system` at `time` may still be there:
    /// nobody saw them elsewhere since, nor lost.
    fn may_be_in(&self, system: usize, pilot: &Found, time: i64) -> bool {
        let Found::Pilot { id, name, .. } = pilot else {
            return true;
        };
        let left = (self.seen.get(id)).is_some_and(|&(at, seen)| at > time && seen != system);
        let lost = self.lost.get(&name.to_lowercase());
        !left && lost.is_none_or(|&at| at <= time)
    }
}

/// The last ship a pilot was seen in, where and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flew {
    pub ship: u32,
    /// Unix time.
    pub time: i64,
    /// None when the report didn't say where, nor was it worked out.
    pub system: Option<usize>,
}

/// The last ship each pilot was seen in, by their ID: apart from what's
/// known, as only a hint of what they fly now. It outlives what's known of
/// the systems: a clear, a newer report, its expiry.
pub type Flown = HashMap<u64, Flew>;

/// Add what was seen in a system to what's `known` of it; with `replace`,
/// whoever was said to be there before isn't any more, unless they're in
/// `found` too: then who said it before still did. Returns who isn't.
pub fn merge(known: &mut Vec<Dated>, said: &Mention, replace: bool, found: &[Found]) -> Vec<Dated> {
    let who = |f: &Found| f.is_pilot() || f.is_ship() || matches!(f, Found::Others(_));
    let replaced: Vec<Dated> = match replace && found.iter().any(who) {
        true => (known.extract_if(.., |d| d.found.with_pilots())).collect(),
        false => Vec::new(),
    };
    for found in found {
        let mut found = found.clone();
        let last = known.iter().position(|d| d.found.same(&found));
        let last = last.map(|i| known.remove(i));
        // What was said before a clear doesn't count any more.
        let before = (last.as_ref())
            .or_else(|| replaced.iter().find(|d| d.found.same(&found)))
            .filter(|d| d.cleared.is_none() && d.found.agrees(&found));
        let mut mentions = before.map_or(Vec::new(), |d| d.mentions.clone());
        said.add_to(&mut mentions);
        // They're still in what they flew, if nobody says otherwise.
        if let (Found::Pilot { ship, .. }, Some(last)) = (&mut found, last) {
            *ship = ship.or(last.found.flown());
        }
        known.push(Dated {
            mentions,
            ..Dated::new(said.time, found)
        });
    }
    let said_again = |d: &Dated| found.iter().any(|f| f.same(&d.found));
    replaced.into_iter().filter(|d| !said_again(d)).collect()
}

/// Take one ship of this type away from what's `known` of a system.
fn take_ship(known: &mut Vec<Dated>, ship: u32) -> Option<Dated> {
    let is = |f: &Found| matches!(f, Found::Ship { ship: s, .. } if *s == ship);
    let i = known.iter().position(|d| is(&d.found))?;
    let mut one = known[i].clone();
    match (&mut known[i].found, &mut one.found) {
        (Found::Ship { count: left, .. }, Found::Ship { count, .. }) if *left > 1 => {
            *left -= 1;
            *count = 1;
        }
        _ => _ = known.remove(i),
    }
    Some(one)
}

#[derive(Debug)]
pub struct State {
    known: Known,
    earlier: Earlier,
    said: Said,
    flown: Flown,
    /// How long the last ship a pilot flew is remembered, in seconds: not
    /// at all with 0.
    flown_for: i64,
    /// The time of the last report or kill taken in.
    latest: i64,
}

impl Default for State {
    fn default() -> Self {
        State {
            known: Known::new(),
            earlier: Earlier::new(),
            said: Said::default(),
            flown: Flown::new(),
            flown_for: crate::config::SHIPS_SECS.into(),
            latest: 0,
        }
    }
}

impl State {
    /// Take in a report. `before` are the reports already taken in, the
    /// oldest first. Returns what it means, what was asked before it
    /// included, and the system it's about.
    pub fn report(&mut self, report: &Report, before: &[Report]) -> (Sense, Option<usize>) {
        self.latest = self.latest.max(report.time);
        let context = context(report, before);
        let sense = in_context(report, &context);
        let system = sense.systems.first().copied();
        let about = system.or_else(|| last_seen(&sense, &context));
        let about = about.or_else(|| self.where_known(&sense));
        let about = about.or_else(|| wormhole_spoken_of(&sense, &context));
        if let (Some(at), true) = (about, sense.questions.is_empty()) {
            let said = Mention::new(Source::channel(&report.channel), report.time);
            self.update(&said, at, system.is_some(), &sense);
        } else if sense.questions.is_empty() {
            // Nowhere to put it, but what each pilot flies is still known.
            for found in &sense.found {
                if let (Found::Pilot { id, .. }, Some(ship)) = (found, found.flown()) {
                    remember(&mut self.flown, *id, ship, report.time, None);
                }
            }
        }
        for name in &sense.kills {
            self.said.lost(name, report.time);
        }
        for dated in self.known.values_mut() {
            dated.retain(
                |d| !matches!(&d.found, Found::Pilot { name, .. } if sense.kills.contains(name)),
            );
        }
        self.tidy();
        (sense, about)
    }

    /// The scan linked in a report was read, after it was taken in:
    /// `reports[i]` has it now. `at` is the system it was about then. Returns what it means
    /// now, that system, and whether its ships are there: not if something
    /// newer was said since.
    pub fn scanned(
        &mut self,
        reports: &[Report],
        i: usize,
        at: Option<usize>,
    ) -> (Sense, Option<usize>, bool) {
        let (report, after) = (&reports[i], &reports[i + 1..]);
        let context = context(report, &reports[..i]);
        let sense = in_context(report, &context);
        let system = sense.systems.first().copied();
        let about = system.or_else(|| last_seen(&sense, &context)).or(at);
        let Some(there) = sense.moved_to.or(about) else {
            return (sense, about, false);
        };
        let who = |f: &Found| f.is_pilot() || f.is_ship() || matches!(f, Found::Others(_));
        let since = |d: &Dated| {
            d.cleared.is_some_and(|cleared| cleared > report.time)
                || d.time > report.time && who(&d.found)
        };
        let known = || self.known.get(&there).into_iter().flatten();
        // A clear leaves nothing known where nothing was.
        let newer = |r: &Report| {
            let says = r.sense.clear || r.sense.found.iter().any(who);
            r.sense.systems.contains(&there) && r.sense.questions.is_empty() && says
        };
        let is_over = sense.clear
            || !sense.questions.is_empty()
            || known().any(since)
            || after.iter().any(newer);
        if is_over || !sense.found.iter().any(Found::is_ship) {
            return (sense, about, false);
        }
        // Whoever left or was killed since isn't there again.
        let is_there = |f: &Found| {
            let same = |d: &&Dated| d.found.same(f);
            let mut seen = self.known.values().flatten().filter(same);
            !seen.any(|d| d.time > report.time) && (at.is_none() || known().any(|d| same(&d)))
        };
        let found = sense.found.iter().filter(|f| match f {
            Found::Pilot { .. } => is_there(f),
            f => sense.moved_to.is_none() || f.with_pilots(),
        });
        let found: Vec<Found> = found.cloned().collect();
        let said = Mention::new(Source::channel(&report.channel), report.time);
        let named = system.is_some() || sense.moved_to.is_some();
        self.add(&said, there, named, &found);
        self.leave_others(there, &found, &said.by, None);
        self.tidy();
        (sense, about, true)
    }

    /// Take in a kill: the attackers are there, and who was lost isn't
    /// any more. It's a minute or two old when it's known, so what was
    /// said since then counts more.
    pub fn kill(&mut self, kill: &Kill) {
        let Kill { time, system, .. } = *kill;
        self.latest = self.latest.max(time);
        if let Some(victim) = &kill.victim {
            self.said.lost(&victim.name, time);
            // What they lost, they don't fly any more.
            let lost = |f: &Flew| f.ship == kill.lost && f.time <= time;
            if self.flown.get(&victim.id).is_some_and(lost) {
                self.flown.remove(&victim.id);
            }
            let killed = |d: &Dated| {
                d.time <= time && matches!(d.found, Found::Pilot { id, .. } if id == victim.id)
            };
            for known in self.known.values_mut() {
                known.retain(|d| !killed(d));
            }
        }
        // Whatever's said of the system since, that's what they flew.
        for pilot in &kill.attackers {
            if let Some(ship) = pilot.ship {
                remember(&mut self.flown, pilot.id, ship, time, Some(system));
            }
        }
        let attackers = kill.attackers.iter().map(|p| Found::Pilot {
            id: p.id,
            name: p.name.clone(),
            ship: p.ship,
        });
        let attackers: Vec<Found> = attackers.collect();
        self.said.seen(attackers.iter(), system, time);
        let attackers = attackers.into_iter();
        let seen_since = |f: &Found| {
            let mut all = self.known.values().flatten();
            all.any(|d| d.time > time && d.found.same(f))
        };
        let (since, mut found): (Vec<Found>, Vec<Found>) = attackers.partition(seen_since);
        let said = Mention::new(Source::ZKILLBOARD, time);
        let here = || self.known.get(&system).into_iter().flatten();
        let changed = here().any(|d| {
            d.cleared.is_some_and(|cleared| cleared > time)
                || (d.time > time && (d.found.is_pilot() || d.found.is_ship()))
        });
        let cleared = here().any(|d| d.cleared.is_some_and(|cleared| cleared > time));
        if changed {
            found.clear();
        } else if !found.is_empty() {
            let ships = (kill.ships.iter()).map(|&(ship, count)| Found::Ship { ship, count });
            found.extend(ships);
        }
        let pilots = found.clone();
        found.push(Found::Kill {
            id: kill.id,
            lost: kill.lost,
            victim: kill.victim.as_ref().map(|p| (p.id, p.name.clone())),
        });
        // Named there since: they're on the kill all the same.
        if !cleared {
            let there = self.known.entry(system).or_default().iter_mut();
            for dated in there.filter(|d| since.iter().any(|f| f.agrees(&d.found))) {
                said.add_to(&mut dated.mentions);
            }
        }
        self.add(&said, system, false, &found);
        self.leave_others(system, &pilots, &said.by, None);
        self.tidy();
    }

    /// The one system where all the pilots `sense` names are now, as any
    /// source has it; None if one isn't known there, or nobody's named.
    fn where_known(&self, sense: &Sense) -> Option<usize> {
        let pilots: Vec<&Found> = sense.found.iter().filter(|f| f.is_pilot()).collect();
        let mut found = None;
        for pilot in pilots {
            let now = |d: &Dated| d.cleared.is_none() && d.found.same(pilot);
            let mut at = self.known.iter().filter(|(_, k)| k.iter().any(now));
            match (at.next(), at.next(), found) {
                (Some((&system, _)), None, None) => found = Some(system),
                (Some((&system, _)), None, Some(before)) if system == before => {}
                _ => return None,
            }
        }
        found
    }

    fn update(&mut self, said: &Mention, at: usize, named: bool, sense: &Sense) {
        if let Some(to) = sense.moved_to {
            let moved: Vec<Found> =
                (sense.found.iter().filter(|f| f.with_pilots()).cloned()).collect();
            if let Some(known) = self.known.get_mut(&at) {
                let moved = |f: &Found| moved.iter().any(|m| m == f || f.is_pilot() && m.same(f));
                known.retain(|d| !moved(&d.found));
            }
            self.add(said, to, true, &moved);
            self.leave_others(to, &moved, &said.by, None);
            return;
        }
        let mut found = sense.found.clone();
        if let Some((at, Hole::Closed)) = sense.wormhole_in(Some(at)) {
            if let Some(known) = self.known.get_mut(&at) {
                known.retain(|d| d.found != Found::Wormhole);
            }
        }
        if sense.clears() {
            self.said.clear(at, said.time);
            for dated in self.known.entry(at).or_default() {
                if dated.found.clearable() && dated.cleared.is_none() {
                    dated.cleared = Some(said.time);
                    dated.cleared_by = Some(said.by.clone());
                }
            }
            found.retain(|f| !f.clearable());
        }
        self.add(said, at, named, &found);
        self.leave_others(at, &found, &said.by, None);
    }

    fn add(&mut self, said: &Mention, at: usize, replace: bool, found: &[Found]) {
        self.said.seen(found.iter(), at, said.time);
        let known = self.known.entry(at).or_default();
        let gone = merge(known, said, replace, found);
        let now = |d: &&Dated| d.time == said.time && found.iter().any(|f| f.same(&d.found));
        for dated in known.iter().filter(now) {
            if let Found::Pilot {
                id,
                ship: Some(ship),
                ..
            } = dated.found
            {
                remember(&mut self.flown, id, ship, said.time, Some(at));
            }
        }
        let earlier = self.earlier.entry(at).or_default();
        // What's said again is there now.
        earlier.retain(|r| !found.iter().any(|f| f.same(&r.dated.found)));
        earlier.extend(gone.into_iter().map(|dated| Replaced {
            dated,
            time: said.time,
            by: said.by.clone(),
        }));
        // The last replaced first, and the last said of those.
        earlier.sort_by_key(|r| std::cmp::Reverse((r.time, r.dated.time)));
        earlier.truncate(EARLIER);
    }

    /// The pilots `found` in `to` have left every other system, each in
    /// what they fly. If they were all of those there, they took the other
    /// ships seen there along. That those are in `to` is only known from
    /// `by`, who said the pilots are. With `places`, only the systems it
    /// has for them are searched: it must have every one they're in.
    fn leave_others(&mut self, to: usize, found: &[Found], by: &Source, places: Option<&Places>) {
        // A pilot is the same pilot by their ID alone, as `Found::same` has it.
        let ids: HashSet<u64> = (found.iter())
            .filter_map(|f| match f {
                Found::Pilot { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let moved = |d: &Dated| matches!(d.found, Found::Pilot { id, .. } if ids.contains(&id));
        // In the order of the systems, as a search of all of them goes.
        let systems: Vec<usize> = match places {
            Some(places) => (ids.iter().filter_map(|id| places.get(id)))
                .flatten()
                .copied()
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .collect(),
            None => self.known.keys().copied().collect(),
        };
        let mut ships: Vec<Dated> = Vec::new();
        let mut flown: Vec<(Found, Dated)> = Vec::new();
        for at in systems.into_iter().filter(|&at| at != to) {
            let Some(known) = self.known.get_mut(&at) else {
                continue;
            };
            let pilots = known.iter().filter(|d| d.found.is_pilot()).count();
            let gone: Vec<Dated> = known.extract_if(.., |d| moved(d)).collect();
            let left = gone.len();
            // Not what they were said to have left in: that's only a hint.
            for pilot in gone.into_iter().filter(|d| d.cleared.is_none()) {
                let ship = pilot.found.flown().and_then(|s| take_ship(known, s));
                if let Some(ship) = ship.filter(|s| s.cleared.is_none()) {
                    flown.push((pilot.found, ship));
                }
            }
            let is_ship = |d: &Dated| d.found.is_ship() && d.cleared.is_none();
            let there = known.iter().filter(|d| is_ship(d)).count();
            if left > 0 && left == pilots && there <= pilots {
                ships.extend(known.extract_if(.., |d| is_ship(d)));
            }
        }
        let known = self.known.entry(to).or_default();
        for (pilot, theirs) in flown {
            let there = known.iter_mut().find(|d| d.found.same(&pilot));
            // They may be in another now.
            if let Some(Found::Pilot {
                ship: ship @ None, ..
            }) = there.map(|d| &mut d.found)
            {
                *ship = pilot.flown();
                if let (Found::Pilot { id, .. }, Some(flew)) = (&pilot, pilot.flown()) {
                    remember(&mut self.flown, *id, flew, theirs.time, Some(to));
                }
                ships.push(theirs);
            }
        }
        for mut ship in ships {
            ship.mentions = vec![Mention::new(by.clone(), ship.time)];
            if !known.iter().any(|d| d.found.same(&ship.found)) {
                known.push(ship);
            }
        }
    }

    /// "No visual" means nothing with nobody there, nor a gate alone: of
    /// what's known, and of what was before.
    fn tidy(&mut self) {
        for known in self.known.values_mut() {
            let there = known.iter().filter(|d| d.cleared.is_none());
            let means = Means::of(there.map(|d| &d.found));
            known.retain(|d| d.cleared.is_some() || means.keeps(&d.found));
        }
        self.known.retain(|_, known| !known.is_empty());
        self.tidy_earlier();
        self.tidy_flown();
    }

    /// Remember the last ship a pilot flew this long, in seconds: not at
    /// all with 0.
    pub fn remember_ships_for(&mut self, secs: i64) {
        self.flown_for = secs;
        self.tidy_flown();
    }

    /// Forget the ships flown long before the last report, and the oldest
    /// of too many.
    fn tidy_flown(&mut self) {
        let since = self.latest - self.flown_for;
        self.flown.retain(|_, flew| flew.time > since);
        if self.flown.len() > FLOWN {
            let mut last: Vec<(i64, u64)> = (self.flown.iter())
                .map(|(id, flew)| (flew.time, *id))
                .collect();
            last.sort_unstable_by_key(|&(time, id)| (std::cmp::Reverse(time), id));
            for (_, id) in &last[FLOWN..] {
                self.flown.remove(id);
            }
        }
    }

    fn tidy_earlier(&mut self) {
        for earlier in self.earlier.values_mut() {
            let means = Means::of(earlier.iter().map(|r| &r.dated.found));
            earlier.retain(|r| means.keeps(&r.dated.found));
        }
        self.earlier.retain(|_, earlier| !earlier.is_empty());
    }

    /// Forget what was said before `since` (Unix time).
    pub fn forget(&mut self, since: i64) {
        self.said.forget(since);
        for known in self.known.values_mut() {
            known.retain(|d| d.time >= since);
            for dated in known.iter_mut() {
                dated.mentions.retain(|m| m.time >= since);
            }
        }
        self.known.retain(|_, known| !known.is_empty());
        // As long as it would have been known.
        for earlier in self.earlier.values_mut() {
            earlier.retain(|r| r.dated.time >= since);
        }
        self.tidy_earlier();
    }

    pub fn known(&self) -> &Known {
        &self.known
    }

    pub fn earlier(&self) -> &Earlier {
        &self.earlier
    }

    pub fn said(&self) -> &Said {
        &self.said
    }

    pub fn flown(&self) -> &Flown {
        &self.flown
    }

    /// Somebody read a system's Local: whoever was said to be there before
    /// isn't, but for those in it. What's said since is kept: it's newer.
    /// Bubbles and camps aren't in Local.
    fn read(&mut self, at: usize, sight: &Sight, places: &mut Places) {
        let read = &sight.read;
        let said = Mention::new(Source::website(&sight.name), read.read);
        let who = |f: &Found| f.with_pilots() || matches!(f, Found::Spike);
        let known = self.known.entry(at).or_default();
        let since = |d: &Dated| d.cleared.unwrap_or(d.time) > read.read;
        let gone: Vec<Dated> = known
            .extract_if(.., |d| who(&d.found) && !since(d))
            .collect();
        let flew: HashMap<u64, u32> = (gone.iter())
            .filter_map(|d| match d.found {
                Found::Pilot { id, ship, .. } => Some((id, ship?)),
                _ => None,
            })
            .collect();
        if sight.dark {
            self.read_before(at, sight, &flew, places);
            return;
        }
        let mut found = read.found.clone();
        // Those it doesn't say the ship of are still in what they were said
        // to fly here, and it's among the ships, as a report has it.
        let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
        for found in &mut found {
            if let Found::Pilot {
                id,
                ship: ship @ None,
                ..
            } = found
            {
                *ship = flew.get(id).copied();
                if let Some(ship) = ship {
                    *ships.entry(*ship).or_default() += 1;
                }
            }
        }
        for found in &mut found {
            if let Found::Ship { ship, count } = found {
                *count += ships.remove(ship).unwrap_or(0);
            }
        }
        found.extend((ships.into_iter()).map(|(ship, count)| Found::Ship { ship, count }));
        for found in &found {
            // It's newer, but nobody has to have counted all of them.
            match known.iter_mut().find(|d| d.found.same(found)) {
                Some(there) => {
                    if let (Found::Others(n), Found::Others(more)) = (&mut there.found, found) {
                        *n = (*n).max(*more);
                    }
                    said.add_to(&mut there.mentions);
                }
                None => known.push(Dated {
                    mentions: vec![said.clone()],
                    ..Dated::new(read.read, found.clone())
                }),
            }
        }
        self.came_to(at, found, &said, places);
    }

    /// The same, of a read that's old: whoever was there still is, as far as
    /// anybody knows, with those reported since. Not once it was said to be
    /// clear, nor those who were seen elsewhere or lost since. `flew`: what
    /// they were said to fly here before.
    fn read_before(
        &mut self,
        at: usize,
        sight: &Sight,
        flew: &HashMap<u64, u32>,
        places: &mut Places,
    ) {
        let read = &sight.read;
        let (last, clear) = (&self.said, self.said.clear.get(&at));
        if clear.is_some_and(|&time| time > read.read) {
            return;
        }
        let said = Mention::new(Source::website(&sight.name), read.read);
        let is_there = |f: &&Found| f.is_pilot() && last.may_be_in(at, f, read.read);
        let mut pilots: Vec<Found> = read.found.iter().filter(is_there).cloned().collect();
        for pilot in &mut pilots {
            if let Found::Pilot { id, ship, .. } = pilot {
                *ship = ship.or_else(|| flew.get(id).copied());
            }
        }
        let known = self.known.entry(at).or_default();
        let named = |all: &[Dated]| all.iter().filter(|d| d.found.is_pilot()).count() as u32;
        // How many there were, whoever tells: those nobody named may be among
        // those the other did.
        let reported = named(known) + others(known.iter().map(|d| &d.found));
        let were = pilots.len() as u32 + others(read.found.iter());
        let mut came: Vec<Found> = Vec::new();
        for pilot in &pilots {
            match known.iter_mut().find(|d| d.found.same(pilot)) {
                Some(there) => said.add_to(&mut there.mentions),
                None => came.push(pilot.clone()),
            }
        }
        // Their ships, but for those reported without saying whose they are.
        with_ships(&mut came);
        for found in &mut came {
            if let Found::Ship { ship, count } = found {
                let is_it =
                    |f: &&Dated| matches!(f.found, Found::Ship { ship: s, .. } if s == *ship);
                let reported = known.iter().filter(is_it).map(|d| match d.found {
                    Found::Ship { count, .. } => count.max(1),
                    _ => 0,
                });
                let reported: u32 = reported.sum();
                let theirs = known.iter().filter(|d| d.found.flown() == Some(*ship));
                *count = count.saturating_sub(reported.saturating_sub(theirs.count() as u32));
            }
        }
        came.retain(|f| !matches!(f, Found::Ship { count: 0, .. }));
        let new = came.into_iter().map(|found| Dated {
            mentions: vec![said.clone()],
            ..Dated::new(read.read, found)
        });
        known.extend(new);
        let more = reported.max(were).saturating_sub(named(known));
        match known
            .iter()
            .position(|d| matches!(d.found, Found::Others(_)))
        {
            Some(i) if more == 0 => _ = known.remove(i),
            Some(i) => known[i].found = Found::Others(more),
            None if more > 0 => known.push(Dated {
                mentions: vec![said.clone()],
                ..Dated::new(read.read, Found::Others(more))
            }),
            None => {}
        }
        self.came_to(at, pilots, &said, places);
    }

    /// The pilots `found` in `at`, by who `said` so, left where they were
    /// before, but not where they were seen since.
    fn came_to(&mut self, at: usize, mut found: Vec<Found>, said: &Mention, places: &mut Places) {
        found.retain(|f| {
            let Found::Pilot { id, .. } = f else {
                return false;
            };
            let places = places.entry(*id).or_default();
            let elsewhere: Vec<i64> = (places.iter().filter(|&&system| system != at))
                .filter_map(|system| {
                    let there = self.known.get(system)?.iter().find(|d| d.found.same(f))?;
                    Some(there.time)
                })
                .collect();
            places.insert(at);
            !elsewhere.is_empty() && elsewhere.iter().all(|&time| time <= said.time)
        });
        if !found.is_empty() {
            self.leave_others(at, &found, &said.by, Some(places));
        }
    }

    /// Hostiles are in Local with one of the player's characters, or were. It
    /// adds to what's reported and takes nobody away: not all of Local may
    /// have been read. `time`: when that was.
    fn own(&mut self, at: usize, here: &Here, time: i64, who: &Standings, places: &mut Places) {
        let said = Mention::new(Source::Kind(IntelKind::Threats), time);
        let known = self.known.entry(at).or_default();
        // It was said to be clear, and it isn't.
        let over = |d: &mut Dated| d.cleared.is_some() && d.found.with_pilots();
        let over: Vec<Dated> = known.extract_if(.., over).collect();
        for pilot in &here.pilots {
            let mut pilot = pilot.clone();
            let before = over.iter().find(|d| d.found.same(&pilot));
            let flew = before.and_then(|d| d.found.flown());
            if let Found::Pilot { ship, .. } = &mut pilot {
                *ship = ship.or(flew);
            }
            see(known, pilot, &said);
        }
        // Whoever was reported is among those counted, as far as it's known.
        let is_counted = |d: &&Dated| {
            let Found::Pilot { id, .. } = d.found else {
                return false;
            };
            !who.is_friend(id) || here.pilots.iter().any(|p| p.same(&d.found))
        };
        let counted = known.iter().filter(is_counted).count() as u32;
        if here.hostiles > counted {
            see(known, Found::Others(here.hostiles - counted), &said);
        }
        self.came_to(at, here.pilots.clone(), &said, places);
    }
}

/// `found`, with each type of ship once: two may have told of some each.
pub fn one_of_each_ship<'a>(found: impl Iterator<Item = &'a Found>) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for found in found {
        if let Found::Ship { ship, count } = found {
            let same = all.iter_mut().find_map(|f| match f {
                Found::Ship { ship: s, count } if s == ship => Some(count),
                _ => None,
            });
            if let Some(there) = same {
                *there = (*there).max(1) + (*count).max(1);
                continue;
            }
        }
        all.push(found.clone());
    }
    all
}

/// How many of `found` nobody named.
fn others<'a>(found: impl Iterator<Item = &'a Found>) -> u32 {
    let one = |f: &Found| match f {
        Found::Others(n) => *n,
        _ => 0,
    };
    found.map(one).fold(0, u32::saturating_add)
}

/// `found` is there, as `said`, with what's known: at least so many of
/// those that nobody named.
fn see(known: &mut Vec<Dated>, found: Found, said: &Mention) {
    match known.iter_mut().find(|d| d.found.same(&found)) {
        Some(there) => {
            if let (Found::Others(n), Found::Others(more)) = (&mut there.found, &found) {
                *n = (*n).max(*more);
            }
            there.time = there.time.max(said.time);
            said.add_to(&mut there.mentions);
        }
        None => known.push(Dated {
            mentions: vec![said.clone()],
            ..Dated::new(said.time, found)
        }),
    }
}

/// `id` flew `ship` in `system`, if it's known, at `time`, unless they
/// were seen in another since.
pub fn remember(flown: &mut Flown, id: u64, ship: u32, time: i64, system: Option<usize>) {
    let flew = Flew { ship, time, system };
    match flown.get_mut(&id) {
        Some(last) if last.time > time => {}
        Some(last) => *last = flew,
        None => _ = flown.insert(id, flew),
    }
}

/// What makes sense of the rest of what's said of a system: "no visual"
/// with nobody there doesn't, nor a gate alone.
#[derive(Clone, Copy)]
struct Means {
    pilots: bool,
    only_gate: bool,
}

impl Means {
    fn of<'a>(all: impl Iterator<Item = &'a Found>) -> Means {
        let all: Vec<&Found> = all.collect();
        Means {
            pilots: (all.iter()).any(|f| matches!(f, Found::Pilot { .. } | Found::Others(_))),
            only_gate: (all.iter()).all(|f| matches!(f, Found::Gate { .. } | Found::NoVisual)),
        }
    }

    fn keeps(self, found: &Found) -> bool {
        match found {
            Found::NoVisual => self.pilots,
            Found::Gate { .. } => !self.only_gate,
            _ => true,
        }
    }
}

/// Count the ships `found`'s pilots fly, as a report counts them: none of
/// those nobody said what they fly.
pub fn with_ships(found: &mut Vec<Found>) {
    let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
    for ship in found.iter().filter_map(Found::flown) {
        *ships.entry(ship).or_default() += 1;
    }
    found.extend((ships.into_iter()).map(|(ship, count)| Found::Ship { ship, count }));
}

/// Every system a pilot may be known in, and maybe a few more, so that not
/// all have to be searched.
type Places = HashMap<u64, BTreeSet<usize>>;

fn to_add_to(known: &Known) -> (State, Places) {
    let state = State {
        known: known.clone(),
        ..State::default()
    };
    let mut places = Places::new();
    for (&system, known) in known {
        for d in known {
            if let Found::Pilot { id, .. } = d.found {
                places.entry(id).or_default().insert(system);
            }
        }
    }
    (state, places)
}

/// `known`, with the hostiles in Local with the player's own characters, as
/// of `time`. `sights`: who else read these systems, maybe since.
pub fn with_own(
    known: &Known,
    own: &Heres,
    sights: &Sights,
    who: &Standings,
    time: impl Fn(&Here) -> i64,
) -> Known {
    let (mut state, mut places) = to_add_to(known);
    let mut own: Vec<_> = own.iter().collect();
    own.sort_by_key(|(_, here)| (here.live, here.read));
    for (&system, here) in own {
        let since = |at: i64| at > here.read;
        let cleared = known.get(&system).into_iter().flatten();
        let is_over = cleared.filter_map(|d| d.cleared).any(since)
            || sights.get(&system).is_some_and(|s| since(s.read.read));
        if here.live || !is_over {
            state.own(system, here, time(here), who, &mut places);
        }
    }
    state.tidy();
    state.known
}

/// `known`, with who was read in Local where somebody watches. `said`: what
/// was last said, for the reads that are old.
pub fn with_sights(known: &Known, sights: &Sights, said: &Said) -> Known {
    let (mut state, mut places) = to_add_to(known);
    state.said = said.clone();
    let mut sights: Vec<_> = sights.iter().collect();
    sights.sort_by_key(|(_, sight)| sight.read.read);
    for (&system, sight) in sights {
        state.read(system, sight, &mut places);
    }
    state.tidy();
    state.known
}

/// The reports a report may follow on from, the last one first.
fn context<'a>(report: &Report, before: &'a [Report]) -> Vec<&'a Report> {
    before
        .iter()
        .rev()
        .filter(|r| r.channel == report.channel)
        .take(CONTEXT)
        .take_while(|r| report.time - r.time < CONTEXT_WITHIN)
        .collect()
}

/// What a report means after those before it (the last one first): an
/// answer has its question's system and pilots too.
fn in_context(report: &Report, context: &[&Report]) -> Sense {
    // Naming someone who wrote before may be answering them.
    let asked_by = |sense: &Sense| {
        let named = |r: &&&Report| {
            (sense.found.iter())
                .any(|f| matches!(f, Found::Pilot { name, .. } if *name == r.author))
        };
        context.iter().find(named).copied()
    };
    let just_asked = || {
        let asked = |r: &&&Report| !r.sense.questions.is_empty();
        let recent = |r: &&Report| report.time - r.time <= ANSWER_WITHIN;
        context.iter().find(asked).copied().filter(recent)
    };
    let question = asked_by(&report.sense)
        .filter(|q| report.sense.answers(&q.sense))
        .or_else(|| just_asked().filter(|q| report.sense.answers(&q.sense)));
    let Some(question) = question else {
        return report.sense.clone();
    };
    let mut authors: Vec<&str> = context.iter().map(|r| r.author.as_str()).collect();
    authors.push(&report.author);
    let answer = report.sense.after(&question.sense, &authors);
    match asked_by(&question.sense) {
        Some(first) => answer.after(&first.sense, &authors),
        None => answer,
    }
}

/// Where the pilots of a message that names no system were last said to
/// be.
fn last_seen(sense: &Sense, context: &[&Report]) -> Option<usize> {
    let pilots: Vec<&Found> = sense.found.iter().filter(|f| f.is_pilot()).collect();
    let all_in = |r: &&&Report| (pilots.iter()).all(|p| r.sense.found.iter().any(|f| f.same(p)));
    if pilots.is_empty() {
        return None;
    }
    let reports = context.iter().filter(all_in);
    reports
        .filter_map(|r| r.sense.systems.last().copied())
        .next()
}

/// "wh closed" that names no system is of the wormhole the channel was just
/// speaking of, if the last system it named had one.
fn wormhole_spoken_of(sense: &Sense, context: &[&Report]) -> Option<usize> {
    if sense.wormhole != Some(Hole::Closed) || !sense.systems.is_empty() {
        return None;
    }
    let last = context.iter().find(|r| !r.sense.systems.is_empty())?;
    match last.sense.wormhole_in(None)? {
        (at, Hole::Open) => Some(at),
        (_, Hole::Closed) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::{Activity, Pilot};
    use crate::eve_data::{types, universe};
    use crate::intel::read;
    use crate::intel::watched::Read;
    use std::collections::HashSet;

    /// Reports, one a minute unless it says otherwise, in one channel.
    #[derive(Default)]
    struct Chat {
        reports: Vec<Report>,
        state: State,
    }

    impl Chat {
        fn say(&mut self, time: i64, author: &str, text: &str) -> (Sense, Option<usize>) {
            self.say_in("intel", time, author, text)
        }

        fn say_in(
            &mut self,
            channel: &str,
            time: i64,
            author: &str,
            text: &str,
        ) -> (Sense, Option<usize>) {
            let pilots = ["Ana", "Bob", "Cyd", "Scout", "Asker"];
            let names = pilots.iter().enumerate().map(|(i, name)| {
                let pilot = Pilot {
                    id: i as u64,
                    name: name.to_string(),
                    activity: Activity::Active,
                };
                (name.to_string(), Some(pilot))
            });
            let tokens = read::read(text, &[], &names.collect());
            let report = Report::new(time, channel.into(), author.into(), tokens);
            let result = self.state.report(&report, &self.reports);
            self.reports.push(report);
            result
        }

        /// What's in a system, in words.
        fn at(&self, system: &str) -> String {
            let known = self.state.known().get(&universe().find(system).unwrap());
            let show = |d: &Dated| {
                let found = match &d.found {
                    Found::Pilot { name, .. } => name.clone(),
                    Found::Others(n) => format!("+{n}"),
                    Found::Ship { ship, count } => {
                        format!("{count} {}", types().get(*ship).unwrap().name)
                    }
                    Found::Gate { to, .. } => format!("gate {}", universe().systems[*to].name),
                    other => format!("{other:?}"),
                };
                format!(
                    "{found}{}",
                    if d.cleared.is_some() {
                        " (cleared)"
                    } else {
                        ""
                    }
                )
            };
            known.map_or(String::new(), |k| {
                k.iter().map(show).collect::<Vec<_>>().join(", ")
            })
        }

        /// What was replaced in a system, the last replaced first: "Ana 0,
        /// replaced 60 by intel".
        fn before(&self, system: &str) -> Vec<String> {
            let earlier = self.state.earlier().get(&universe().find(system).unwrap());
            let say = |r: &Replaced| {
                let what = match &r.dated.found {
                    Found::Pilot { name, .. } => name.clone(),
                    Found::Others(n) => format!("+{n}"),
                    Found::Ship { ship, count } => {
                        format!("{count} {}", types().get(*ship).unwrap().name)
                    }
                    other => format!("{other:?}"),
                };
                let (said, by) = (r.dated.time, r.by.name());
                format!("{what} {said}, replaced {} by {by}", r.time)
            };
            earlier.into_iter().flatten().map(say).collect()
        }

        /// Who said what's in a system, and when: "Ana: a 0, zKill 60".
        fn who_said(&self, system: &str) -> Vec<String> {
            let known = self.state.known().get(&universe().find(system).unwrap());
            let by = |source: &Source| match source {
                Source::Channel(name) | Source::Website(name) => name.to_string(),
                Source::Kind(_) => "zKill".into(),
            };
            let say = |d: &Dated| {
                let what = match &d.found {
                    Found::Pilot { name, .. } => name.clone(),
                    Found::Others(n) => format!("+{n}"),
                    Found::Ship { ship, count } => {
                        format!("{count} {}", types().get(*ship).unwrap().name)
                    }
                    Found::Kill { .. } => "Kill".into(),
                    other => format!("{other:?}"),
                };
                let newest = d.mentions.iter().map(|m| m.time).max();
                assert_eq!(newest, Some(d.time), "{what}");
                let said = d
                    .mentions
                    .iter()
                    .map(|m| format!("{} {}", by(&m.by), m.time));
                let said = said.collect::<Vec<_>>().join(", ");
                match (&d.cleared_by, d.cleared) {
                    (Some(source), Some(time)) => {
                        format!("{what}: {said}, cleared by {} {time}", by(source))
                    }
                    _ => format!("{what}: {said}"),
                }
            };
            known.into_iter().flatten().map(say).collect()
        }
    }

    #[test]
    fn a_new_report_replaces_the_last() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre bubbles");
        assert_eq!(chat.at("HED-GP"), "Ana, 1 Sabre, Bubbles");
        chat.say(60, "Scout", "HED-GP  Bob  +2 nv");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob, NoVisual, +2");
        // 4 in all, with Bob.
        chat.say(120, "Scout", "HED-GP  Bob  4 neuts");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob, +3");
    }

    #[test]
    fn what_a_count_replaced_is_kept_apart() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Bob  Sabre");
        assert!(chat.before("HED-GP").is_empty());
        chat.say(60, "Scout", "HED-GP  8 neuts");
        // What's there now is the count alone: whatever counts them sees
        // no more.
        assert_eq!(chat.at("HED-GP"), "+8");
        assert_eq!(
            chat.before("HED-GP"),
            [
                "Ana 0, replaced 60 by intel",
                "Bob 0, replaced 60 by intel",
                "1 Sabre 0, replaced 60 by intel"
            ]
        );
        // Said again, Ana is there now, and Bob counted with her.
        chat.say(120, "Scout", "HED-GP  Ana");
        assert_eq!(chat.at("HED-GP"), "Ana");
        assert_eq!(
            chat.before("HED-GP"),
            [
                "+8 60, replaced 120 by intel",
                "Bob 0, replaced 60 by intel",
                "1 Sabre 0, replaced 60 by intel"
            ]
        );
        // Moved on, they were never replaced elsewhere.
        assert!(chat.before("SV5-8N").is_empty());
    }

    #[test]
    fn what_was_replaced_is_forgotten_as_it_would_have_been() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana");
        chat.say(30, "Scout", "HED-GP  Bob");
        chat.say(60, "Scout", "HED-GP  8 neuts");
        chat.state.forget(20);
        // Ana was said before then; Bob since.
        assert_eq!(chat.before("HED-GP"), ["Bob 30, replaced 60 by intel"]);
        chat.state.forget(61);
        assert!(chat.state.earlier().is_empty());
        assert!(chat.state.known().is_empty());
    }

    #[test]
    fn what_was_replaced_is_tidied_as_what_is_known() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  nv");
        chat.say(60, "Scout", "HED-GP  8 neuts");
        assert_eq!(chat.before("HED-GP").len(), 2);
        // "No visual" of nobody means nothing.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  nv");
        chat.say(60, "Scout", "HED-GP  Ana");
        assert_eq!(chat.at("HED-GP"), "Ana");
        assert!(chat.state.earlier().is_empty());
    }

    #[test]
    fn a_dozen_replaced_at_most() {
        let mut chat = Chat::default();
        let ships = [
            "Rifter",
            "Merlin",
            "Kestrel",
            "Atron",
            "Tristan",
            "Incursus",
            "Punisher",
            "Executioner",
            "Slasher",
            "Breacher",
            "Thrasher",
            "Catalyst",
            "Coercer",
            "Cormorant",
            "Sabre",
        ];
        for (i, ship) in ships.iter().enumerate() {
            chat.say(i as i64 * 10, "Scout", &format!("HED-GP  {ship}"));
        }
        let before = chat.before("HED-GP");
        assert_eq!(before.len(), EARLIER);
        // The last replaced kept.
        assert_eq!(before[0], "1 Cormorant 130, replaced 140 by intel");
        assert!(!before.iter().any(|b| b.contains("Rifter")));
    }

    #[test]
    fn pilots_move_with_their_ships() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre");
        chat.say(60, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("HED-GP"), "");
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        // With somebody left behind, the ship could be theirs.
        chat.say(120, "Scout", "SV5-8N  Ana  Bob  Sabre");
        chat.say(180, "Scout", "HED-GP  Ana");
        assert_eq!(chat.at("SV5-8N"), "Bob, 1 Sabre");
        assert_eq!(chat.at("HED-GP"), "Ana");
        // No system named: the one they were in.
        chat.say(200, "Scout", "Ana jumped SV5-8N");
        assert_eq!(chat.at("HED-GP"), "");
        assert_eq!(chat.at("SV5-8N"), "Ana");
    }

    #[test]
    fn knows_who_flies_what() {
        let mut chat = Chat::default();
        let flown = |chat: &Chat, at: &str| -> Vec<String> {
            let known = chat.state.known().get(&universe().find(at).unwrap());
            let ship = |d: &Dated| Some(types().get(d.found.flown()?)?.name.clone());
            known.into_iter().flatten().filter_map(ship).collect()
        };
        chat.say(0, "Scout", "HED-GP  Ana  Sabre");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
        // Said again without it: she's still in it.
        chat.say(10, "Scout", "Ana bubbles");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
        // She takes hers along, and nobody else's.
        let sabre = types().ship("Sabre").unwrap().id;
        let bob = Found::Pilot {
            id: 99,
            name: "Bob Two".into(),
            ship: None,
        };
        let two = Found::Ship {
            ship: sabre,
            count: 2,
        };
        let hed = universe().find("HED-GP").unwrap();
        let said = Mention::new(Source::channel("intel"), 20);
        chat.state.add(&said, hed, false, &[bob, two]);
        chat.say(30, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob Two, 1 Sabre");
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        assert_eq!(flown(&chat, "SV5-8N"), ["Sabre"]);
        // In another one, the last isn't there any more.
        chat.say(40, "Scout", "HED-GP  Ana  Loki");
        assert_eq!(flown(&chat, "HED-GP"), ["Loki"]);
        assert_eq!(chat.at("SV5-8N"), "");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Ana, 1 Loki");

        // It could be anybody's.
        for said in [
            "Ana  Bob  Sabre",
            "Ana  Sabre  +1",
            "Ana  Sabre  Loki",
            "Ana tackled by a Sabre",
        ] {
            let mut chat = Chat::default();
            chat.say(0, "Scout", &format!("HED-GP  {said}"));
            assert!(flown(&chat, "HED-GP").is_empty(), "{said}");
        }
        // Asked for, and answered.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana");
        chat.say(10, "Asker", "Ana  shiptype?");
        chat.say(20, "Scout", "sabre");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
    }

    #[test]
    fn a_cleared_ship_stays_behind() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(60, "Scout", "HED-GP clr");
        chat.say(120, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("SV5-8N"), "Ana");
        assert_eq!(chat.at("HED-GP"), "1 Endurance (cleared)");
    }

    #[test]
    fn clear_and_killed() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre gate camp wh");
        chat.say(60, "Scout", "HED-GP clr");
        assert_eq!(
            chat.at("HED-GP"),
            "Ana (cleared), 1 Sabre (cleared), GateCamp (cleared), Wormhole"
        );
        chat.say(120, "Scout", "HED-GP  Ana  Bob");
        chat.say(130, "Scout", "Kill: Ana (Sabre)");
        assert_eq!(chat.at("HED-GP"), "GateCamp (cleared), Wormhole, Bob");
    }

    #[test]
    fn clear_is_only_what_surely_is() {
        for (says, is_clear) in [
            ("HED-GP clr", true),
            ("HED-GP  clear, he's not here", true),
            ("he's not here, HED-GP clear", true),
            ("HED-GP is all clear now", true),
            ("HED-GP not clear", false),
            ("HED-GP isn't clear", false),
            ("HED-GP isn’t quite clear yet", false),
            ("HED-GP no longer clear", false),
            ("HED-GP clear?", false),
            ("is HED-GP clear now?", false),
            // Which one?
            ("HED-GP  SV5-8N clear", false),
            ("SV5-8N  HED-GP clr", false),
        ] {
            let mut chat = Chat::default();
            chat.say(0, "Scout", "HED-GP  Ana");
            chat.say(1, "Scout", "SV5-8N  Bob");
            let (sense, _) = chat.say(600, "Scout", says);
            assert_eq!(sense.clears(), is_clear, "{says}");
            let shown = match is_clear {
                true => ["Ana (cleared)", "Bob"],
                false => ["Ana", "Bob"],
            };
            assert_eq!(["HED-GP", "SV5-8N"].map(|s| chat.at(s)), shown, "{says}");
        }
        // The answer to a question names what the question does.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana");
        chat.say(5, "Asker", "HED-GP  status?");
        assert!(chat.say(10, "Scout", "clr").0.clears());
        assert_eq!(chat.at("HED-GP"), "Ana (cleared)");
    }

    #[test]
    fn answers_follow_questions() {
        let mut chat = Chat::default();
        chat.say(0, "Asker", "HED-GP  status?");
        assert_eq!(chat.at("HED-GP"), "", "a question isn't intel");
        chat.say(10, "Scout", "clr");
        chat.say(20, "Scout", "SV5-8N  Ana");
        chat.say(30, "Asker", "Ana  shiptype?");
        let (sense, system) = chat.say(40, "Scout", "sabre");
        assert!(sense.found.iter().any(Found::is_ship));
        assert_eq!(system, universe().find("SV5-8N"));
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        // Too late to be an answer.
        chat.say(50, "Asker", "HED-GP  shiptype?");
        assert_eq!(chat.say(90, "Scout", "loki").1, None);
        // But not if it says whose question it is.
        assert_eq!(
            chat.say(100, "Scout", "Asker  loki").1,
            universe().find("HED-GP")
        );
        assert_eq!(chat.at("HED-GP"), "1 Loki");
    }

    #[test]
    fn kills_are_intel() {
        let pilot = super::super::kills::Pilot::made_up;
        let at = |system| universe().find(system).unwrap();
        let (sabre, loki) = (
            types().ship("Sabre").unwrap().id,
            types().ship("Loki").unwrap().id,
        );
        let mut kill = Kill {
            id: 7,
            time: 100,
            system: at("HED-GP"),
            lost: loki,
            victim: Some(pilot(2, "Cyd")),
            attackers: vec![pilot(0, "Ana"), pilot(1, "Bob")],
            ships: vec![(sabre, 2)],
        };
        // Bob's isn't known, as if it were a capsule.
        kill.attackers[0].ship = Some(sabre);
        let lost = format!("Kill {{ id: 7, lost: {loki}, victim: Some((2, \"Cyd\")) }}");

        let mut chat = Chat::default();
        chat.say(50, "Scout", "SV5-8N  Ana  Cyd");
        chat.state.kill(&kill);
        assert_eq!(chat.at("SV5-8N"), "");
        assert_eq!(chat.at("HED-GP"), format!("Ana, Bob, 2 Sabre, {lost}"));
        let known = &chat.state.known()[&at("HED-GP")];
        assert_eq!(known[0].found.flown(), Some(sabre));
        // Nothing new the second time.
        chat.state.kill(&kill);
        assert_eq!(chat.at("HED-GP"), format!("Ana, Bob, 2 Sabre, {lost}"));

        // It's heard of late: who was seen since is where they were seen.
        let mut chat = Chat::default();
        chat.say(120, "Scout", "SV5-8N  Ana  Cyd");
        chat.state.kill(&kill);
        assert_eq!(chat.at("SV5-8N"), "Ana, Cyd");
        assert_eq!(chat.at("HED-GP"), format!("Bob, 2 Sabre, {lost}"));

        // And gone if it's clear since.
        let mut chat = Chat::default();
        chat.say(50, "Scout", "HED-GP  Ana");
        chat.say(120, "Scout", "HED-GP  clr");
        chat.state.kill(&kill);
        assert_eq!(chat.at("HED-GP"), format!("Ana (cleared), {lost}"));
    }

    /// Ana kills Cyd in a Sabre.
    fn kill_at(time: i64, system: &str) -> Kill {
        let pilot = super::super::kills::Pilot::made_up;
        let sabre = types().ship("Sabre").unwrap().id;
        let mut ana = pilot(0, "Ana");
        ana.ship = Some(sabre);
        Kill {
            id: 7,
            time,
            system: universe().find(system).unwrap(),
            lost: types().ship("Loki").unwrap().id,
            victim: Some(pilot(2, "Cyd")),
            attackers: vec![ana],
            ships: vec![(sabre, 1)],
        }
    }

    #[test]
    fn keeps_each_source_of_a_thing() {
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana  Bob");
        chat.state.kill(&kill_at(60, "HED-GP"));
        let said = ["Bob: a 0", "Ana: a 0, zKill 60", "1 Sabre: zKill 60"];
        assert_eq!(chat.who_said("HED-GP")[..3], said);
        // Again, by one of them.
        chat.say_in("a", 90, "Scout", "Ana bubbles");
        assert!(chat
            .who_said("HED-GP")
            .contains(&"Ana: a 90, zKill 60".into()));
        // A kill is heard of late, after they were named there.
        let mut chat = Chat::default();
        chat.say_in("a", 120, "Scout", "HED-GP  Ana");
        chat.state.kill(&kill_at(60, "HED-GP"));
        assert_eq!(chat.who_said("HED-GP")[0], "Ana: a 120, zKill 60");
        // Not if it's of another system: they were there before.
        let mut chat = Chat::default();
        chat.say_in("a", 120, "Scout", "HED-GP  Ana");
        chat.state.kill(&kill_at(60, "SV5-8N"));
        assert_eq!(chat.who_said("HED-GP"), ["Ana: a 120"]);
    }

    #[test]
    fn a_new_report_keeps_who_said_the_same() {
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana  Bob  +2");
        chat.say_in("b", 60, "Scout", "HED-GP  Ana  +3");
        // Bob isn't there any more, whoever said so, and only b said 3.
        assert_eq!(chat.who_said("HED-GP"), ["Ana: a 0, b 60", "+3: b 60"]);
        chat.say_in("a", 90, "Scout", "HED-GP  Ana  +3");
        assert_eq!(
            chat.who_said("HED-GP"),
            ["Ana: a 90, b 60", "+3: b 60, a 90"]
        );
    }

    #[test]
    fn who_moved_is_said_by_who_saw_them() {
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana  Sabre");
        chat.say_in("b", 60, "Scout", "SV5-8N  Ana");
        assert!(chat.who_said("HED-GP").is_empty());
        // Her ship came along, as old as it was.
        assert_eq!(chat.who_said("SV5-8N"), ["Ana: b 60", "1 Sabre: b 0"]);
        // On the way to a place where another saw her already.
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana");
        chat.state.kill(&kill_at(60, "SV5-8N"));
        assert!(chat.who_said("HED-GP").is_empty());
        chat.say_in("a", 90, "Scout", "SV5-8N  Ana");
        assert!(chat
            .who_said("SV5-8N")
            .contains(&"Ana: zKill 60, a 90".into()));
    }

    #[test]
    fn knows_who_said_clear() {
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana");
        chat.say_in("b", 60, "Scout", "HED-GP clr");
        chat.say_in("a", 70, "Scout", "HED-GP clr");
        assert_eq!(chat.who_said("HED-GP"), ["Ana: a 0, cleared by b 60"]);
        // Back: what was said before the clear doesn't count.
        chat.say_in("b", 120, "Scout", "HED-GP  Ana");
        assert_eq!(chat.who_said("HED-GP"), ["Ana: b 120"]);
        // Nor does a kill from before it.
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana");
        chat.say_in("b", 60, "Scout", "HED-GP clr");
        chat.state.kill(&kill_at(30, "HED-GP"));
        assert_eq!(chat.who_said("HED-GP")[0], "Ana: a 0, cleared by b 60");
    }

    #[test]
    fn forgets_each_source_in_its_time() {
        let mut chat = Chat::default();
        chat.say_in("a", 0, "Scout", "HED-GP  Ana");
        chat.say_in("b", 60, "Scout", "HED-GP  Ana");
        chat.state.forget(30);
        assert_eq!(chat.who_said("HED-GP"), ["Ana: b 60"]);
    }

    #[test]
    fn the_longest_answer_is_laid_over_in_no_time() {
        use crate::intel::watched::Sight;
        // Of so many systems, about as many pilots as 256 KB can name in
        // each, all somewhere else too.
        let answer = |systems: usize| {
            let pilots = systems * 18;
            let sight = |n: usize| {
                let pilot = |i: usize| Found::Pilot {
                    id: ((n * 20 + i) % pilots) as u64,
                    name: "Ana".into(),
                    ship: None,
                };
                Sight {
                    source: "a".into(),
                    name: "a".into(),
                    read: Read {
                        read: 100 + n as i64 % 7,
                        found: (0..20).map(pilot).collect(),
                    },
                    dark: false,
                }
            };
            (0..systems).map(|n| (n, sight(n))).collect::<Sights>()
        };
        let time = |sights: &Sights| {
            let began = std::time::Instant::now();
            std::hint::black_box(with_sights(&Known::new(), sights, &Said::default()));
            began.elapsed()
        };
        let longest = answer(500);
        let known = with_sights(&Known::new(), &longest, &Said::default());
        let mut ids = HashSet::new();
        for d in known.values().flatten() {
            if let Found::Pilot { id, .. } = d.found {
                assert!(ids.insert(id), "in two places");
            }
        }
        assert_eq!(ids.len(), 9_000);
        // Four times the systems take about four times as long: searching
        // every system for every pilot took fifteen times as long.
        //
        // The best of each, measured in turn, as the other tests may hold the
        // machine up: only the longer one, if they were measured one after the
        // other. More of them on a busy machine: they don't help one that's
        // slow by itself, whose best stays fifteen times as long.
        let quarter = answer(125);
        let (mut small, mut large) = (time(&quarter), time(&longest));
        for turn in 0..100 {
            if turn >= 5 && large < small * 8 {
                break;
            }
            small = small.min(time(&quarter));
            large = large.min(time(&longest));
        }
        assert!(large < small * 8, "{small:?} then {large:?}");
    }

    #[test]
    fn leaving_others_searches_only_where_they_are() {
        let pilot = |id: u64, ship: Option<u32>| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship,
        };
        let ship = |ship: u32, count: u32| Found::Ship { ship, count };
        let at = |time: i64, found: Found| Dated::new(time, found);
        let cleared = |time: i64, found: Found| Dated {
            cleared: Some(time + 5),
            ..Dated::new(time, found)
        };
        // Some in several systems, some in their ships, some cleared, some
        // with the ships of all of them, some not.
        let known: Known = [
            (1, vec![at(10, pilot(1, Some(7))), at(10, ship(7, 1))]),
            (
                2,
                vec![
                    at(20, pilot(1, None)),
                    at(20, pilot(2, Some(8))),
                    at(20, ship(8, 2)),
                    at(20, Found::Others(3)),
                ],
            ),
            (
                3,
                vec![
                    cleared(30, pilot(2, Some(9))),
                    cleared(30, ship(9, 1)),
                    at(40, pilot(3, None)),
                ],
            ),
            (
                4,
                vec![
                    at(50, pilot(4, Some(7))),
                    at(50, ship(7, 1)),
                    at(50, ship(5, 1)),
                ],
            ),
            (5, vec![at(60, pilot(5, None)), at(60, Found::NoVisual)]),
            (6, vec![at(70, pilot(3, None)), at(70, Found::Spike)]),
        ]
        .into_iter()
        .collect();
        let mut places = Places::new();
        for (&system, known) in &known {
            for d in known {
                if let Found::Pilot { id, .. } = d.found {
                    places.entry(id).or_default().insert(system);
                }
            }
        }
        // More than they're in does no harm.
        places.entry(1).or_default().extend([5, 99]);
        places.entry(9).or_default().insert(6);
        let moves: [(usize, Vec<Found>); 6] = [
            (6, vec![pilot(1, None), pilot(2, None)]),
            (6, vec![pilot(4, None), ship(7, 1)]),
            (2, vec![pilot(1, Some(7)), pilot(3, None), Found::Others(1)]),
            (7, vec![pilot(2, None), pilot(3, None), pilot(5, None)]),
            (1, vec![pilot(9, None), Found::Spike]),
            (3, vec![]),
        ];
        let by = Source::website("a");
        let state = || State {
            known: known.clone(),
            ..State::default()
        };
        for (to, found) in moves {
            let (mut searched, mut looked_up) = (state(), state());
            searched.leave_others(to, &found, &by, None);
            looked_up.leave_others(to, &found, &by, Some(&places));
            assert_eq!(searched.known, looked_up.known, "to {to}: {found:?}");
            assert_eq!(searched.flown, looked_up.flown, "to {to}: {found:?}");
            // Each but the last two moves somebody.
            let moved = found
                .iter()
                .any(|f| matches!(f, Found::Pilot { id, .. } if *id < 9));
            let mut unchanged = state();
            unchanged.known.entry(to).or_default();
            assert_eq!(
                searched.known != unchanged.known,
                moved,
                "to {to}: {found:?}"
            );
        }
    }

    #[test]
    fn a_read_of_local_replaces_who_is_there() {
        use crate::intel::watched::Sight;
        let at = |system: &str| universe().find(system).unwrap();
        let sabre = types().ship("Sabre").unwrap().id;
        let pilot = |id, name: &str, ship| Found::Pilot {
            id,
            name: name.into(),
            ship,
        };
        let watch = |chat: &Chat, reads: &[(&str, i64, bool, Vec<Found>)]| {
            let sight = |(system, read, dark, found): &(&str, i64, bool, Vec<Found>)| {
                let sight = Sight {
                    source: "a".into(),
                    name: "a".into(),
                    read: Read {
                        read: *read,
                        found: found.clone(),
                    },
                    dark: *dark,
                };
                (at(system), sight)
            };
            let sights: Sights = reads.iter().map(sight).collect();
            let known = with_sights(chat.state.known(), &sights, chat.state.said());
            Chat {
                state: State {
                    known,
                    ..State::default()
                },
                ..Chat::default()
            }
        };
        let mut chat = Chat::default();
        chat.say(100, "Scout", "HED-GP  Ana  Sabre");
        chat.say(110, "Scout", "HED-GP  bubbles gate camp spike");
        chat.say(120, "Scout", "SV5-8N  Bob");
        // Nobody's there, which the bubbles don't mind.
        let empty = watch(&chat, &[("HED-GP", 130, false, vec![])]);
        assert_eq!(empty.at("HED-GP"), "Bubbles, GateCamp");
        // Reported since: it isn't empty any more, if it ever was.
        let said = "Ana, 1 Sabre, Bubbles, GateCamp, Spike";
        let late = watch(&chat, &[("HED-GP", 90, false, vec![])]);
        assert_eq!(late.at("HED-GP"), said);
        let two = vec![pilot(1, "Bob", None), Found::Others(2)];
        let late = watch(&chat, &[("HED-GP", 90, false, two)]);
        assert_eq!(late.at("HED-GP"), format!("{said}, Bob, +2"));
        // An old read adds nobody who was seen elsewhere since.
        let dark = watch(&chat, &[("HED-GP", 90, true, vec![pilot(1, "Bob", None)])]);
        assert_eq!(dark.at("HED-GP"), "Ana, 1 Sabre, Bubbles, GateCamp, Spike");
        assert_eq!(dark.at("SV5-8N"), "Bob");
        // What she flew when she was reported, and Bob has come over.
        let both = vec![
            pilot(0, "Ana", None),
            pilot(1, "Bob", None),
            Found::Others(2),
        ];
        let there = watch(&chat, &[("HED-GP", 130, false, both.clone())]);
        let known = &there.state.known()[&at("HED-GP")];
        assert!(known.iter().any(|d| d.found.flown() == Some(sabre)));
        assert_eq!(
            there.at("HED-GP"),
            "Bubbles, GateCamp, Ana, Bob, +2, 1 Sabre"
        );
        assert_eq!(there.at("SV5-8N"), "");
        // Not if he was seen over there since.
        let there = watch(&chat, &[("HED-GP", 115, false, both)]);
        assert_eq!(there.at("SV5-8N"), "Bob");
        // In two that are watched, he's where he was read last.
        let bob = || {
            let mut bob = vec![pilot(1, "Bob", Some(sabre))];
            with_ships(&mut bob);
            bob
        };
        let reads = [("HED-GP", 131, false, bob()), ("SV5-8N", 135, false, bob())];
        let moved = watch(&chat, &reads);
        assert_eq!(moved.at("HED-GP"), "Bubbles, GateCamp");
        assert_eq!(moved.at("SV5-8N"), "Bob, 1 Sabre");
        // Reported clear, then read with somebody there.
        chat.say(140, "Scout", "HED-GP  clr");
        let there = watch(&chat, &[("HED-GP", 150, false, vec![Found::Others(1)])]);
        assert!(there.at("HED-GP").ends_with("+1"));
    }

    #[test]
    fn an_old_read_stays_after_a_report_of_others() {
        use crate::intel::watched::Sight;
        let at = |system: &str| universe().find(system).unwrap();
        let pilot = |id, name: &str, ship: Option<&str>| Found::Pilot {
            id,
            name: name.into(),
            ship: ship.map(|s| types().ship(s).unwrap().id),
        };
        // What a watcher read in HED-GP at 100, which is old by now, with
        // what was said there.
        let tower = |chat: &Chat, found: &[Found]| {
            let mut found = found.to_vec();
            with_ships(&mut found);
            let sight = Sight {
                source: "a".into(),
                name: "a".into(),
                read: Read { read: 100, found },
                dark: true,
            };
            let sights: Sights = [(at("HED-GP"), sight)].into();
            let known = with_sights(chat.state.known(), &sights, chat.state.said());
            Chat {
                state: State {
                    known,
                    ..State::default()
                },
                ..Chat::default()
            }
        };
        let hostiles = |chat: &Chat| {
            let known = &chat.state.known()[&at("HED-GP")];
            let there = known.iter().map(|d| &d.found);
            Standings::default().crowd(there).hostiles
        };
        // As the chats of these tests number them: Ana 0, Bob 1, Cyd 2.
        let (ana, bob) = (pilot(0, "Ana", None), pilot(1, "Bob", None));
        let both = [ana.clone(), bob.clone()];
        let said = |texts: &[&str]| {
            let mut chat = Chat::default();
            for (i, text) in texts.iter().enumerate() {
                chat.say(110 + i as i64, "Scout", text);
            }
            chat
        };

        let there = tower(&said(&["HED-GP  Cyd"]), &both);
        assert_eq!(there.at("HED-GP"), "Cyd, Ana, Bob");
        assert_eq!(hostiles(&there), 3);
        // Each on the line of who said it, as old as the read.
        let known = &there.state.known()[&at("HED-GP")];
        let of = |d: &Dated| (d.time, d.mentions.last().unwrap().by.clone());
        assert_eq!(of(&known[1]), (100, Source::website("a")));
        assert_eq!(of(&known[0]), (110, Source::channel("intel")));

        // Named by both: there once.
        let there = tower(&said(&["HED-GP  Ana"]), &both);
        assert_eq!(there.at("HED-GP"), "Ana, Bob");
        assert_eq!(hostiles(&there), 2);

        // Those one of them didn't name may be those the other did.
        for (text, read, says, count) in [
            (
                "HED-GP  Cyd",
                vec![ana.clone(), Found::Others(2)],
                "Cyd, Ana, +1",
                3,
            ),
            ("HED-GP  Cyd", vec![Found::Others(1)], "Cyd", 1),
            ("HED-GP  Cyd +3", both.to_vec(), "Cyd, +1, Ana, Bob", 4),
            ("HED-GP  Cyd +1", both.to_vec(), "Cyd, Ana, Bob", 3),
            ("HED-GP  +2", vec![Found::Others(5)], "+5", 5),
            ("HED-GP  +5", vec![Found::Others(2)], "+5", 5),
        ] {
            let there = tower(&said(&[text]), &read);
            assert_eq!(there.at("HED-GP"), says, "{text}, {read:?}");
            assert_eq!(hostiles(&there), count, "{text}, {read:?}");
        }

        // Two of the same type, or the one that was reported.
        let sabre = [pilot(0, "Ana", Some("Sabre"))];
        let there = tower(&said(&["HED-GP  Cyd  Sabre"]), &sabre);
        assert_eq!(there.at("HED-GP"), "Cyd, 1 Sabre, Ana, 1 Sabre");
        assert_eq!(hostiles(&there), 2);
        let there = tower(&said(&["HED-GP  Sabre"]), &sabre);
        assert_eq!(there.at("HED-GP"), "1 Sabre, Ana");
        assert_eq!(hostiles(&there), 1);

        // They go when it's clear, also where nothing was reported, and stay
        // gone when somebody else comes.
        assert_eq!(tower(&said(&["HED-GP clr"]), &both).at("HED-GP"), "");
        let late = tower(&said(&["HED-GP clr", "HED-GP  Cyd"]), &both);
        assert_eq!(late.at("HED-GP"), "Cyd");
        // Or seen elsewhere, whoever is reported there after that.
        let gone = said(&["SV5-8N  Ana", "SV5-8N  Cyd"]);
        assert_eq!(tower(&gone, &both).at("HED-GP"), "Bob");
        // Or lost.
        let mut killed = said(&["HED-GP  Cyd"]);
        let mut kill = kill_at(120, "HED-GP");
        kill.victim = Some(crate::intel::kills::Pilot::made_up(1, "Bob"));
        killed.state.kill(&kill);
        let left = tower(&killed, &both);
        assert!(left.at("HED-GP").starts_with("Cyd, Ana, 1 Sabre, Kill"));
        // What was said before the read doesn't count for any of it.
        let mut before = Chat::default();
        before.say(90, "Scout", "SV5-8N  Ana");
        before.say(95, "Scout", "HED-GP clr");
        assert_eq!(tower(&before, &both).at("HED-GP"), "Ana, Bob");
    }

    #[test]
    fn a_wormhole_is_sure_or_only_counts_as_the_rest() {
        let says = |text: &str| {
            let mut chat = Chat::default();
            let (sense, at) = chat.say(0, "Scout", text);
            let name = |s: usize| universe().systems[s].name.clone();
            let known = chat.at("HED-GP").contains("Wormhole");
            (
                sense.wormhole_in(at).map(|(s, hole)| (name(s), hole)),
                known,
            )
        };
        let hed = |hole| Some(("HED-GP".to_string(), hole));
        assert_eq!(says("HED-GP  wh"), (hed(Hole::Open), true));
        assert_eq!(says("HED-GP  Ana  wh"), (hed(Hole::Open), true));
        assert_eq!(says("wh HED-GP to J105934"), (hed(Hole::Open), true));
        assert_eq!(says("HED-GP  wh closed"), (hed(Hole::Closed), false));
        // For minutes only.
        assert_eq!(says("HED-GP wh to 36N-HZ"), (None, true));
        assert_eq!(says("HED-GP wh anyone scanning?"), (None, true));
        assert_eq!(says("HED-GP wh clr"), (None, true));
        // Not at all.
        assert_eq!(says("J105934 wh"), (None, false));
        assert_eq!(says("HED-GP wh guys"), (None, false));
        assert_eq!(says("HED-GP wh?"), (None, false));
    }

    #[test]
    fn a_wormhole_goes_when_it_is_closed() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  wh  bubbles");
        chat.say(60, "Bob", "HED-GP wh closed");
        assert_eq!(chat.at("HED-GP"), "Bubbles");
        // Without the system, right after it.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  wh");
        let (sense, at) = chat.say(60, "Scout", "wh rolled");
        assert_eq!(at, universe().find("HED-GP"));
        assert_eq!(sense.wormhole_in(at).map(|w| w.1), Some(Hole::Closed));
        assert_eq!(chat.at("HED-GP"), "");
        // Another system was spoken of since, or it's too long ago.
        for (time, between) in [(60, Some("SV5-8N  Bob")), (600, None)] {
            let mut chat = Chat::default();
            chat.say(0, "Scout", "HED-GP  wh");
            if let Some(between) = between {
                chat.say(30, "Scout", between);
            }
            let (_, at) = chat.say(time, "Scout", "wh rolled");
            assert_eq!(at, None);
            assert_eq!(chat.at("HED-GP"), "Wormhole");
        }
    }

    #[test]
    fn forgets() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  wh");
        chat.say(60, "Scout", "HED-GP  Ana");
        chat.state.forget(30);
        assert_eq!(chat.at("HED-GP"), "Ana");
        chat.state.forget(90);
        assert!(chat.state.known().is_empty());
    }

    /// The ship remembered of a pilot, by name, and where.
    fn flew(chat: &Chat, id: u64) -> Option<(String, String, i64)> {
        let flew = chat.state.flown().get(&id)?;
        let ship = types().get(flew.ship)?.name.clone();
        let system = flew
            .system
            .map_or("nowhere".into(), |s| universe().systems[s].name.clone());
        Some((ship, system, flew.time))
    }

    fn named(ship: &str, system: &str, time: i64) -> Option<(String, String, i64)> {
        Some((ship.into(), system.into(), time))
    }

    #[test]
    fn one_pilot_and_one_ship_in_a_report_are_together() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        let known = &chat.state.known()[&universe().find("HED-GP").unwrap()];
        let endurance = types().ship("Endurance").unwrap().id;
        assert_eq!(known[0].found.flown(), Some(endurance));
        assert_eq!(flew(&chat, 0), named("Endurance", "HED-GP", 0));
        // Two of them could be anybody's, and so could one of several.
        for said in [
            "Ana  2x Endurance",
            "Ana  Bob  Endurance",
            "Ana  Endurance  Loki",
        ] {
            let mut chat = Chat::default();
            chat.say(0, "Scout", &format!("HED-GP  {said}"));
            assert!(chat.state.flown().is_empty(), "{said}");
        }
    }

    #[test]
    fn the_last_ship_outlives_a_clear_a_new_report_and_expiry() {
        // Cleared, then elsewhere: the ship is only a hint there.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(60, "Scout", "HED-GP clr");
        chat.say(120, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("SV5-8N"), "Ana");
        let known = &chat.state.known()[&universe().find("SV5-8N").unwrap()];
        assert_eq!(known[0].found.flown(), None);
        assert_eq!(flew(&chat, 0), named("Endurance", "HED-GP", 0));
        // Replaced by a newer report.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(60, "Scout", "HED-GP  Bob");
        chat.say(120, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("SV5-8N"), "Ana");
        assert_eq!(flew(&chat, 0), named("Endurance", "HED-GP", 0));
        // What's known expired.
        chat.state.forget(200);
        assert!(chat.state.known().is_empty());
        assert_eq!(flew(&chat, 0), named("Endurance", "HED-GP", 0));
        // Moved along with it, it's where she is.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(60, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Endurance");
        assert_eq!(flew(&chat, 0), named("Endurance", "SV5-8N", 0));
    }

    #[test]
    fn a_newer_ship_replaces_the_last() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(60, "Scout", "SV5-8N  Ana  Loki");
        assert_eq!(flew(&chat, 0), named("Loki", "SV5-8N", 60));
        // An answer to "ship?".
        chat.say(100, "Asker", "Ana  shiptype?");
        chat.say(110, "Scout", "sabre");
        assert_eq!(flew(&chat, 0), named("Sabre", "SV5-8N", 110));
        // A kill she was on, as late as it's heard of.
        chat.state.kill(&kill_at(200, "HED-GP"));
        assert_eq!(flew(&chat, 0), named("Sabre", "HED-GP", 200));
        let mut loki = kill_at(150, "HED-GP");
        loki.attackers[0].ship = types().ship("Loki").map(|t| t.id);
        loki.id = 8;
        chat.state.kill(&loki);
        assert_eq!(flew(&chat, 0), named("Sabre", "HED-GP", 200), "older");
    }

    #[test]
    fn a_ship_said_nowhere_is_remembered_all_the_same() {
        use crate::intel::popup::{Flies, Most, Popup, What};
        let most = Most {
            pilots: 6,
            ships: 6,
            lost: 1,
        };
        let mut chat = Chat::default();
        // Ana and her ship, with no system nor anyone named before.
        let (_, at) = chat.say(0, "Scout", "Ana  Buzzard");
        assert_eq!(at, None);
        assert!(chat.state.known().is_empty());
        assert_eq!(flew(&chat, 0), named("Buzzard", "nowhere", 0));
        chat.say(10, "Scout", "HED-GP  clr");
        chat.say(420, "Scout", "SV5-8N  Ana");
        chat.say(660, "Scout", "36N-HZ  Ana");
        assert_eq!(flew(&chat, 0), named("Buzzard", "nowhere", 0));
        let known = &chat.state.known()[&universe().find("36N-HZ").unwrap()];
        let who = crate::standings::Standings::default();
        let mut popup = Popup::new(known, most, types(), &who, |_| None);
        popup.hint(chat.state.flown());
        let buzzard = types().ship("Buzzard").unwrap().id;
        let ship = Some(Flies {
            ship: buzzard,
            last_seen: Some((0, None)),
        });
        let name = "Ana".to_string();
        assert_eq!(popup.rows[0].what, What::Pilot { id: 0, name, ship });
        // A question isn't what she flies.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "Ana  Buzzard?");
        assert_eq!(flew(&chat, 0), None);
    }

    #[test]
    fn a_report_with_no_system_goes_where_its_pilots_are() {
        let mut chat = Chat::default();
        // Ana is in HED-GP, from another channel.
        chat.say_in("other", 0, "Scout", "HED-GP  Ana");
        let (_, at) = chat.say(60, "Scout", "Ana  Buzzard");
        assert_eq!(at, universe().find("HED-GP"));
        assert_eq!(chat.at("HED-GP"), "Ana, 1 Buzzard");
        assert_eq!(flew(&chat, 0), named("Buzzard", "HED-GP", 60));
        // Both named must be there.
        chat.say_in("other", 70, "Scout", "SV5-8N  Bob");
        let (_, at) = chat.say(80, "Scout", "Ana  Bob  Sabre");
        assert_eq!(at, None);
        // One isn't known anywhere.
        let (_, at) = chat.say(90, "Scout", "Ana  Cyd");
        assert_eq!(at, None);
        // Nobody named.
        let (_, at) = chat.say(100, "Scout", "Loki");
        assert_eq!(at, None);
        // Not where she was said to be clear of.
        chat.say_in("other", 110, "Scout", "HED-GP  clr");
        let (_, at) = chat.say(120, "Scout", "Ana  Loki");
        assert_eq!(at, None);
    }

    #[test]
    fn the_channel_places_a_report_before_where_its_pilots_are() {
        let mut chat = Chat::default();
        chat.say_in("other", 0, "Scout", "HED-GP  Ana");
        // The same channel said she's in SV5-8N, a minute ago.
        chat.say(60, "Scout", "SV5-8N  Ana  Bob");
        chat.say_in("other", 70, "Scout", "HED-GP  Ana");
        let (_, at) = chat.say(80, "Scout", "Ana  Buzzard");
        assert_eq!(at, universe().find("SV5-8N"));
    }

    #[test]
    fn a_lost_ship_is_forgotten() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Cyd  Loki");
        assert_eq!(flew(&chat, 2), named("Loki", "HED-GP", 0));
        // Cyd loses a Loki to Ana.
        chat.state.kill(&kill_at(60, "HED-GP"));
        assert_eq!(flew(&chat, 2), None);
        // Not another one than hers.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Cyd  Sabre");
        chat.state.kill(&kill_at(60, "HED-GP"));
        assert_eq!(flew(&chat, 2), named("Sabre", "HED-GP", 0));
        // Nor one she was seen in since.
        let mut chat = Chat::default();
        chat.say(90, "Scout", "HED-GP  Cyd  Loki");
        chat.state.kill(&kill_at(60, "HED-GP"));
        assert_eq!(flew(&chat, 2), named("Loki", "HED-GP", 90));
    }

    #[test]
    fn the_last_ships_are_an_hours_and_so_many() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Endurance");
        chat.say(3599, "Scout", "SV5-8N  Bob");
        assert!(flew(&chat, 0).is_some());
        chat.say(3600, "Scout", "SV5-8N  Bob");
        assert_eq!(flew(&chat, 0), None);
        // As long as it's asked, from now on.
        chat.say(3700, "Scout", "HED-GP  Ana  Endurance");
        chat.state.remember_ships_for(60);
        assert!(flew(&chat, 0).is_some());
        chat.say(3760, "Scout", "SV5-8N  Bob");
        assert_eq!(flew(&chat, 0), None);
        // Or not at all.
        chat.state.remember_ships_for(0);
        chat.say(3800, "Scout", "HED-GP  Ana  Endurance");
        assert!(chat.state.flown().is_empty());
        let hed = universe().find("HED-GP").unwrap();
        assert!(
            chat.state.known()[&hed][0].found.flown().is_some(),
            "still hers"
        );

        let mut state = State::default();
        let sabre = types().ship("Sabre").unwrap().id;
        let hed = universe().find("HED-GP").unwrap();
        for id in 0..FLOWN as u64 + 10 {
            let pilot = Found::Pilot {
                id,
                name: format!("Pilot {id}"),
                ship: Some(sabre),
            };
            let said = Mention::new(Source::channel("intel"), id as i64);
            state.add(&said, hed, false, &[pilot]);
        }
        state.tidy();
        assert_eq!(state.flown().len(), FLOWN);
        assert!(!state.flown().contains_key(&9), "the oldest go");
        assert!(state.flown().contains_key(&10));
    }

    #[test]
    fn own_local_adds_and_takes_nobody_away() {
        let at = |name: &str| crate::eve_data::universe().find(name).unwrap();
        use crate::intel::own_local::{Here, Heres};
        let mut chat = Chat::default();
        chat.say(100, "Scout", "HED-GP  Ana  Sabre");
        chat.say(110, "Scout", "HED-GP  bubbles");
        chat.say(120, "Scout", "SV5-8N  Bob");
        let who = Standings::default();
        let found = |name: &str| {
            let all = chat.state.known().values().flatten();
            let mut all = all.map(|d| d.found.clone());
            let named = |f: &Found| matches!(f, Found::Pilot { name: n, .. } if n == name);
            all.find(named).unwrap()
        };
        let here = |hostiles, pilots: Vec<Found>, live| Here {
            read: 200,
            came: 190,
            hostiles,
            pilots,
            live,
        };
        let with = |known: &Known, system: &str, here: Here| {
            let heres: Heres = [(at(system), here)].into();
            with_own(known, &heres, &Sights::new(), &who, |h| h.read)
        };
        let in_hed = |known: &Known| {
            let there = known.get(&at("HED-GP")).into_iter().flatten();
            let there = there.filter(|d| d.cleared.is_none());
            let (mut pilots, mut others, mut rest) = (0, 0, 0);
            for d in there {
                match d.found {
                    Found::Pilot { .. } => pilots += 1,
                    Found::Others(n) => others += n,
                    _ => rest += 1,
                }
            }
            (pilots, others, rest)
        };
        let known = chat.state.known();
        // Ana is one of three; her ship and the bubbles stay.
        assert_eq!(
            in_hed(&with(known, "HED-GP", here(3, vec![], true))),
            (1, 2, 2)
        );
        // Fewer are seen than reported: not all may be in view.
        assert_eq!(
            in_hed(&with(known, "HED-GP", here(1, vec![], true))),
            (1, 0, 2)
        );
        // Bob is here by name, so he left where he was.
        let both = with(known, "HED-GP", here(3, vec![found("Bob")], true));
        assert_eq!(in_hed(&both), (2, 1, 2));
        assert!(!both.contains_key(&at("SV5-8N")));
        // Said to be clear since: it isn't while they're in Local.
        chat.say(210, "Scout", "HED-GP clr");
        let known = chat.state.known();
        let live = with(known, "HED-GP", here(2, vec![], true));
        assert_eq!((in_hed(&live).0, in_hed(&live).1), (0, 2));
        let left = with(known, "HED-GP", here(2, vec![], false));
        assert_eq!((in_hed(&left).0, in_hed(&left).1), (0, 0));
        // Threats says so, and when.
        let others = live[&at("HED-GP")]
            .iter()
            .find(|d| d.found == Found::Others(2));
        let mention = Mention::new(Source::Kind(IntelKind::Threats), 200);
        assert_eq!(others.unwrap().mentions, [mention]);
    }

    #[test]
    fn a_website_that_read_it_since_knows_better() {
        use crate::intel::own_local::{Here, Heres};
        use crate::intel::watched::{Read, Sight};
        let here = |live| Here {
            read: 200,
            came: 190,
            hostiles: 2,
            pilots: vec![],
            live,
        };
        let sight = Sight {
            source: "a".into(),
            name: "a".into(),
            read: Read {
                read: 205,
                found: vec![],
            },
            dark: false,
        };
        let sights: Sights = [(1, sight)].into();
        let known = |live| {
            let heres: Heres = [(1, here(live))].into();
            with_own(&Known::new(), &heres, &sights, &Standings::default(), |h| {
                h.read
            })
        };
        assert!(known(false).is_empty());
        assert_eq!(known(true)[&1][0].found, Found::Others(2));
    }
}
