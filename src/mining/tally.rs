//! What my characters mined, how fast, and an estimate of what's left of the
//! last survey scan. Only an estimate: nobody else's mining is in my logs.
//!
//! What's left is the scan less what came out of the rocks since: yield and
//! residue. What's in the holds is yield and crits.
//!
//! It's of one mining session: `super::sessions` says when another begins.

use super::log::{Line, Mined};
use super::price::Prices;
use super::site::Ledger;
use super::survey::Survey;
use crate::eve_data::{sites, types, universe};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Rates are of the last 10 minutes. Strip miners say what they got every
/// few minutes: under 5 there's no telling, unless they come at even times.
/// Then two rounds of all of them are enough, in no less than 3.
const WINDOW: i64 = 600;
const LEAST: i64 = 300;
const EARLY: i64 = 180;
/// EVE's times are in whole seconds, and a round isn't.
const ABOUT: i64 = 3;
/// Drones come and go, and not at even times.
const SHORTEST: i64 = 20;
/// A scan older than this is worth doing again.
const OLD: i64 = 3600;
const HOUR: f64 = 3600.;

/// By type.
pub type Units = BTreeMap<u32, u64>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    Yield,
    Residue,
    Crit,
}

/// Something that came out of a rock.
#[derive(Debug, Clone, PartialEq)]
pub struct Got {
    pub time: i64,
    character: String,
    pub ore: u32,
    units: u64,
    from: From,
    /// Where, by its EVE ID, if a jump said so.
    pub system: Option<u32>,
}

impl Got {
    fn can_be_in(&self, system: Option<u32>) -> bool {
        self.system.is_none() || system.is_none() || self.system == system
    }
}

#[derive(Debug, Clone, Default)]
struct Miner {
    /// What the residue that follows is of.
    ore: Option<u32>,
    /// Its first line since it last stopped, and its last.
    since: i64,
    last: i64,
    full: bool,
    system: Option<u32>,
}

/// A survey scan, whose it is and where. Kept in a file over a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scan {
    pub survey: Survey,
    /// Who copied it, if it's known.
    pub by: Option<String>,
    /// By its EVE ID.
    pub system: Option<u32>,
    /// When they left the system. What's mined from then on may be of other
    /// rocks, so the scan stays as it was.
    #[serde(default)]
    left: Option<i64>,
}

impl Scan {
    pub fn new(survey: Survey, by: Option<String>, system: Option<u32>) -> Self {
        Scan {
            survey,
            by,
            system,
            left: None,
        }
    }

    /// Whether it's of the rocks that this came from.
    fn has(&self, got: &Got) -> bool {
        self.left.is_none_or(|left| got.time < left) && self.had(got)
    }

    /// The same, also if who scanned had left by then.
    fn had(&self, got: &Got) -> bool {
        got.time > self.survey.heard
            && self.survey.ores.contains_key(&got.ore)
            && got.can_be_in(self.system)
    }
}

#[derive(Debug, Default)]
pub struct Tally {
    /// When the first ore came, and the last.
    since: Option<i64>,
    last: i64,
    all: Vec<Got>,
    /// What came just before, if they never stopped: only the pace is of it.
    just_before: Vec<Got>,
    /// When who went to which system.
    jumps: Vec<(i64, String, u32)>,
    /// When who warped with the fleet.
    warps: Vec<(i64, String)>,
    miners: BTreeMap<String, Miner>,
    /// Oldest first: what's left is of the last.
    scans: Vec<Scan>,
}

/// A scan that another took the place of, and what came out of its rocks
/// until then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub scan: Scan,
    pub gone: Units,
}

/// What's kept of a session, or of one between two breaks: a sum for each miner. Its worth is of the day
/// it's looked at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    since: Option<i64>,
    last: i64,
    pub scan: Option<Scan>,
    /// What came out of the scanned rocks.
    pub(super) gone: Units,
    /// And once who scanned had left the system.
    #[serde(default, skip_serializing_if = "Units::is_empty")]
    pub(super) later: Units,
    /// The scans before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) looks: Vec<Look>,
    /// What came out of the rocks before the first scan.
    #[serde(default, skip_serializing_if = "Units::is_empty")]
    pub(super) early: Units,
    residue: Units,
    miners: BTreeMap<String, Dug>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Dug {
    since: i64,
    last: i64,
    /// Crits too.
    units: Units,
    /// Without the first line: it was mined before it was said, so it's not
    /// of the time from then on.
    paced: Units,
}

/// An amount of ore. Of several, some may have no price.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Amount {
    pub m3: f64,
    /// Of those with a price, by EVE's average prices.
    pub isk: f64,
    /// Those without one, and how much of `m3` they are.
    pub unpriced: BTreeMap<u32, f64>,
}

impl Amount {
    fn add(&mut self, ore: u32, units: u64, prices: Prices) {
        let m3 = units as f64 * types().get(ore).map_or(0., |t| t.volume);
        self.m3 += m3;
        match prices.worth(ore) {
            Some(worth) => self.isk += m3 * worth.each_m3,
            None if m3 > 0. => *self.unpriced.entry(ore).or_default() += m3,
            None => {}
        }
    }

    pub fn of<'a>(units: impl IntoIterator<Item = (&'a u32, &'a u64)>, prices: Prices) -> Self {
        let mut amount = Amount::default();
        for (ore, units) in units {
            amount.add(*ore, *units, prices);
        }
        amount
    }
}

/// In an hour, at the pace of the last minutes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rate {
    pub m3: f64,
    pub isk: f64,
    /// Of the first minutes only.
    pub is_early: bool,
}

/// What a rate is counted from: what came after the first time and up to the
/// second.
#[derive(Debug, Clone, Copy)]
struct Span {
    from: i64,
    until: i64,
    secs: i64,
    is_early: bool,
}

/// How long a miner's modules take, if all of `times` that something came
/// repeat like that, twice or more.
fn round_of(times: &[i64]) -> Option<i64> {
    let (first, last) = (*times.first()?, *times.last()?);
    let is_one = |time: i64| times.iter().any(|t| (t - time).abs() <= ABOUT);
    let rounds = times.iter().map(|time| time - first);
    let mut rounds = rounds.filter(|round| *round >= SHORTEST && last - first >= 2 * round - ABOUT);
    rounds.find(|round| {
        times.iter().all(|t| {
            (t - first < round - ABOUT || is_one(t - round))
                && (last - t < round + ABOUT || is_one(t + round))
        })
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mining {
    pub name: String,
    /// None in its first minutes, and once it stopped.
    pub rate: Option<Rate>,
    /// How many seconds until there's one, at most.
    pub rate_in: Option<i64>,
    /// This session, crits too.
    pub gathered: Amount,
    /// It got something in the last minutes.
    pub is_mining: bool,
    /// Its hold was full, and it neither mined nor compressed since.
    pub full: bool,
    /// It will be soon, as far as that's known.
    pub nearly_full: bool,
}

impl Mining {
    /// Whether there's something to say of it now, not only of earlier.
    pub fn is_active(&self) -> bool {
        self.is_mining || self.full
    }
}

/// What's left of one ore of the scan, in m³.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rest {
    pub ore: u32,
    pub at_first: f64,
    pub left: f64,
    /// None without a price.
    pub isk: Option<f64>,
    /// What others mined of it, up to the last scan.
    pub others: f64,
}

/// Why the scan may not be of the rocks they're at now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Who scanned or mined it warped with the fleet.
    Warped,
    /// This was mined since, and isn't in it.
    New(u32),
}

/// What a full site holds, of the ores whose amounts are known.
#[derive(Debug, Clone, PartialEq)]
pub struct Worth {
    pub amount: Amount,
    /// It may have more.
    pub at_least: bool,
}

/// An estimate, always.
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    /// When the scan was copied, in Unix time.
    pub scanned: i64,
    /// The first of the site.
    pub first: i64,
    pub is_old: bool,
    /// Who scanned left the system: it's as it was then.
    pub moved: bool,
    pub at_first: f64,
    pub left: Amount,
    /// What others mined up to the last scan. None with only one, unless
    /// it's counted from a full site.
    pub others: Option<Amount>,
    /// What the site held when it was full, if `at_first` is of that.
    pub full: Option<Worth>,
    /// What's worth most first, and those without a price last.
    pub ores: Vec<Rest>,
    /// The numbers stay as they are.
    pub again: Option<Again>,
    /// Until there's nothing, in seconds. None if nobody mines it.
    pub time: Option<i64>,
    /// Ores that are there, but not how much.
    pub closed: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// When this session's first ore came. None before.
    pub since: Option<i64>,
    /// How long nobody mined in between, in seconds.
    pub breaks: i64,
    /// In the holds: crits too.
    pub gathered: Amount,
    /// The same by ore.
    pub by_ore: BTreeMap<u32, Amount>,
    pub residue: f64,
    /// Of all whose rate is known.
    pub rate: Option<Rate>,
    /// All of this session, also those who stopped.
    pub miners: Vec<Mining>,
    pub left: Option<Left>,
}

impl Tally {
    /// Another session: only where they are goes on, and unless they were
    /// `away`, whose hold is full.
    pub fn next(&mut self, away: bool) {
        let mut miners = std::mem::take(&mut self.miners);
        for miner in miners.values_mut() {
            *miner = Miner {
                ore: miner.ore,
                full: miner.full && !away,
                system: miner.system,
                ..Miner::default()
            };
        }
        *self = Tally {
            miners,
            ..Tally::default()
        };
    }

    /// Another stretch of the same session, while they go on.
    pub fn cut(&mut self) {
        let mut just_before = std::mem::take(&mut self.just_before);
        just_before.append(&mut self.all);
        just_before.retain(|got| self.last - got.time <= WINDOW);
        *self = Tally {
            miners: std::mem::take(&mut self.miners),
            just_before,
            ..Tally::default()
        };
    }

    /// Nothing was mined yet, only scanned.
    pub fn of(scans: Vec<Scan>) -> Self {
        Tally {
            scans,
            ..Tally::default()
        }
    }

    /// What a line of the logs says. Ore isn't in the sums before
    /// [`Tally::got`]: it may be of another session.
    pub fn heard(&mut self, mined: &Mined) -> Option<Got> {
        let Mined {
            time,
            character,
            line,
        } = mined;
        let (from, name, units) = match line {
            Line::Yield { ore, units } => (From::Yield, Some(ore), *units),
            Line::Crit { ore, units } => (From::Crit, Some(ore), *units),
            Line::Residue { units } => (From::Residue, None, *units),
            Line::HoldFull => {
                self.miners.entry(character.clone()).or_default().full = true;
                return None;
            }
            Line::Compressed { by, .. } => {
                // A pilot who used my compression may be mine too.
                let who = by.as_ref().unwrap_or(character);
                if let Some(miner) = self.miners.get_mut(who) {
                    miner.full = false;
                }
                return None;
            }
            // The holds and the sessions look at those.
            Line::Unloaded { .. } => return None,
            Line::Warped => {
                self.warps.push((*time, character.clone()));
                return None;
            }
            Line::Jumped { to } => {
                if let Some(to) = universe().find(to) {
                    self.moved(character, universe().systems[to].id, *time);
                }
                return None;
            }
        };
        let miner = self.miners.entry(character.clone()).or_default();
        if let Some(name) = name {
            miner.ore = sites().ore(name);
        }
        Some(Got {
            time: *time,
            character: character.clone(),
            // None is something new in the game that our data doesn't have.
            ore: miner.ore?,
            units,
            from,
            system: miner.system,
        })
    }

    pub fn got(&mut self, got: Got) {
        let miner = self.miners.entry(got.character.clone()).or_default();
        if miner.since == 0 || got.time - miner.last > WINDOW {
            miner.since = got.time;
        }
        miner.last = got.time;
        miner.full = false;
        self.since.get_or_insert(got.time);
        self.last = self.last.max(got.time);
        self.all.push(got);
    }

    /// Where my characters are at `now`, by the systems' EVE IDs: a bridge or
    /// a wormhole isn't in the game logs.
    pub fn at(&mut self, positions: &[(String, u32)], now: i64) {
        for (who, system) in positions {
            if self.miners.get(who).and_then(|m| m.system) != Some(*system) {
                self.moved(who, *system, now);
            }
        }
    }

    fn moved(&mut self, who: &str, to: u32, time: i64) {
        self.miners.entry(who.to_string()).or_default().system = Some(to);
        self.jumps.push((time, who.to_string(), to));
        self.look_who_left();
    }

    /// Whether the scan is `who`'s: of any of those who mine it, if it isn't
    /// known who copied it.
    fn is_theirs(&self, scan: &Scan, who: &str) -> bool {
        match &scan.by {
            Some(by) => by == who,
            None => self.has_mined(scan, who),
        }
    }

    fn has_mined(&self, scan: &Scan, who: &str) -> bool {
        (self.all.iter()).any(|got| got.character == who && scan.has(got))
    }

    fn again_why(&self, scan: &Scan) -> Option<Again> {
        let heard = scan.survey.heard;
        if scan.left.is_some() {
            return None;
        }
        let elsewhere = |got: &&Got| {
            let there = scan.system.is_none() || got.system.is_none() || scan.system == got.system;
            got.time > heard && there && !scan.survey.ores.contains_key(&got.ore)
        };
        if let Some(got) = self.all.iter().rev().find(elsewhere) {
            return Some(Again::New(got.ore));
        }
        let mut warps = self.warps.iter().filter(|(at, _)| *at > heard);
        let theirs = |who: &str| self.is_theirs(scan, who) || self.has_mined(scan, who);
        warps.any(|(_, who)| theirs(who)).then_some(Again::Warped)
    }

    /// When something was last mined or scanned, 0 if nothing was.
    pub fn active(&self) -> i64 {
        let scanned = self.scan().map_or(0, |s| s.survey.heard);
        self.last.max(scanned)
    }

    /// Whether who scanned is still there: see [`Tally::is_theirs`].
    fn look_who_left(&mut self) {
        let Some(scan) = self.scan().filter(|s| s.left.is_none()) else {
            return;
        };
        let left = self.jumps.iter().find(|(time, who, to)| {
            *time > scan.survey.heard && scan.system != Some(*to) && self.is_theirs(scan, who)
        });
        let left = left.map(|(time, ..)| *time);
        if let Some(scan) = self.scans.last_mut() {
            scan.left = left;
        }
    }

    /// What's left is of this one from now on.
    pub fn scanned(&mut self, scan: Scan) {
        if let Some(before) = self.scans.last_mut() {
            before.survey.each.clear();
        }
        self.scans.push(scan);
        self.look_who_left();
    }

    pub fn scan(&self) -> Option<&Scan> {
        self.scans.last()
    }

    /// What `who`'s pace is counted from. None if it's too early to tell.
    fn span(&self, who: &str, miner: &Miner, now: i64) -> Option<Span> {
        let took = now - miner.since;
        if took >= LEAST {
            let secs = took.min(WINDOW);
            // What the first line of all says was mined before it.
            let from = now - secs;
            return Some(Span {
                from,
                until: now,
                secs,
                is_early: false,
            });
        }
        let all = self.just_before.iter().chain(&self.all);
        let theirs = all.filter(|got| got.character == who && got.time >= miner.since);
        let came = theirs.filter(|got| got.from == From::Yield);
        let times: Vec<i64> = came.map(|got| got.time).collect();
        let round = round_of(&times).filter(|_| took >= EARLY)?;
        // Of whole rounds. In the first, all of them said what was before.
        let secs = (miner.last - miner.since + ABOUT) / round * round;
        Some(Span {
            from: miner.since + ABOUT,
            until: miner.since + secs + ABOUT,
            secs,
            is_early: true,
        })
    }

    pub fn summary(&self, now: i64, prices: Prices) -> Summary {
        let spans = self.miners.iter();
        let spans = spans.filter_map(|(who, miner)| Some((who, self.span(who, miner, now)?)));
        let spans: HashMap<&String, Span> = spans.collect();
        let recent = |got: &&Got| {
            let of = spans.get(&got.character);
            of.is_some_and(|span| got.time > span.from && got.time <= span.until)
        };
        let per_second = |who: &String| spans.get(who).map(|span| 1. / span.secs as f64);
        let mut gathered = Amount::default();
        let mut by_ore: BTreeMap<u32, Amount> = BTreeMap::new();
        let mut by_miner: HashMap<&String, Amount> = HashMap::new();
        let mut residue = 0.;
        for got in &self.all {
            if got.from == From::Residue {
                residue += m3(got.ore, got.units);
                continue;
            }
            let ore = by_ore.entry(got.ore).or_default();
            let miner = by_miner.entry(&got.character).or_default();
            for amount in [&mut gathered, ore, miner] {
                amount.add(got.ore, got.units, prices);
            }
        }
        let miners: Vec<Mining> = (self.miners.iter())
            .map(|(name, miner)| {
                let is_mining = miner.last > 0 && now - miner.last <= WINDOW;
                let rate = per_second(name).filter(|_| is_mining).map(|each| {
                    let mut got = Amount::default();
                    let all = self.just_before.iter().chain(&self.all).filter(recent);
                    let all = all.filter(|g| g.character == *name && g.from != From::Residue);
                    for g in all {
                        got.add(g.ore, g.units, prices);
                    }
                    Rate {
                        m3: got.m3 * each * HOUR,
                        isk: got.isk * each * HOUR,
                        is_early: spans.get(name).is_some_and(|span| span.is_early),
                    }
                });
                let waits = is_mining && rate.is_none();
                Mining {
                    name: name.clone(),
                    rate,
                    rate_in: waits.then(|| LEAST - (now - miner.since)),
                    gathered: by_miner.remove(name).unwrap_or_default(),
                    is_mining,
                    full: miner.full,
                    nearly_full: false,
                }
            })
            .filter(|m| m.is_active() || m.gathered.m3 > 0.)
            .collect();
        let rates = miners.iter().filter_map(|m| m.rate);
        let rate = rates.reduce(|a, b| Rate {
            m3: a.m3 + b.m3,
            isk: a.isk + b.isk,
            is_early: a.is_early || b.is_early,
        });
        let kept = [self.kept(None)];
        let left = self.scan().zip(Ledger::of(&kept).left(prices));
        let left = left.map(|(scan, left)| {
            // How fast the rocks shrink: residue too, crits not.
            let shrinks = self.all.iter().filter(recent);
            let shrinks = shrinks.filter(|g| g.from != From::Crit && scan.has(g));
            let shrinks: f64 = shrinks
                .filter_map(|g| {
                    let each = per_second(&g.character)?;
                    Some(m3(g.ore, g.units) * each)
                })
                .sum();
            Left {
                is_old: scan.left.is_some() || now - scan.survey.heard > OLD,
                moved: scan.left.is_some(),
                time: (shrinks > 0. && scan.left.is_none())
                    .then_some((left.left.m3 / shrinks) as i64),
                again: self.again_why(scan),
                ..left
            }
        });
        Summary {
            since: self.since,
            breaks: 0,
            gathered,
            by_ore,
            residue,
            rate,
            miners,
            left,
        }
    }

    /// What came out of the rocks, of what `is` one.
    fn gone(&self, is: impl Fn(&Got) -> bool) -> Units {
        let mut gone = Units::new();
        let all = self.all.iter().filter(|got| got.from != From::Crit);
        for got in all.filter(|got| is(got)) {
            *gone.entry(got.ore).or_default() += got.units;
        }
        gone
    }

    /// As it is now, to keep. `place` is the session's system.
    pub fn kept(&self, place: Option<u32>) -> Kept {
        let next = self.scans.iter().skip(1);
        let looks = self.scans.iter().zip(next).map(|(scan, next)| Look {
            scan: scan.clone(),
            gone: self.gone(|got| scan.had(got) && got.time <= next.survey.heard),
        });
        let first = self.scans.first().map_or(i64::MAX, |s| s.survey.heard);
        let last = self.scan();
        let mut kept = Kept {
            since: self.since,
            last: self.last,
            scan: last.cloned(),
            gone: last.map_or(Units::new(), |scan| self.gone(|got| scan.has(got))),
            later: last.map_or(Units::new(), |scan| {
                self.gone(|got| scan.had(got) && !scan.has(got))
            }),
            looks: looks.collect(),
            early: self.gone(|got| got.time <= first && got.can_be_in(place)),
            ..Kept::default()
        };
        for got in &self.all {
            if got.from == From::Residue {
                *kept.residue.entry(got.ore).or_default() += got.units;
                continue;
            }
            let first = || Dug {
                since: got.time,
                ..Dug::default()
            };
            let dug = kept.miners.entry(got.character.clone());
            let dug = dug.or_insert_with(first);
            dug.last = got.time;
            *dug.units.entry(got.ore).or_default() += got.units;
            if got.time > dug.since {
                *dug.paced.entry(got.ore).or_default() += got.units;
            }
        }
        kept
    }
}

impl Kept {
    /// See [`Tally::scanned`].
    pub fn scanned(&mut self, scan: Scan) {
        let mut gone = std::mem::take(&mut self.gone);
        for (ore, units) in std::mem::take(&mut self.later) {
            *gone.entry(ore).or_default() += units;
        }
        if let Some(mut before) = self.scan.replace(scan) {
            before.survey.each.clear();
            self.looks.push(Look { scan: before, gone });
        }
    }

    /// The scans before the last.
    pub fn looks(&self) -> &[Look] {
        &self.looks
    }

    /// When something first happened in it.
    pub fn began(&self) -> i64 {
        let look = self.looks.first().map(|look| &look.scan);
        let scanned = look.or(self.scan.as_ref()).map(|s| s.survey.heard);
        self.since.into_iter().chain(scanned).min().unwrap_or(0)
    }

    /// Its scans, oldest first.
    pub fn scans(&self) -> Vec<Scan> {
        let looks = self.looks.iter().map(|look| &look.scan);
        looks.chain(&self.scan).cloned().collect()
    }

    /// See [`Tally::active`].
    pub fn active(&self) -> i64 {
        let scanned = self.scan.as_ref().map_or(0, |s| s.survey.heard);
        self.last.max(scanned)
    }

    /// When its first ore came, and its last.
    pub fn mined(&self) -> Option<(i64, i64)> {
        self.since.map(|since| (since, self.last))
    }
}

/// All these together, as they were at their end: nothing in it asks for
/// anything. The paces are of the time from the first ore to the last,
/// without the breaks between them.
pub fn sum_up(all: &[Kept], prices: Prices) -> Summary {
    let pace = |paced: &Units, took: i64| {
        let amount = Amount::of(paced, prices);
        (took >= LEAST).then_some(Rate {
            m3: amount.m3 / took as f64 * HOUR,
            isk: amount.isk / took as f64 * HOUR,
            is_early: false,
        })
    };
    let add = |sum: &mut Units, of: &Units| {
        for (ore, units) in of {
            *sum.entry(*ore).or_default() += units;
        }
    };
    let (mut units, mut paced, mut residue) = (Units::new(), Units::new(), Units::new());
    let mut miners: BTreeMap<&String, (Units, Units, i64)> = BTreeMap::new();
    let (mut took, mut breaks, mut last) = (0, 0, None::<i64>);
    for kept in all {
        add(&mut residue, &kept.residue);
        if let Some((from, until)) = kept.mined() {
            took += until - from;
            breaks += last.map_or(0, |last| (from - last).max(0));
            last = Some(until);
        }
        for (name, dug) in &kept.miners {
            add(&mut units, &dug.units);
            add(&mut paced, &dug.paced);
            let miner = miners.entry(name).or_default();
            add(&mut miner.0, &dug.units);
            add(&mut miner.1, &dug.paced);
            miner.2 += dug.last - dug.since;
        }
    }
    let miners = miners
        .into_iter()
        .map(|(name, (units, paced, took))| Mining {
            name: name.clone(),
            rate: pace(&paced, took),
            rate_in: None,
            gathered: Amount::of(&units, prices),
            is_mining: false,
            full: false,
            nearly_full: false,
        });
    Summary {
        since: all.iter().find_map(|kept| kept.since),
        breaks,
        gathered: Amount::of(&units, prices),
        by_ore: (units.iter())
            .map(|one| (*one.0, Amount::of([one], prices)))
            .collect(),
        residue: volume(&residue),
        rate: pace(&paced, took),
        miners: miners.collect(),
        left: Ledger::of(all).left(prices),
    }
}

pub fn m3(ore: u32, units: u64) -> f64 {
    units as f64 * types().get(ore).map_or(0., |t| t.volume)
}

pub fn volume(units: &Units) -> f64 {
    units.iter().map(|(ore, n)| m3(*ore, *n)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    const START: i64 = 1_800_000_000;

    fn ore(name: &str) -> u32 {
        sites().ore(name).unwrap()
    }

    fn system(name: &str) -> u32 {
        universe().systems[universe().find(name).unwrap()].id
    }

    fn to(name: &str) -> Line {
        Line::Jumped { to: name.into() }
    }

    /// Veldspar is 0.1 m³, Mercoxit 40.
    fn prices() -> Prices<'static> {
        static EACH: LazyLock<HashMap<u32, f64>> =
            LazyLock::new(|| [(ore("Veldspar"), 10.)].into());
        Prices {
            each: &EACH,
            terms: Default::default(),
        }
    }

    fn mined(tally: &mut Tally, at: i64, who: &str, line: Line) {
        let got = tally.heard(&Mined {
            time: START + at,
            character: who.into(),
            line,
        });
        got.into_iter().for_each(|got| tally.got(got));
    }

    fn yields(ore: &str, units: u64) -> Line {
        let ore = ore.into();
        Line::Yield { ore, units }
    }

    fn scan(at: i64, ores: &[(&str, u64)]) -> Scan {
        let survey = Survey {
            heard: START + at,
            ores: ores.iter().map(|(name, n)| (ore(name), *n)).collect(),
            rocks: ores.len(),
            each: Vec::new(),
            closed: Vec::new(),
        };
        Scan::new(survey, Some("Ana".into()), Some(system("HED-GP")))
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.), "{a} is not {b}");
    }

    #[test]
    fn a_first_pace_after_whole_rounds() {
        let mut t = Tally::default();
        // Two modules, a round each 60 s. 3,000 units of 0.1 m³ in each.
        for round in 0..4 {
            mined(&mut t, round * 60, "Ana", yields("Veldspar", 1_000));
            mined(&mut t, round * 60 + 20, "Ana", yields("Veldspar", 2_000));
            // And one whose drones come as they like.
            mined(&mut t, round * round * 21, "Ben", yields("Veldspar", 100));
        }
        let miners = |now| t.summary(START + now, prices()).miners;
        let early = miners(100);
        assert_eq!((early[0].rate, early[0].rate_in), (None, Some(200)));
        let all = miners(215);
        let rate = all[0].rate.unwrap();
        assert!(rate.is_early && all[0].rate_in.is_none());
        near(rate.m3, 300. * 60.);
        assert_eq!((all[1].rate, all[1].rate_in), (None, Some(85)));
        assert!(t.summary(START + 215, prices()).rate.unwrap().is_early);
        assert!(miners(310).iter().all(|m| !m.rate.unwrap().is_early));
        // None of it comes once they stopped.
        assert!(miners(1_000)
            .iter()
            .all(|m| m.rate.is_none() && m.rate_in.is_none()));
    }

    #[test]
    fn rounds_are_told_by_when_something_came() {
        assert_eq!(round_of(&[0, 1, 63, 64, 126, 127]), Some(63));
        assert_eq!(round_of(&[0, 1, 63, 64]), None, "one round isn't enough");
        assert_eq!(round_of(&[0, 40, 95, 180]), None);
        assert_eq!(round_of(&[]), None);
    }

    #[test]
    fn left_and_gathered() {
        let mut t = Tally::default();
        mined(&mut t, 0, "Ana", yields("Veldspar", 1_000));
        t.scanned(scan(10, &[("Veldspar", 100_000)]));
        mined(&mut t, 60, "Ana", yields("Veldspar", 1_000));
        mined(&mut t, 60, "Ana", Line::Residue { units: 200 });
        let crit = Line::Crit {
            ore: "Veldspar".into(),
            units: 500,
        };
        mined(&mut t, 60, "Ana", crit);
        // Not one of the scanned rocks.
        mined(&mut t, 61, "Ben", yields("Mercoxit", 10));
        mined(&mut t, 61, "Ben", Line::Residue { units: 5 });
        let s = t.summary(START + 70, prices());
        // 2,500 of Veldspar, 10 of Mercoxit.
        near(s.gathered.m3, 250. + 400.);
        near(s.gathered.isk, 25_000.);
        assert_eq!(
            s.gathered.unpriced,
            BTreeMap::from([(ore("Mercoxit"), 400.)])
        );
        near(s.residue, 20. + 200.);
        let left = s.left.unwrap();
        near(left.at_first, 10_000.);
        near(left.left.m3, 9_880.);
        near(left.left.isk, 988_000.);
        assert_eq!(left.again, Some(Again::New(ore("Mercoxit"))));
        assert_eq!((left.time, left.is_old), (None, false));
        assert_eq!(s.rate, None, "too early to say");
    }

    #[test]
    fn rates_and_time_left() {
        let mut t = Tally::default();
        t.scanned(scan(-1, &[("Veldspar", 1_000_000)]));
        // 1,000 a minute, and 500 lost.
        for minute in 0..=20 {
            mined(&mut t, minute * 60, "Ana", yields("Veldspar", 1_000));
            mined(&mut t, minute * 60, "Ana", Line::Residue { units: 500 });
        }
        let s = t.summary(START + 1_200, prices());
        let rate = s.rate.unwrap();
        near(rate.m3, 6_000.);
        near(rate.isk, 600_000.);
        // 968,500 units, at 1,500 a minute.
        assert_eq!(s.left.unwrap().time, Some(968_500 / 25));
        // Then nobody mines.
        let s = t.summary(START + 1_200 + WINDOW + 1, prices());
        assert_eq!((s.rate, s.miners[0].is_active()), (None, false));
        near(s.miners[0].gathered.m3, 2_100.);
        assert_eq!(s.left.unwrap().time, None);
    }

    #[test]
    fn rates_of_those_who_join_and_stop() {
        let mut t = Tally::default();
        for minute in 0..=20 {
            mined(&mut t, minute * 60, "Ana", yields("Veldspar", 1_000));
            if minute >= 14 {
                mined(&mut t, minute * 60, "Ben", yields("Veldspar", 2_000));
            }
            if minute >= 18 {
                mined(&mut t, minute * 60, "Cyd", yields("Veldspar", 9_000));
            }
        }
        let s = t.summary(START + 1_200, prices());
        // Ben's six minutes count as six, and Cyd's two not yet.
        near(s.miners[0].rate.unwrap().m3, 6_000.);
        near(s.miners[1].rate.unwrap().m3, 12_000.);
        assert_eq!(s.miners[2].rate, None);
        near(s.rate.unwrap().m3, 18_000.);
    }

    #[test]
    fn a_new_scan_replaces_the_old_one() {
        let mut t = Tally::default();
        t.scanned(scan(0, &[("Veldspar", 100_000)]));
        mined(&mut t, 60, "Ana", yields("Veldspar", 1_000));
        mined(&mut t, 200, "Ana", yields("Veldspar", 3_000));
        // Copied before the last line, which was quicker.
        t.scanned(scan(100, &[("Veldspar", 50_000)]));
        let left = t.summary(START + 210, prices()).left.unwrap();
        near(left.left.m3, 4_700.);
        assert_eq!(left.scanned, START + 100);
        assert!(t.summary(START + 3_701, prices()).left.unwrap().is_old);
    }

    #[test]
    fn each_ore_what_is_worth_most_first() {
        let mut t = Tally::default();
        // 400, 1,000 and 100 m³.
        let ores = [("Mercoxit", 10), ("Veldspar", 10_000), ("Scordite", 1_000)];
        t.scanned(scan(0, &ores));
        mined(&mut t, 60, "Ana", yields("Veldspar", 7_500));
        let rows = |prices| t.summary(START + 70, prices).left.unwrap().ores;
        let all = rows(prices());
        let names = ["Veldspar", "Mercoxit", "Scordite"].map(ore);
        assert_eq!(all.iter().map(|r| r.ore).collect::<Vec<_>>(), names);
        near(all[0].left, 250.);
        near(all[0].at_first, 1_000.);
        near(all[0].isk.unwrap(), 25_000.);
        assert_eq!(all[1].isk, None);
        // Without any price, the most first.
        assert_eq!(
            rows(Prices {
                each: &HashMap::new(),
                ..prices()
            })[0]
                .ore,
            ore("Mercoxit")
        );
    }

    #[test]
    fn a_fleet_warp_asks_for_another_scan() {
        let again = |t: &Tally| t.summary(START + 600, prices()).left.unwrap().again;
        let mut t = Tally::default();
        mined(&mut t, -5, "Ana", Line::Warped);
        t.scanned(scan(0, &[("Veldspar", 100_000)]));
        mined(&mut t, 10, "Dan", Line::Warped);
        assert_eq!(again(&t), None, "before it, or somebody else");
        mined(&mut t, 20, "Ben", yields("Veldspar", 1_000));
        mined(&mut t, 30, "Ben", Line::Warped);
        assert_eq!(again(&t), Some(Again::Warped));
        t.scanned(scan(40, &[("Veldspar", 90_000)]));
        assert_eq!(again(&t), None);
        mined(&mut t, 50, "Ana", Line::Warped);
        assert_eq!(again(&t), Some(Again::Warped));
        // Then it's an old one, which says enough.
        mined(&mut t, 60, "Ana", to("Jita"));
        assert_eq!(again(&t), None);
    }

    #[test]
    fn never_less_than_nothing() {
        let mut t = Tally::default();
        t.scanned(scan(0, &[("Veldspar", 100), ("Mercoxit", 1)]));
        mined(&mut t, 60, "Ana", yields("Veldspar", 1_000));
        near(t.summary(START + 70, prices()).left.unwrap().left.m3, 40.);
    }

    #[test]
    fn full_until_it_mines_or_compresses() {
        let full = |t: &Tally, who: &str| {
            let s = t.summary(START + 90, prices());
            s.miners.iter().any(|m| m.name == who && m.full)
        };
        let by = |by: Option<&str>| Line::Compressed {
            by: by.map(str::to_string),
            ore: "Veldspar".into(),
            units: 100,
        };
        let mut t = Tally::default();
        for who in ["Ana", "Ben", "Cyd"] {
            mined(&mut t, 60, who, yields("Veldspar", 100));
            mined(&mut t, 60, who, Line::HoldFull);
            assert!(full(&t, who));
        }
        mined(&mut t, 70, "Ana", yields("Veldspar", 100));
        mined(&mut t, 70, "Ben", by(None));
        // Mia is the one who compresses for others.
        mined(&mut t, 70, "Mia", by(Some("Cyd")));
        assert!(["Ana", "Ben", "Cyd"].iter().all(|who| !full(&t, who)));
    }

    #[test]
    fn residue_of_an_unknown_ore_is_not_of_the_one_before() {
        let mut t = Tally::default();
        mined(&mut t, 0, "Ana", yields("Veldspar", 1_000));
        mined(&mut t, 1, "Ana", yields("Newore", 1_000));
        mined(&mut t, 1, "Ana", Line::Residue { units: 500 });
        near(t.summary(START + 2, prices()).residue, 0.);
    }

    #[test]
    fn a_scan_stays_as_it_was_once_they_left() {
        let left = |t: &Tally| t.summary(START + 600, prices()).left.unwrap();
        let mut t = Tally::default();
        mined(&mut t, 0, "Ana", to("HED-GP"));
        mined(&mut t, 0, "Ben", to("HED-GP"));
        t.scanned(scan(1, &[("Veldspar", 100_000)]));
        mined(&mut t, 60, "Ben", yields("Veldspar", 1_000));
        // Somebody else leaves: what they mine there isn't of the scan.
        mined(&mut t, 70, "Ben", to("Jita"));
        mined(&mut t, 80, "Ben", yields("Veldspar", 1_000));
        mined(&mut t, 90, "Ana", yields("Veldspar", 1_000));
        near(left(&t).left.m3, 9_800.);
        assert!(!left(&t).is_old && !left(&t).moved);
        mined(&mut t, 100, "Ana", to("Jita"));
        mined(&mut t, 110, "Ana", to("HED-GP"));
        mined(&mut t, 120, "Ana", yields("Veldspar", 1_000));
        near(left(&t).left.m3, 9_800.);
        assert!(left(&t).is_old && left(&t).moved && left(&t).time.is_none());
    }

    #[test]
    fn a_bridge_is_seen_too() {
        let mut t = Tally::default();
        t.scanned(scan(0, &[("Veldspar", 100_000)]));
        let at = |name: &str| [("Ana".to_string(), system(name))];
        t.at(&at("HED-GP"), START + 5);
        assert!(!t.summary(START + 6, prices()).left.unwrap().moved);
        t.at(&at("Jita"), START + 7);
        assert!(t.summary(START + 8, prices()).left.unwrap().moved);
    }
}
