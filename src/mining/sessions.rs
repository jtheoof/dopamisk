//! Mining sessions: the one that goes on, whose numbers are the tally's, and
//! those before it, as they were at their end. The Mining window has a tab
//! for each.
//!
//! One begins with a survey scan or the first ore, also from the logs of
//! while Dopamisk was closed, or by hand, and ends an hour after the last of
//! these, with a scan of another site (`super::site`), or by hand. A scan of
//! a site that has one goes on with that, however long ago it was. Its lines
//! are never counted again: what the player closed doesn't come back when
//! the logs are read once more.

use super::copied::Near;
use super::log::{Line, Mined};
use super::names::{self, Title};
use super::price::{Prices, Terms};
use super::site::{Ledger, Stretches, Verdict};
use super::tally::{Kept, Left, Scan, Summary, Tally, Units};
use super::whole::Whole;
use crate::clock::LocalTime;
use crate::eve_data::contents::Full;
use crate::eve_data::{contents, sites, types, universe};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::Path;

/// After such a break it's another one.
pub const BREAK: i64 = 3600;
/// It may be this long if somebody unloaded in a station meanwhile: they flew
/// there and come back.
const TRIP: i64 = 4 * BREAK;
/// Kept, with the one that goes on; the oldest goes when another comes.
const MOST: usize = 8;
/// How long the Probe Scanner says where they are.
const LATELY: i64 = 1800;

/// A survey scan and a copy of the Probe Scanner this close together are of
/// the same site: it takes longer to go to another and scan there.
const AT_ONCE: i64 = 120;
/// Without a sign that it's the same site, one of longer ago isn't asked of.
const DAY: i64 = 86_400;
/// How long it's said what was done by itself.
const SAID: i64 = 600;
/// Of the file: 1 has all of a site's scans.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Label {
    id: u64,
    /// When something first happened in it. None before.
    began: Option<i64>,
    /// Where, by its EVE ID, if it's known.
    place: Option<u32>,
    /// What its ore is sold at.
    #[serde(default, skip_serializing_if = "Terms::is_usual")]
    terms: Terms,
    /// The site, if the Probe Scanner told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<Near>,
    /// What kind it is, if its ores alone say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    /// As the player typed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// From New Session: it's not of one before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    by_hand: bool,
    /// From this stretch on it may be another site: the player is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asks: Option<usize>,
    /// The player doesn't want its scan kept as a full site's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    declined: bool,
}

/// What's said of a session in its tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// Whether it's the same site.
    Asks,
    /// It is, by so many rocks nobody touched. What others mined since the
    /// scan then.
    Again {
        rocks: usize,
        others: Units,
        since: i64,
    },
    /// It was made of what came from then on. It can be undone.
    Split { since: i64 },
}

/// A scan from before the player mined anything there: it may be of a full
/// site.
#[derive(Debug, Clone, PartialEq)]
pub struct Fresh {
    pub scan: Scan,
    /// None if nobody told.
    pub site: Option<String>,
    /// In the Probe Scanner, or nothing.
    pub id: String,
    /// Nothing was mined since either.
    pub is_still: bool,
    pub is_declined: bool,
}

/// Where a pilot was when the Probe Scanner was copied.
#[derive(Debug)]
struct Here {
    site: Near,
    system: u32,
    heard: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Session {
    label: Label,
    /// The stretches before the last one, oldest first: a break, or a doubt
    /// whether it's the same site, is between two.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    before: Vec<Kept>,
    kept: Kept,
}

impl Session {
    fn all(&self) -> Vec<Kept> {
        self.before.iter().chain([&self.kept]).cloned().collect()
    }

    /// One from before its ores could say what kind it is.
    fn find_kind(mut self) -> Self {
        if self.label.kind.is_none() {
            let scans = self.before.iter().chain([&self.kept]);
            let mut scans = scans.filter_map(|kept| kept.scan.as_ref());
            self.label.kind = scans.find_map(kind_of);
        }
        self
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    next_id: u64,
    until: i64,
    /// See [`Sessions::unloaded`].
    unloaded: i64,
    past: Vec<Session>,
    now: Option<Session>,
}

#[derive(Debug, Default)]
pub struct Sessions {
    /// Of the one that goes on.
    pub tally: Tally,
    now: Option<Label>,
    /// Its stretches before the tally's.
    before: Vec<Kept>,
    /// In place of the tally: from the file, before the logs were read, or
    /// if they don't have it any more.
    resting: Option<Kept>,
    /// Those that ended, oldest first.
    past: Vec<Session>,
    /// What the logs say up to then is of one that ended or was closed.
    until: i64,
    /// Up to then nothing in the logs begins another: it was looked at when it
    /// happened.
    settled: i64,
    /// When somebody last unloaded in a station.
    unloaded: i64,
    next_id: u64,
    /// Of one that begins, from the settings.
    pub usual: Terms,
    /// What they're called, from the settings.
    pub form: String,
    here: Option<Here>,
    /// Of which, and since when it's said.
    told: Option<(u64, Told, i64)>,
    /// The one that `told` was made of, and from which stretch on.
    split_from: Option<(u64, usize)>,
}

/// What's worth writing to the file at once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stamp {
    past: Vec<u64>,
    now: Option<Label>,
    until: i64,
    unloaded: i64,
    stretches: usize,
    scan: Option<Scan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: u64,
    pub title: Title,
    /// Of its site, or without it as it's called then.
    pub usual: String,
    /// The player's own name.
    pub is_named: bool,
    /// What kind of site it's of, if that's known.
    pub site: Option<String>,
    /// By its EVE ID.
    pub place: Option<u32>,
    /// "18:04", once something happened in it.
    pub began: Option<String>,
}

impl Sessions {
    /// None if there's no file. One that can't be read is kept under
    /// another name, and so is one from before a site had all of its scans,
    /// once. If that fails, there must be nothing written over it.
    pub fn load(path: &Path) -> Result<Option<Sessions>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let file = serde_json::from_str(&text).ok();
        let Some(file) = file.filter(|file: &File| file.version <= VERSION) else {
            let aside = free(path, "unreadable");
            std::fs::rename(path, &aside).map_err(|e| e.to_string())?;
            eprintln!("Mining: the sessions can't be read, they're kept in {aside:?}");
            return Ok(None);
        };
        let before_sites = path.with_extension("before-sites.json");
        if file.version == 0 && !before_sites.exists() {
            Self::save(&before_sites, &text).map_err(|e| e.to_string())?;
        }
        let now = file.now.map(Session::find_kind);
        let now = now.map(|s| (s.label, (s.before, s.kept)));
        let (now, kept) = now.unzip();
        let (before, resting) = kept.unzip();
        Ok(Some(Sessions {
            tally: Tally::of(resting.as_ref().map_or(Vec::new(), Kept::scans)),
            now,
            before: before.unwrap_or_default(),
            resting,
            past: file.past.into_iter().map(Session::find_kind).collect(),
            until: file.until,
            unloaded: file.unloaded,
            next_id: file.next_id,
            ..Sessions::default()
        }))
    }

    /// What to write to the file.
    pub fn text(&self) -> String {
        let now = self.now.clone().map(|label| Session {
            label,
            before: self.before.clone(),
            kept: self.kept(),
        });
        let file = File {
            version: VERSION,
            next_id: self.next_id,
            until: self.until,
            unloaded: self.unloaded,
            past: self.past.clone(),
            now,
        };
        serde_json::to_string(&file).unwrap_or_default()
    }

    pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    pub fn stamp(&self) -> Stamp {
        Stamp {
            past: self.past.iter().map(|s| s.label.id).collect(),
            now: self.now.clone(),
            until: self.until,
            unloaded: self.unloaded,
            stretches: self.before.len(),
            scan: self.tally.scan().cloned(),
        }
    }

    /// Oldest first. One of another day than `now` has its date.
    pub fn tabs(&self, now: i64) -> Vec<Tab> {
        let all = self.past.iter().map(|s| &s.label).chain(&self.now);
        all.map(|label| {
            let usual = label.title(&self.form, now);
            Tab {
                id: label.id,
                usual: usual.text.clone(),
                title: label.name.as_ref().map_or(usual, Title::plain),
                is_named: label.name.is_some(),
                site: label.site_name().map(str::to_string),
                place: label.place,
                began: label.began.map(|began| at(began, now)),
            }
        })
        .collect()
    }

    /// What a site of that name in `place` would be called.
    pub fn title_of(&self, place: u32, site: &str) -> Title {
        let known = names::Known {
            system: system_name(place),
            site: Some(site),
            ..names::Known::default()
        };
        names::fill(&self.form, known).unwrap_or_else(|| Title::plain(site))
    }

    /// The newest of that site in `place`, if it's of the last day.
    pub fn of_site(&self, place: u32, site: &str, now: i64) -> Option<u64> {
        let is = |label: &Label| label.place == Some(place) && label.site_name() == Some(site);
        if let Some(label) = self.now.as_ref().filter(|label| is(label)) {
            return Some(label.id);
        }
        let recent = |s: &&Session| is(&s.label) && now - s.kept.active() <= DAY;
        self.past.iter().rev().find(recent).map(|s| s.label.id)
    }

    /// Where the one that goes on is.
    pub fn place(&self) -> Option<u32> {
        self.now.as_ref()?.place
    }

    /// Call `id` what the player typed, or as its site again if that's
    /// nothing.
    pub fn rename(&mut self, id: u64, name: &str) {
        if let Some(label) = self.label_mut(id) {
            label.name = Some(names::tidy(name)).filter(|name| !name.is_empty());
        }
    }

    /// The Probe Scanner, copied at `heard`, says that a pilot is in `site`:
    /// it's the session's, if that has none yet, or of the next one.
    pub fn probed(&mut self, site: Near, system: u32, heard: i64) {
        self.here = Some(Here {
            site,
            system,
            heard,
        });
        let goes_on = !self.is_new() && !self.is_over(heard);
        let scan = self.tally.scan();
        let ores = scan.map(|s| s.survey.ores.keys().copied().collect::<Vec<_>>());
        let place = self.now.as_ref().and_then(|label| label.place);
        let site = self.site_here(heard, place, &ores.unwrap_or_default());
        if let Some(label) = self.now.as_mut().filter(|l| goes_on && l.site.is_none()) {
            label.site = site;
        }
    }

    /// The newest survey scan, and the site it was made in, if that's sure:
    /// the Probe Scanner was copied there at about the same time, and nothing
    /// says that the session is of another.
    pub fn scanned_site(&self) -> Option<(&Scan, &Near)> {
        let (scan, here) = (self.scan()?, self.here.as_ref()?);
        let ores: Vec<u32> = scan.survey.ores.keys().copied().collect();
        let site = self.now.as_ref()?.site.as_ref()?;
        let is_sure = *site == here.site
            && scan.system == Some(here.system)
            && (scan.survey.heard - here.heard).abs() <= AT_ONCE
            && holds(&site.name, &ores);
        is_sure.then_some((scan, site))
    }

    /// The first scan of `id` that has all ores, if none was mined before it.
    pub fn fresh(&self, id: u64) -> Option<Fresh> {
        let label = self.label(id)?;
        let all = match self.current() == Some(id) {
            true => self.all(),
            false => self.past.iter().find(|s| s.label.id == id)?.all(),
        };
        let mined = all.iter().filter_map(|kept| kept.mined()).map(|(at, _)| at);
        let mined = mined.min();
        let mut scans = all.iter().flat_map(Kept::scans);
        let scan = scans.find(|scan| {
            let survey = &scan.survey;
            survey.closed.is_empty() && !survey.ores.is_empty() && scan.system.is_some()
        })?;
        let near = label.site.as_ref();
        mined
            .is_none_or(|at| at > scan.survey.heard)
            .then(|| Fresh {
                scan,
                site: label.site_name().map(str::to_string),
                id: near.map_or(String::new(), |site| site.id.clone()),
                is_still: mined.is_none(),
                is_declined: label.declined,
            })
    }

    /// The player says what kind of site it is, if nobody else did. What it
    /// was before.
    pub fn set_kind(&mut self, id: u64, kind: Option<String>) -> Option<String> {
        let label = self.label_mut(id)?;
        std::mem::replace(&mut label.kind, kind)
    }

    /// Its scan isn't to be kept.
    pub fn decline(&mut self, id: u64) {
        if let Some(label) = self.label_mut(id) {
            label.declined = true;
        }
    }

    /// The site a pilot was in lately, if it's in `system` and `ores` can be
    /// from it.
    fn site_here(&self, now: i64, system: Option<u32>, ores: &[u32]) -> Option<Near> {
        let here = self.here.as_ref()?;
        let fits = (now - here.heard).abs() <= LATELY && system == Some(here.system);
        (fits && holds(&here.site.name, ores)).then(|| here.site.clone())
    }

    /// The one that goes on, or could: the newest, unless it was closed.
    pub fn current(&self) -> Option<u64> {
        self.now.as_ref().map(|label| label.id)
    }

    /// `id`'s numbers as they stay. None if it still goes on.
    pub fn ended(&self, id: u64, now: i64) -> Option<Stretches> {
        if self.current() == Some(id) {
            let rests = !self.is_new() && self.is_over(now);
            return rests.then(|| Stretches(self.all()));
        }
        let past = self.past.iter().find(|s| s.label.id == id);
        past.map(|s| Stretches(s.all()))
    }

    /// The numbers of the one that goes on, from its beginning.
    pub fn summary(&self, now: i64, prices: Prices) -> Summary {
        let mut summary = self.tally.summary(now, prices);
        let all = self.all();
        if all.len() == 1 && all[0].looks().is_empty() && self.resting.is_none() {
            return summary;
        }
        let whole = super::tally::sum_up(&all, prices);
        for miner in whole.miners {
            match summary.miners.iter_mut().find(|m| m.name == miner.name) {
                Some(there) => there.gathered = miner.gathered,
                None => summary.miners.push(super::tally::Mining {
                    rate: None,
                    ..miner
                }),
            }
        }
        summary.miners.sort_by(|a, b| a.name.cmp(&b.name));
        let now_left = summary.left.take();
        summary.left = whole.left.map(|left| match now_left {
            Some(now) => Left {
                is_old: now.is_old,
                moved: now.moved,
                again: now.again,
                time: now.time,
                ..left
            },
            // They're there again, and nobody scanned yet.
            None => Left {
                is_old: true,
                ..left
            },
        });
        Summary {
            since: whole.since,
            breaks: whole.breaks,
            gathered: whole.gathered,
            by_ore: whole.by_ore,
            residue: whole.residue,
            ..summary
        }
    }

    /// The site of `id` as far as it's known, and its system.
    pub fn site_of(&self, id: u64) -> Option<(&str, u32)> {
        let label = self.label(id)?;
        Some((label.site_name()?, label.place?))
    }

    /// Count what's left in `summary`, which is `id`'s, from what its site
    /// holds when it's `full`. It stays as it is if that isn't sure.
    pub fn count_from(&self, id: u64, full: &Full, summary: &mut Summary, prices: Prices) {
        let all = match self.current() == Some(id) {
            true => self.all(),
            false => match self.past.iter().find(|s| s.label.id == id) {
                Some(session) => session.all(),
                None => return,
            },
        };
        let (Some(was), Some(whole)) = (&summary.left, Whole::of(full, &all)) else {
            return;
        };
        let left = Ledger::of_whole(&all, &whole).left(prices);
        summary.left = left.map(|left| Left {
            is_old: was.is_old,
            moved: was.moved,
            again: was.again,
            time: was.time,
            ..left
        });
    }

    /// The last scan of the one that goes on.
    pub fn scan(&self) -> Option<&Scan> {
        let before = self.before.iter().rev();
        (self.tally.scan()).or_else(|| before.flat_map(|kept| &kept.scan).next())
    }

    /// What there's to say of `id`.
    pub fn told(&self, id: u64, now: i64) -> Option<Told> {
        let told = self.told.as_ref();
        let told = told.filter(|(of, _, at)| *of == id && now - at <= SAID);
        let label = self.label(id)?;
        let asks = label.asks.map(|_| Told::Asks);
        told.map(|(_, told, _)| told.clone()).or(asks)
    }

    /// What was said is read, or it's the same site.
    pub fn heard(&mut self, id: u64) {
        self.told.take_if(|(of, ..)| *of == id);
        if let Some(label) = self.label_mut(id) {
            label.asks = None;
        }
    }

    /// `id` is of two sites: what came since it was asked is another one.
    pub fn split(&mut self, id: u64, now: i64) -> Option<u64> {
        let at = self.label(id)?.asks?;
        let new = self.next_id;
        let (first, rest, live) = match self.current() == Some(id) {
            true if (1..=self.before.len()).contains(&at) => {
                let rest = self.before.split_off(at);
                (std::mem::take(&mut self.before), rest, true)
            }
            false => {
                let session = self.past.iter().find(|s| s.label.id == id)?;
                let mut all = session.all();
                if !(1..all.len()).contains(&at) {
                    return None;
                }
                let rest = all.split_off(at);
                (all, rest, false)
            }
            true => return None,
        };
        let from = rest.first().cloned().unwrap_or_else(|| self.kept());
        let since = from.began();
        let old = self.label_mut(id)?;
        old.asks = None;
        let label = Label {
            id: new,
            began: Some(since),
            place: from.scan.as_ref().and_then(|s| s.system).or(old.place),
            terms: old.terms,
            ..Label::default()
        };
        self.next_id += 1;
        let session = |label, mut all: Vec<Kept>| Session {
            label,
            kept: all.pop().unwrap_or_default(),
            before: all,
        };
        if live {
            let old = self.now.replace(label)?;
            self.before = rest;
            self.past.push(session(old, first));
        } else {
            let i = self.past.iter().position(|s| s.label.id == id)?;
            let old = self.past[i].label.clone();
            self.past[i] = session(old, first);
            self.past.insert(i + 1, session(label, rest));
        }
        self.told = Some((new, Told::Split { since }, now));
        self.split_from = Some((id, at));
        Some(new)
    }

    /// Take back the last split: `id` is what it made.
    pub fn join(&mut self, id: u64) -> Option<u64> {
        let (old, at) = self.split_from.take()?;
        self.told.take_if(|(of, ..)| *of == id)?;
        let i = self.past.iter().position(|s| s.label.id == old)?;
        let has = self.current() == Some(id) || self.past.iter().any(|s| s.label.id == id);
        if !has {
            return None;
        }
        let mut whole = self.past.remove(i);
        whole.label.asks = Some(at);
        let mut before = whole.all();
        if self.current() == Some(id) {
            before.append(&mut self.before);
            self.before = before;
            self.now = Some(whole.label);
        } else {
            let there = self.past.iter_mut().find(|s| s.label.id == id)?;
            before.append(&mut there.before);
            there.before = before;
            there.label = whole.label;
        }
        Some(old)
    }

    fn label(&self, id: u64) -> Option<&Label> {
        let mut all = self.past.iter().map(|s| &s.label).chain(&self.now);
        all.find(|label| label.id == id)
    }

    fn label_mut(&mut self, id: u64) -> Option<&mut Label> {
        let past = self.past.iter_mut().map(|s| &mut s.label);
        past.chain(&mut self.now).find(|label| label.id == id)
    }

    /// What `id`'s ore is sold at.
    pub fn terms(&self, id: Option<u64>) -> Terms {
        let label = id.and_then(|id| self.label(id));
        label.map_or(self.usual, |label| label.terms)
    }

    pub fn set_terms(&mut self, id: u64, terms: Terms) {
        if let Some(label) = self.label_mut(id) {
            label.terms = terms;
        }
    }

    /// Whether nothing happens for long, or nothing ever did.
    pub fn is_over(&self, now: i64) -> bool {
        !is_short(self.active(), now, &[self.unloaded])
    }

    /// The same once something happens at `time`: after a trip not if that's
    /// known to be in another `place`.
    fn is_over_at(&self, time: i64, place: Option<u32>) -> bool {
        if time <= self.settled {
            return false;
        }
        let was = self.now.as_ref().and_then(|label| label.place);
        match was.zip(place) {
            Some((was, place)) if was != place => time - self.active() > BREAK,
            _ => self.is_over(time),
        }
    }

    /// Nothing happened in the one that's open.
    fn is_new(&self) -> bool {
        self.now.as_ref().is_some_and(|label| label.began.is_none())
    }

    fn active(&self) -> i64 {
        let resting = self.resting.as_ref();
        resting.map_or_else(|| self.tally.active(), Kept::active)
    }

    fn kept(&self) -> Kept {
        let place = self.now.as_ref().and_then(|label| label.place);
        (self.resting.clone()).unwrap_or_else(|| self.tally.kept(place))
    }

    /// Of the one that goes on.
    fn all(&self) -> Vec<Kept> {
        self.before.iter().cloned().chain([self.kept()]).collect()
    }

    fn open(&mut self) {
        self.now = Some(Label {
            id: self.next_id,
            terms: self.usual,
            ..Label::default()
        });
        self.next_id += 1;
        let more = (self.past.len() + 1).saturating_sub(MOST);
        self.past.drain(..more);
    }

    /// It's one of the past from now on, if there was something in it.
    fn end(&mut self) {
        let kept = self.kept();
        self.resting = None;
        let before = std::mem::take(&mut self.before);
        if let Some(label) = self.now.take().filter(|label| label.began.is_some()) {
            self.past.push(Session {
                label,
                before,
                kept,
            });
        }
    }

    /// The same at the last that happened in it. `away`: long ago.
    fn finish(&mut self, away: bool) {
        self.until = self.until.max(self.active());
        self.end();
        self.tally.next(away);
    }

    /// Go on with the past one at `i`. What's only mined so far was there.
    fn resume(&mut self, i: usize) {
        let mut session = self.past.remove(i);
        let mut before = session.all();
        before.append(&mut self.before);
        self.before = before;
        if let Some(now) = self.now.take() {
            session.label.name = session.label.name.or(now.name);
        }
        session.label.asks = None;
        self.now = Some(session.label);
    }

    /// Something happens at `time`, at `place` if that's known: in the one
    /// that's open, or in another.
    fn happens(&mut self, time: i64, place: Option<u32>, ores: &[u32]) {
        let active = self.active();
        if active > 0 && self.is_over_at(time, place) {
            self.finish(true);
        }
        if self.now.is_none() {
            // Mining in a site whose ID it knows again.
            let site = self.site_here(time, place, ores);
            let known = |s: &Session| {
                let is = |a: &Near| site.as_ref().is_some_and(|b| a.id == b.id);
                s.label.place == place && s.label.site.as_ref().is_some_and(is)
            };
            match self.past.iter().rposition(known) {
                Some(i) => self.resume(i),
                None => self.open(),
            }
        }
        if let Some(label) = &mut self.now {
            label.began.get_or_insert(time);
            label.place = label.place.or(place);
        }
    }

    /// It's of the site a pilot was in when `ores` came of it. `new`: that
    /// may be another than before.
    fn find_site(&mut self, time: i64, ores: &[u32], new: bool) {
        let place = self.now.as_ref().and_then(|label| label.place);
        let site = self.site_here(time, place, ores);
        if let Some(label) = &mut self.now {
            if site.is_some() && (new || label.site.is_none()) {
                label.site = site;
            }
        }
    }

    pub fn add(&mut self, mined: &Mined) {
        if let Line::Unloaded { .. } = mined.line {
            self.unloaded = self.unloaded.max(mined.time);
        }
        let Some(got) = self.tally.heard(mined) else {
            return;
        };
        if got.time > self.until {
            self.happens(got.time, got.system, &[got.ore]);
            self.find_site(got.time, &[got.ore], false);
            self.tally.got(got);
        }
    }

    /// The logs from before Dopamisk started, by time, read at `now`: the
    /// one that goes on is counted anew.
    pub fn earlier(&mut self, lines: &[Mined], now: i64) {
        let kept = self.kept();
        let last = kept.active();
        self.settled = last;
        // They're told again, each in its time.
        self.unloaded = 0;
        let unloaded = lines.iter().filter(|mined| {
            let is_one = matches!(mined.line, Line::Unloaded { .. });
            is_one && mined.time > last
        });
        let unloaded: Vec<i64> = unloaded.map(|mined| mined.time).collect();
        let follows = |mined: &Mined| {
            let is_ore = matches!(mined.line, Line::Yield { .. } | Line::Crit { .. });
            is_ore && mined.time > last && is_short(last, mined.time, &unloaded)
        };
        if last == 0 || is_short(last, now, &unloaded) || lines.iter().any(follows) {
            self.resting = None;
            self.tally = Tally::of(kept.scans());
        } else {
            // It may be older than what's in the logs.
            self.resting = Some(kept);
            self.until = self.until.max(last);
            self.tally = Tally::default();
        }
        for line in lines {
            self.add(line);
        }
    }

    /// See [`Tally::at`].
    pub fn at(&mut self, positions: &[(String, u32)], now: i64) {
        self.tally.at(positions, now);
    }

    /// A survey scan was copied: of the session's site, of one before, or of
    /// another.
    pub fn scanned(&mut self, scan: Scan) {
        let (heard, place) = (scan.survey.heard, scan.system);
        if self.now.is_none() {
            // Older lines, once the logs are read, are of another.
            self.until = self.until.max(heard - BREAK);
        }
        let active = self.active();
        if active > 0 && self.is_over_at(heard, place) {
            self.finish(true);
        }
        let ores: Vec<u32> = scan.survey.ores.keys().copied().collect();
        let kind = kind_of(&scan);
        let site = self.site_here(heard, place, &ores);
        let id = site.as_ref().map(|site| site.id.as_str());
        let mut asks = false;
        if let Some(label) = self.now.as_ref().filter(|_| self.scan().is_some()) {
            let was = label.site.as_ref().map(|site| site.id.as_str());
            let all = self.all();
            let verdict = Ledger::of(&all).compare(&scan.survey, place, [was, id], false);
            // Back in one of before, whose rocks say so.
            let back = || matches!(self.of_before(&scan), Some((_, Verdict::Same(_))));
            let verdict = match verdict {
                Verdict::Unsure | Verdict::Fits if back() => Verdict::Another,
                verdict => verdict,
            };
            match verdict {
                Verdict::Same(_) | Verdict::Fits => {}
                Verdict::Unsure => {
                    self.until = self.until.max(active);
                    self.before = all;
                    self.resting = None;
                    self.tally.cut();
                    asks = true;
                }
                Verdict::Another | Verdict::Back => {
                    // It said where they were before.
                    if was.is_some() && was == id {
                        self.here = None;
                    }
                    self.finish(false);
                }
            }
        }
        let known = self.now.as_ref();
        let free = known.is_none_or(|label| !label.by_hand && self.scan().is_none());
        let mut again = None;
        if let Some((i, verdict)) = self.of_before(&scan).filter(|_| free) {
            let elsewhere = known.and_then(|label| label.place).zip(place);
            if elsewhere.is_some_and(|(a, b)| a != b) {
                self.finish(false);
            }
            self.resume(i);
            match verdict {
                Verdict::Same(rocks) => again = Some(rocks),
                _ => asks = true,
            }
        }
        self.happens(heard, place, &ores);
        self.find_site(heard, &ores, true);
        if let Some(kept) = &mut self.resting {
            kept.scanned(scan.clone());
        }
        self.tally.scanned(scan);
        let (all, stretch) = (self.all(), self.before.len());
        let Some(label) = &mut self.now else {
            return;
        };
        if asks {
            label.asks = Some(stretch);
        }
        if let Some(kind) = kind {
            label.kind = Some(kind);
        }
        self.told.take_if(|(of, ..)| *of == label.id);
        if let Some(rocks) = again {
            let ledger = Ledger::of(&all);
            let told = Told::Again {
                rocks,
                others: ledger.taken,
                since: ledger.before,
            };
            self.told = Some((label.id, told, heard));
        }
    }

    /// The one before that `scan` is of the site of. Without one that
    /// surely is, it's the newest that could be.
    fn of_before(&self, scan: &Scan) -> Option<(usize, Verdict)> {
        let (heard, place) = (scan.survey.heard, scan.system);
        let ores: Vec<u32> = scan.survey.ores.keys().copied().collect();
        let site = self.site_here(heard, place, &ores);
        let id = site.as_ref().map(|site| site.id.as_str());
        let of = |session: &Session| {
            let was = session.label.site.as_ref().map(|site| site.id.as_str());
            Ledger::of(&session.all()).compare(&scan.survey, place, [was, id], true)
        };
        let all = self.past.iter().enumerate().rev();
        let all: Vec<_> = all.map(|(i, session)| (i, of(session))).collect();
        let same = |(_, v): &&(usize, Verdict)| matches!(v, Verdict::Same(_));
        let is_back = all.iter().any(|(_, v)| *v == Verdict::Back);
        let could = |(i, v): &&(usize, Verdict)| {
            *v == Verdict::Unsure && !is_back && heard - self.past[*i].kept.active() <= DAY
        };
        (all.iter().find(same))
            .or_else(|| all.iter().find(could))
            .copied()
    }

    /// Open another, unless nothing has happened yet in the one there is.
    pub fn begin(&mut self, now: i64) {
        if self.is_new() {
            return;
        }
        // The game's clock may be ahead of this computer's.
        self.until = self.until.max(now).max(self.active());
        self.end();
        self.tally.next(false);
        self.open();
        if let Some(label) = &mut self.now {
            label.by_hand = true;
        }
    }

    /// For good.
    pub fn close(&mut self, id: u64, now: i64) {
        if self.current() != Some(id) {
            return self.past.retain(|s| s.label.id != id);
        }
        self.until = self.until.max(now).max(self.active());
        self.now = None;
        self.before.clear();
        self.resting = None;
        self.tally.next(false);
    }
}

/// A name next to `path` that no file has.
pub(super) fn free(path: &Path, what: &str) -> std::path::PathBuf {
    let first = path.with_extension(format!("{what}.json"));
    let more = (2..).map(|n| path.with_extension(format!("{what}-{n}.json")));
    let mut all = std::iter::once(first).chain(more);
    all.find(|path| !path.exists()).unwrap_or_default()
}

/// Whether what goes on at `to` is still the same after a pause since `from`,
/// with somebody unloading at these times.
fn is_short(from: i64, to: i64, unloaded: &[i64]) -> bool {
    let is_trip = unloaded.iter().any(|at| *at > from && *at <= to);
    to - from <= if is_trip { TRIP } else { BREAK }
}

fn system_name(id: u32) -> Option<&'static str> {
    let systems = &universe().systems;
    let at = systems.binary_search_by_key(&id, |s| s.id).ok()?;
    Some(systems[at].name.as_str())
}

impl Label {
    fn site_name(&self) -> Option<&str> {
        let site = self.site.as_ref().map(|site| &site.name);
        site.or(self.kind.as_ref()).map(String::as_str)
    }

    /// As the settings' `form` calls it.
    fn title(&self, form: &str, now: i64) -> Title {
        let Some(began) = self.began else {
            return Title::plain("New Session");
        };
        let place = self.place.and_then(system_name);
        let time = at(began, now);
        let known = names::Known {
            system: place,
            id: self.site.as_ref().map(|site| site.id.as_str()),
            site: self.site_name(),
            time: Some(&time),
        };
        let title = names::fill(form, known);
        title.unwrap_or_else(|| Title::plain(format!("{} {time}", place.unwrap_or("Mining"))))
    }
}

/// What kind of site it's of, if its ores alone say so.
fn kind_of(scan: &Scan) -> Option<String> {
    let full = contents().known_by(&scan.survey.ores)?;
    Some(full.name.clone())
}

/// The sites that a full one with `ores` can be: those named after some of
/// them, and then those whose name doesn't say.
pub fn could_be(ores: &[u32]) -> Vec<&'static str> {
    let (mut named, mut others) = (Vec::new(), Vec::new());
    let ice = ores.iter().any(|ore| sites().is_ice(*ore));
    for name in sites().places(ice) {
        match &sites().ores(name)[..] {
            [] => others.push(name),
            of if of.iter().all(|ore| has_rock(ores, *ore)) => named.push(name),
            _ => {}
        }
    }
    named.extend(others);
    named
}

/// Whether `ore` is one of `ores`, in any grade.
fn has_rock(ores: &[u32], ore: u32) -> bool {
    let rock = |ore: u32| {
        let name = types().get(ore).map_or("", |t| t.name.as_str());
        super::full::ungraded(name)
    };
    ores.iter().any(|one| rock(*one) == rock(ore))
}

/// Whether a site of that name can have one of `ores`: it's named after one
/// that it has, in any grade.
fn holds(site: &str, ores: &[u32]) -> bool {
    let named = sites().ores(site);
    ores.is_empty() || named.is_empty() || named.iter().any(|ore| has_rock(ores, *ore))
}

/// "18:04", EVE time, or "Dec 25, 18:04" if that's another day than `now`.
pub fn at(time: i64, now: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let t = LocalTime::from_secs(time);
    let clock = format!("{:02}:{:02}", t.hour, t.minute);
    match time.div_euclid(DAY) == now.div_euclid(DAY) {
        true => clock,
        false => format!("{} {}, {clock}", MONTHS[t.month as usize - 1], t.day),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mining::price::Priced;
    use crate::mining::survey::Survey;
    use std::collections::HashMap;
    use std::sync::LazyLock;

    const START: i64 = 1_800_000_000;
    const HOUR: i64 = 3600;

    fn ore(name: &str) -> u32 {
        sites().ore(name).unwrap()
    }

    fn system(name: &str) -> u32 {
        universe().systems[universe().find(name).unwrap()].id
    }

    fn prices() -> Prices<'static> {
        static EACH: LazyLock<HashMap<u32, f64>> =
            LazyLock::new(|| [(ore("Veldspar"), 10.)].into());
        Prices {
            each: &EACH,
            terms: Terms::default(),
        }
    }

    fn line(at: i64, who: &str, line: Line) -> Mined {
        Mined {
            time: START + at,
            character: who.into(),
            line,
        }
    }

    /// Veldspar is 0.1 m³.
    fn mines(at: i64, units: u64) -> Mined {
        let ore = "Veldspar".into();
        line(at, "Ana", Line::Yield { ore, units })
    }

    fn goes(at: i64, to: &str) -> Mined {
        line(at, "Ana", Line::Jumped { to: to.into() })
    }

    fn scan(at: i64, units: u64) -> Scan {
        let survey = Survey {
            heard: START + at,
            ores: [(ore("Veldspar"), units)].into(),
            rocks: 1,
            each: vec![(ore("Veldspar"), units)],
            closed: Vec::new(),
        };
        Scan::new(survey, Some("Ana".into()), Some(system("HED-GP")))
    }

    fn all(lines: &[Mined]) -> Sessions {
        let mut sessions = Sessions::default();
        lines.iter().for_each(|line| sessions.add(line));
        sessions
    }

    #[test]
    fn what_is_left_is_counted_from_a_full_site() {
        let mut sessions = Sessions::default();
        sessions.scanned(scan(0, 5_000));
        sessions.add(&mines(400, 1_000));
        let id = sessions.current().unwrap();
        let mut full = Full {
            name: "Veldspar Deposit".into(),
            array: None,
            looked: "2026-12-01".into(),
            ores: vec![(ore("Veldspar"), 20_000), (ore("Scordite"), 1_000)],
            known: crate::eve_data::contents::Known::Scanned,
        };
        let now = START + 500;
        let before = sessions.summary(now, prices());
        let mut summary = before.clone();
        sessions.count_from(id, &full, &mut summary, prices());
        let (was, left) = (before.left.clone().unwrap(), summary.left.clone().unwrap());
        // Only what it's compared with is another.
        assert_eq!((was.at_first, left.at_first), (500., 2_150.));
        assert_eq!((left.left.clone(), left.time), (was.left, was.time));
        assert_eq!(left.others.unwrap().m3, 1_650.);
        // The same once it's one of the past.
        sessions.begin(now);
        let mut ended = sessions.ended(id, now).unwrap().summary(prices());
        sessions.count_from(id, &full, &mut ended, prices());
        assert_eq!(ended.left.unwrap().at_first, 2_150.);
        // There's more than a full one has: it stays as it was.
        full.ores[0].1 = 4_000;
        let mut summary = before.clone();
        sessions.count_from(id, &full, &mut summary, prices());
        assert_eq!(summary, before);
    }

    fn titles(sessions: &Sessions) -> Vec<String> {
        let tabs = sessions.tabs(START + HOUR);
        tabs.into_iter().map(|tab| tab.title.text).collect()
    }

    /// What was mined in each, in m³, as it stays.
    fn mined(sessions: &Sessions) -> Vec<f64> {
        let tabs = sessions.tabs(START).into_iter();
        let ended = tabs.map(|tab| sessions.ended(tab.id, START + 1_000 * HOUR));
        ended
            .map(|kept| kept.map_or(0., |k| k.summary(prices()).gathered.m3.round()))
            .collect()
    }

    fn restart(sessions: &Sessions) -> Sessions {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("state/mining-sessions.json");
        Sessions::save(&path, &sessions.text()).unwrap();
        Sessions::load(&path).unwrap().unwrap()
    }

    #[test]
    fn a_long_break_begins_another() {
        // 1,800,000,000 is 08:00.
        let mut s = all(&[goes(0, "HED-GP"), mines(240, 1_000), mines(300, 1_000)]);
        assert_eq!(titles(&s), ["HED-GP 08:04"]);
        s.add(&mines(300 + BREAK, 10));
        assert_eq!(mined(&s), [201.]);
        s.add(&goes(400 + BREAK, "Jita"));
        s.add(&mines(301 + 2 * BREAK, 30));
        assert_eq!(titles(&s), ["HED-GP 08:04", "Jita 10:05"]);
        assert_eq!(mined(&s), [201., 3.]);
        // A scan does as well.
        s.scanned(scan(302 + 3 * BREAK, 1_000));
        assert_eq!(titles(&s).len(), 3);
        // One with more ore is of another site.
        s.scanned(scan(400 + 3 * BREAK, 5_000));
        assert_eq!(titles(&s).len(), 4);
        let left = s.summary(START + 401 + 3 * BREAK, prices()).left;
        assert_eq!(left.unwrap().at_first, 500.);
        assert_eq!(s.ended(s.current().unwrap(), START + 401 + 3 * BREAK), None);
        assert!(s.ended(s.current().unwrap(), START + 9 * BREAK).is_some());
    }

    #[test]
    fn a_trip_to_a_station_is_no_end() {
        // The hauler flies away with the ore, and comes back.
        let unloads = |at| line(at, "Dora", Line::Unloaded { stacks: 4 });
        let first = [goes(0, "HED-GP"), mines(240, 1_000)];
        let away = [
            line(300, "Dora", Line::Jumped { to: "Jita".into() }),
            unloads(BREAK + 200),
        ];
        let trip = [&first[..], &away].concat();
        for back in [BREAK + 900, 240 + TRIP] {
            let mut s = all(&trip);
            assert!(s.is_over(START + 240 + TRIP + 1));
            assert!(!s.is_over(START + back));
            s.add(&mines(back, 20));
            assert_eq!(titles(&s), ["HED-GP 08:04"]);
            assert_eq!(mined(&s), [102.]);
            // The same if Dopamisk is started again on the way.
            let mut again = restart(&all(&trip));
            again.earlier(&trip, START + back - 1);
            again.add(&mines(back, 20));
            assert_eq!(titles(&again), ["HED-GP 08:04"]);
            assert_eq!(mined(&again), [102.]);
        }
        // Nor is it one once Dopamisk is started again after it. They came over
        // a bridge: the logs say nothing of where they were, or it's wrong.
        let bridge = [("Ana".to_string(), system("HED-GP"))];
        for before in [vec![], vec![goes(0, "Jita")]] {
            let more = [
                mines(240, 1_000),
                unloads(BREAK + 200),
                mines(BREAK + 900, 20),
            ];
            let mut s = all(&before);
            s.at(&bridge, START + 10);
            more.iter().for_each(|line| s.add(line));
            let lines = [&before[..], &more].concat();
            let mut again = restart(&s);
            again.earlier(&lines, START + BREAK + 950);
            assert_eq!(titles(&again), ["HED-GP 08:04"], "{before:?}");
            assert_eq!(mined(&again), [102.], "{before:?}");
        }
        // While somebody is away it goes on, also before the logs are read.
        assert!(!restart(&all(&trip)).is_over(START + BREAK + 900));
        // Too long, in another system, or nobody unloaded in it.
        let two = |lines: &[Mined], more: &[Mined]| titles(&all(&[lines, more].concat())).len();
        assert_eq!(two(&trip, &[mines(241 + TRIP, 20)]), 2);
        assert_eq!(
            two(
                &trip,
                &[goes(BREAK + 800, "SV5-8N"), mines(BREAK + 900, 20)]
            ),
            2
        );
        assert_eq!(two(&first, &[mines(BREAK + 900, 20)]), 2);
        let before = [goes(0, "HED-GP"), unloads(100), mines(240, 1_000)];
        assert_eq!(two(&before, &[mines(BREAK + 900, 20)]), 2);
        // A scan on the way back is of the same.
        let mut s = all(&trip);
        s.scanned(scan(BREAK + 900, 5_000));
        assert_eq!(titles(&s).len(), 1);
        // Also if it isn't known where it was made.
        let mut s = all(&trip);
        let mut scan = scan(BREAK + 900, 5_000);
        scan.system = None;
        s.scanned(scan);
        assert_eq!(titles(&s).len(), 1);
    }

    /// Of Veldspar rocks with so many units, in HED-GP.
    fn rocks(at: i64, each: &[u64]) -> Scan {
        let mut scan = scan(at, each.iter().sum());
        scan.survey.rocks = each.len();
        scan.survey.each = each.iter().map(|n| (ore("Veldspar"), *n)).collect();
        scan
    }

    /// At first, left, mined by others, and mined this session, in m³.
    fn sums(s: &Sessions, id: u64, now: i64) -> [f64; 4] {
        let ended = s.ended(id, START + now).map(|all| all.summary(prices()));
        let sum = ended.unwrap_or_else(|| s.summary(START + now, prices()));
        let left = sum.left.unwrap();
        let others = left.others.map_or(-1., |o| o.m3);
        [left.at_first, left.left.m3, others, sum.gathered.m3].map(f64::round)
    }

    #[test]
    fn a_site_scanned_again_goes_on() {
        let mut s = all(&[goes(0, "HED-GP")]);
        s.scanned(rocks(10, &[10_000, 20_000, 30_000, 40_000]));
        s.add(&mines(60, 5_000));
        assert_eq!(sums(&s, 0, 70), [10_000., 9_500., -1., 500.]);
        // Ten minutes later: others took 1,500 m³ of the third.
        s.scanned(rocks(600, &[5_000, 20_000, 15_000, 40_000]));
        assert_eq!(sums(&s, 0, 610), [10_000., 8_000., 1_500., 500.]);
        assert_eq!(s.told(0, START + 610), None);
        s.add(&mines(700, 1_000));
        assert_eq!(sums(&s, 0, 710), [10_000., 7_900., 1_500., 600.]);
        // Hours later, after a while of mining: that's of it as well.
        let later = 5 * BREAK;
        s.add(&mines(later, 2_000));
        assert_eq!(titles(&s), ["HED-GP 08:00", "HED-GP 13:00"]);
        let next = rocks(later + 60, &[2_000, 15_000, 40_000]);
        s.scanned(next);
        assert_eq!(titles(&s), ["HED-GP 08:00"]);
        assert_eq!(sums(&s, 0, later + 70), [10_000., 5_700., 3_500., 800.]);
        let told = Told::Again {
            rocks: 2,
            others: [(ore("Veldspar"), 20_000)].into(),
            since: START + 600,
        };
        assert_eq!(s.told(0, START + later + 70), Some(told));
        assert_eq!(s.told(0, START + later + 70 + SAID), None);
        let sum = s.summary(START + later + 70, prices());
        assert_eq!((sum.since, sum.breaks), (Some(START + 60), later - 700));
        // Nothing of that is lost over a restart.
        let lines = [
            goes(0, "HED-GP"),
            mines(60, 5_000),
            mines(700, 1_000),
            mines(later, 2_000),
        ];
        let before = (sums(&s, 0, later + 70), s.stamp());
        let mut again = restart(&s);
        assert_eq!(sums(&again, 0, later + 70), before.0);
        for _ in 0..2 {
            again.earlier(&lines, START + later + 70);
            assert_eq!((sums(&again, 0, later + 70), again.stamp()), before);
        }
        s.begin(START + later + 100);
        assert_eq!(sums(&s, 0, later + 110), before.0);
    }

    #[test]
    fn my_ore_is_not_of_others_once_who_scanned_left() {
        let ben = |at, units| {
            let ore = "Veldspar".into();
            line(at, "Ben", Line::Yield { ore, units })
        };
        let gone = |at, to: &str| line(at, "Ben", Line::Jumped { to: to.into() });
        let mut s = all(&[goes(0, "HED-GP"), gone(0, "HED-GP")]);
        s.scanned(rocks(10, &[10_000, 20_000, 30_000]));
        s.add(&goes(20, "Jita"));
        s.add(&ben(30, 4_000));
        assert_eq!(sums(&s, 0, 40), [6_000., 6_000., -1., 400.]);
        s.scanned(rocks(50, &[6_000, 20_000, 30_000]));
        assert_eq!(sums(&s, 0, 60), [6_000., 5_600., 0., 400.]);
    }

    #[test]
    fn another_site_begins_another() {
        let mut s = Sessions::default();
        let first = [10_000, 20_000, 30_000];
        s.scanned(rocks(10, &first));
        s.add(&mines(60, 10_000));
        s.scanned(rocks(100, &[50_000, 60_000]));
        assert_eq!(titles(&s).len(), 2);
        s.add(&mines(160, 1_000));
        // Back in the first, which goes on, and then in the other.
        s.scanned(rocks(200, &first[1..]));
        assert_eq!((titles(&s).len(), s.current()), (2, Some(0)));
        assert_eq!(sums(&s, 0, 210), [6_000., 5_000., 0., 1_000.]);
        s.scanned(rocks(300, &[49_000, 60_000]));
        // One rock says too little, but nothing against it.
        assert_eq!(s.current(), Some(1));
        assert_eq!(s.told(1, START + 310), Some(Told::Asks));
        // The first came back.
        s.scanned(rocks(9 * BREAK, &first));
        assert_eq!((titles(&s).len(), s.current()), (3, Some(2)));
    }

    #[test]
    fn if_unsure_it_goes_on_and_asks() {
        let make = || {
            let mut s = Sessions::default();
            s.scanned(rocks(10, &[3_000; 10]));
            s.add(&mines(60, 1_000));
            s.scanned(rocks(3 * BREAK, &[1_500; 10]));
            s.add(&mines(60 + 3 * BREAK, 2_000));
            s
        };
        let now = 70 + 3 * BREAK;
        let whole = [3_000., 1_300., 1_400., 300.];
        // Nothing is done: it stays one.
        let mut s = make();
        assert_eq!(sums(&s, 0, now), whole);
        assert_eq!(s.told(0, START + now), Some(Told::Asks));
        s.heard(0);
        assert_eq!((s.told(0, START + now), titles(&s).len()), (None, 1));
        assert_eq!(s.split(0, START + now), None);
        // It's another, while it goes on and long after.
        for live in [true, false] {
            let mut s = make();
            if !live {
                s.begin(START + now);
            }
            s = restart(&s);
            let new = s.split(0, START + now).unwrap();
            assert_eq!(s.current() == Some(new), live);
            assert_eq!(titles(&s)[..2], ["HED-GP 08:00", "HED-GP 11:00"]);
            assert_eq!(sums(&s, 0, now), [3_000., 2_900., -1., 100.]);
            assert_eq!(sums(&s, new, now), [1_500., 1_300., -1., 200.]);
            let since = START + 3 * BREAK;
            assert_eq!(s.told(new, START + now), Some(Told::Split { since }));
            // And it isn't.
            assert_eq!(s.join(new), Some(0));
            assert_eq!(sums(&s, 0, now), whole);
            assert_eq!(s.told(0, START + now), Some(Told::Asks));
            assert_eq!(s.current() == Some(0), live);
            assert_eq!(s.join(new), None);
        }
        // Days later nobody is asked.
        let mut s = Sessions::default();
        s.scanned(rocks(10, &[3_000; 10]));
        s.scanned(rocks(2 * DAY, &[1_500; 10]));
        assert_eq!(titles(&s).len(), 2);
    }

    #[test]
    fn the_last_few_rocks_ask_nothing() {
        let mut s = Sessions::default();
        s.scanned(rocks(10, &[10_000, 20_000, 30_000, 40_000]));
        s.add(&mines(60, 1_000));
        // Three of them smaller, then one gone, then one left.
        s.scanned(rocks(300, &[9_000, 20_000, 25_000, 35_000]));
        s.scanned(rocks(600, &[15_000, 20_000, 30_000]));
        s.scanned(rocks(900, &[12_000]));
        assert_eq!((s.told(0, START + 901), titles(&s).len()), (None, 1));
        // Another full one has more ore.
        s.scanned(rocks(1_200, &[11_000, 21_000]));
        assert_eq!(titles(&s).len(), 2);
    }

    #[test]
    fn back_in_one_of_before_with_few_rocks_left() {
        let mut s = Sessions::default();
        s.scanned(rocks(10, &[1_000, 2_000, 3_000]));
        s.add(&mines(20, 500));
        // More ore: another site.
        s.scanned(rocks(300, &[10_000, 20_000, 30_000]));
        s.add(&mines(310, 500));
        assert_eq!((titles(&s).len(), s.current()), (2, Some(1)));
        // These fit both, but the first has two of them as they were.
        s.scanned(rocks(600, &[500, 2_000, 3_000]));
        assert_eq!((titles(&s).len(), s.current()), (2, Some(0)));
        assert!(matches!(s.told(0, START + 601), Some(Told::Again { .. })));
    }

    #[test]
    fn the_pace_goes_on_while_it_asks() {
        let mut s = Sessions::default();
        s.scanned(rocks(10, &[30_000; 10]));
        (1..=20).for_each(|i| s.add(&mines(i * 60, 1_000)));
        let pace = |s: &Sessions| s.summary(START + 1_210, prices()).rate.unwrap().m3;
        let before = pace(&s);
        s.scanned(rocks(1_205, &[11_000; 10]));
        assert_eq!(s.told(0, START + 1_210), Some(Told::Asks));
        assert_eq!(pace(&s), before);
        assert_eq!(sums(&s, 0, 1_210)[3], 2_000.);
    }

    #[test]
    fn one_begun_by_hand_stays_on_its_own() {
        let mut s = Sessions::default();
        s.scanned(rocks(10, &[10_000, 20_000]));
        s.begin(START + 20);
        s.scanned(rocks(30, &[10_000, 20_000]));
        s.scanned(rocks(40, &[9_000, 20_000, 1]));
        assert_eq!(titles(&s).len(), 2);
        assert_eq!(s.current(), Some(1));
    }

    #[test]
    fn a_site_is_known_again_by_its_id() {
        let hed = system("HED-GP");
        let site = || near("ABC-123", "Large Veldspar Deposit");
        let mut s = all(&[goes(0, "HED-GP")]);
        s.probed(site(), hed, START);
        s.scanned(rocks(10, &[10_000, 20_000]));
        // Before any scan, by the first ore.
        s.probed(site(), hed, START + 3 * BREAK);
        s.add(&mines(10 + 3 * BREAK, 1_000));
        assert_eq!(titles(&s).len(), 1);
        let left = s.summary(START + 20 + 3 * BREAK, prices()).left.unwrap();
        assert!(left.is_old && left.left.m3 == 2_900.);
        // No rock as it was, and it isn't asked.
        s.scanned(rocks(60 + 3 * BREAK, &[9_000, 11_000]));
        assert_eq!(s.told(0, START + 61 + 3 * BREAK), None);
        assert_eq!(sums(&s, 0, 61 + 3 * BREAK), [3_000., 2_000., 900., 100.]);
        // Another one's, where they went since.
        s.probed(
            near("DEF-456", "Veldspar Deposit"),
            hed,
            START + 100 + 3 * BREAK,
        );
        s.scanned(rocks(110 + 3 * BREAK, &[500, 600]));
        assert_eq!(titles(&s).len(), 2);
    }

    #[test]
    fn a_file_of_before_is_read_and_kept_once() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("mining-sessions.json");
        let ore = ore("Veldspar");
        let old = format!(
            r#"{{"next_id":2,"until":5,"past":[{{"label":{{"id":0,"began":{START},"place":null}},
            "kept":{{"since":{START},"last":{START},"scan":{{"survey":{{"heard":{START},
            "ores":{{"{ore}":1000}},"rocks":1,"closed":[]}},"by":"Ana","system":null,
            "left":null}},"gone":{{"{ore}":100}},"residue":{{}},"miners":{{}}}}}}],
            "now":null}}"#
        );
        std::fs::write(&path, &old).unwrap();
        let s = Sessions::load(&path).unwrap().unwrap();
        assert_eq!(sums(&s, 0, 10), [100., 90., -1., 0.]);
        let aside = dir.join("mining-sessions.before-sites.json");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), old);
        // Once: that one stays.
        Sessions::save(&path, &s.text()).unwrap();
        let s = Sessions::load(&path).unwrap().unwrap();
        assert_eq!(sums(&s, 0, 10), [100., 90., -1., 0.]);
        std::fs::write(&path, r#"{"next_id":3}"#).unwrap();
        Sessions::load(&path).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), old);
        // What can't be read, or is of a later Dopamisk, goes nowhere.
        for (text, name) in [
            ("{", "mining-sessions.unreadable.json"),
            (r#"{"version":9}"#, "mining-sessions.unreadable-2.json"),
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(Sessions::load(&path).unwrap().is_none() && !path.exists());
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text);
        }
        assert!(Sessions::load(&path).unwrap().is_none());
    }

    #[test]
    fn one_begun_by_hand_is_empty() {
        let mut s = all(&[goes(0, "HED-GP"), mines(10, 1_000)]);
        s.scanned(scan(20, 100_000));
        s.begin(START + 30);
        s.begin(START + 40);
        assert_eq!(titles(&s), ["HED-GP 08:00", "New Session"]);
        assert_eq!(mined(&s), [100., 0.]);
        assert!(s.tally.scan().is_none());
        let first = s.tabs(START)[0].id;
        let left = s.ended(first, START + 41).unwrap().summary(prices()).left;
        assert_eq!(left.unwrap().at_first, 10_000.);
        // Long after, it's still that one.
        s.add(&mines(3 * BREAK, 20));
        assert_eq!(titles(&s), ["HED-GP 08:00", "HED-GP 11:00"]);
        assert_eq!(mined(&s), [100., 2.]);
        // Also after nothing at all.
        let mut s = Sessions::default();
        s.begin(START);
        assert_eq!(titles(&s), ["New Session"]);
        assert_eq!(titles(&restart(&s)), ["New Session"]);
    }

    #[test]
    fn a_closed_one_never_comes_back() {
        let lines = [
            goes(0, "HED-GP"),
            mines(10, 1_000),
            mines(10 + 2 * BREAK, 20),
        ];
        let mut s = all(&lines);
        let now = START + 100 + 2 * BREAK;
        let ids: Vec<u64> = s.tabs(now).iter().map(|t| t.id).collect();
        s.close(ids[0], now);
        assert_eq!(mined(&s), [2.]);
        s.earlier(&lines, now);
        assert_eq!(mined(&s), [2.]);
        s.close(ids[1], now);
        for mut s in [restart(&s), s] {
            s.earlier(&lines, now + 60);
            assert!(titles(&s).is_empty() && s.is_over(now + 60));
            // They go on mining.
            s.add(&mines(200 + 2 * BREAK, 50));
            assert_eq!(titles(&s), ["HED-GP 10:03"]);
            assert_eq!(mined(&s), [5.]);
        }
    }

    #[test]
    fn a_game_clock_that_is_ahead_brings_nothing_back() {
        let lines = [mines(30, 1_000)];
        let mut s = all(&lines);
        s.close(s.current().unwrap(), START + 10);
        s.earlier(&lines, START + 20);
        assert!(titles(&s).is_empty());
    }

    #[test]
    fn a_restart_loses_nothing() {
        // One of the morning, then one that goes on.
        let mut lines = vec![mines(-9_000, 7_770), goes(-10, "HED-GP")];
        for minute in 0..=20 {
            lines.push(mines(minute * 60, 1_000));
            lines.push(line(minute * 60, "Ana", Line::Residue { units: 200 }));
            let ore = "Mercoxit".into();
            lines.push(line(minute * 60, "Ben", Line::Yield { ore, units: 10 }));
        }
        lines.push(line(1_201, "Ben", Line::HoldFull));
        let mut before = Sessions::default();
        for (i, line) in lines.iter().enumerate() {
            before.add(line);
            if i == 10 {
                before.scanned(scan(170, 1_000_000));
            }
        }
        let now = START + 1_210;
        let mut after = restart(&before);
        // Twice, as after a change of the logs' folder.
        for _ in 0..2 {
            after.earlier(&lines, now);
            let summary = |s: &Sessions| -> Summary { s.tally.summary(now, prices()) };
            assert_eq!(summary(&after), summary(&before));
            assert_eq!(after.stamp(), before.stamp());
            assert_eq!(mined(&after), mined(&before));
        }
        // Without the file, but for the scan.
        let mut anew = Sessions::default();
        anew.earlier(&lines, now);
        assert_eq!(titles(&anew), titles(&before));
    }

    #[test]
    fn one_the_logs_do_not_have_any_more_stays() {
        let mut s = all(&[mines(0, 1_000), mines(600, 1_000)]);
        s.scanned(scan(700, 5_000));
        let mut s = restart(&s);
        // Days later, with and without something new.
        s.earlier(&[], START + 50 * HOUR);
        assert_eq!(mined(&s), [200.]);
        s.earlier(&[mines(49 * HOUR, 10)], START + 50 * HOUR);
        assert_eq!(mined(&s), [200., 1.]);
        s.earlier(&[mines(49 * HOUR, 10)], START + 50 * HOUR);
        assert_eq!(mined(&s), [200., 1.]);
    }

    #[test]
    fn one_goes_on_while_dopamisk_is_closed() {
        let lines: Vec<Mined> = (0..6).map(|i| mines(i * 1_800, 100)).collect();
        let mut s = restart(&all(&lines[..2]));
        s.earlier(&lines, START + 5 * HOUR);
        assert_eq!(mined(&s), [60.]);
    }

    #[test]
    fn the_oldest_goes_after_eight() {
        let mut s = Sessions::default();
        for i in 0..10 {
            s.add(&mines(i * 2 * BREAK, 10 * (i as u64 + 1)));
        }
        let kept: Vec<f64> = (3..=10).map(f64::from).collect();
        assert_eq!(mined(&s), kept);
        s.begin(START + 40 * HOUR);
        assert_eq!(titles(&s).len(), MOST);
    }

    #[test]
    fn an_old_one_asks_for_nothing() {
        let mut s = all(&[goes(0, "HED-GP")]);
        s.scanned(scan(10, 100_000));
        // The first says what was mined before it: no part of the pace.
        for minute in 1..=11 {
            s.add(&mines(minute * 60, 1_000));
        }
        s.add(&line(700, "Ana", Line::HoldFull));
        s.add(&goes(710, "Jita"));
        s.begin(START + 720);
        let kept = s.ended(0, START + 730).unwrap().summary(prices());
        assert_eq!(kept.rate.unwrap().m3, 6_000.);
        assert_eq!(kept.miners[0].rate, kept.rate);
        assert!(!kept.miners[0].is_active());
        let left = kept.left.unwrap();
        assert!(!left.moved && !left.is_old && left.again.is_none() && left.time.is_none());
        assert_eq!(left.left.m3, 8_900.);
    }

    #[test]
    fn each_has_its_own_terms() {
        let terms = |prices, buyer_pays| Terms { prices, buyer_pays };
        let mut s = all(&[mines(0, 1_000)]);
        let first = s.current();
        // Those of the settings are for what begins from then on.
        s.usual = terms(Priced::Raw, 90);
        assert_eq!(s.terms(first), Terms::default());
        s.begin(START + 30);
        s.begin(START + 40);
        let second = s.current();
        assert_eq!(s.terms(second), terms(Priced::Raw, 90));
        s.usual = Terms::default();
        // One that ended can be told as well, and a restart keeps both.
        s.set_terms(first.unwrap(), terms(Priced::Compressed, 80));
        s.add(&mines(100, 10));
        let mut s = restart(&s);
        s.earlier(&[mines(0, 1_000), mines(100, 10)], START + 200);
        assert_eq!(s.terms(first), terms(Priced::Compressed, 80));
        assert_eq!(s.terms(second), terms(Priced::Raw, 90));
        assert_eq!(s.terms(None), Terms::default());
        // A file from before there were any.
        let label = r#"{"id":1,"began":null,"place":null}"#;
        assert!(serde_json::from_str::<Label>(label)
            .unwrap()
            .terms
            .is_usual());
    }

    fn near(id: &str, name: &str) -> Near {
        Near {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_scan_from_before_anything_was_mined() {
        let mut s = Sessions::default();
        s.scanned(scan(0, 1_000));
        let mut closed = scan(5, 1_000);
        closed.survey.closed = vec![ore("Scordite")];
        let fresh = s.fresh(0).unwrap();
        assert!(fresh.is_still && !fresh.is_declined && fresh.site.is_none());
        s.decline(0);
        s.add(&mines(20, 100));
        s.scanned(scan(30, 900));
        let fresh = s.fresh(0).unwrap();
        assert_eq!(fresh.scan.survey.ores[&ore("Veldspar")], 1_000, "the first");
        assert!(!fresh.is_still && fresh.is_declined);
        assert_eq!(s.set_kind(0, Some("Small Veldspar Deposit".into())), None);
        let named = s.fresh(0).unwrap().site;
        assert_eq!(named.as_deref(), Some("Small Veldspar Deposit"));
        let mut s = Sessions::default();
        s.scanned(closed);
        assert_eq!(s.fresh(0), None, "a closed group");
        let mut s = Sessions::default();
        s.add(&mines(0, 100));
        s.scanned(scan(10, 1_000));
        assert_eq!(s.fresh(0), None, "mined before");
    }

    #[test]
    fn sites_it_could_be() {
        let could = could_be(&[ore("Veldspar")]);
        assert_eq!(
            could[..3],
            [
                "Large Veldspar Deposit",
                "Small Veldspar Deposit",
                "Veldspar Deposit"
            ]
        );
        assert!(could.contains(&"Large Asteroid Cluster"));
        let is = |name: &&str| name.contains("Array") || name.contains("Arkonor");
        assert!(!could.iter().any(is));
        let ice = could_be(&[ore("Glare Crust")]);
        assert!(ice.contains(&"Shattered Ice Field"));
        assert!(!could.iter().any(|name| ice.contains(name)));
    }

    #[test]
    fn a_scan_is_surely_of_a_site() {
        let hed = system("HED-GP");
        let site = |id| near(id, "Large Veldspar Deposit");
        let sure = |s: &Sessions| s.scanned_site().map(|(_, site)| site.id.clone());
        let mut s = Sessions::default();
        s.scanned(scan(0, 1_000));
        assert_eq!(sure(&s), None);
        s.probed(site("ABC-123"), hed, START + AT_ONCE);
        assert_eq!(sure(&s).as_deref(), Some("ABC-123"));
        // Gone to another: the scan isn't of that.
        s.probed(site("DEF-456"), hed, START + AT_ONCE);
        assert_eq!(sure(&s), None);
        let mut s = Sessions::default();
        s.probed(site("ABC-123"), hed, START - AT_ONCE - 1);
        s.scanned(scan(0, 1_000));
        assert_eq!(sure(&s), None, "too long ago");
    }

    #[test]
    fn it_is_called_after_its_site() {
        let hed = system("HED-GP");
        let site = || near("ABC-123", "Large Veldspar Deposit");
        let usual = || Sessions {
            form: names::USUAL.into(),
            ..Sessions::default()
        };
        let called = "HED-GP - ABC-123 - Large Veldspar Deposit";
        // Copied before the scan, after it, and before the first ore.
        let mut s = usual();
        s.probed(site(), hed, START);
        assert!(titles(&s).is_empty());
        s.scanned(scan(60, 1_000));
        assert_eq!(titles(&s), [called]);
        let mut s = usual();
        s.scanned(scan(0, 1_000));
        assert_eq!(titles(&s), ["HED-GP 08:00"]);
        s.probed(site(), hed, START + 60);
        assert_eq!(titles(&s), [called]);
        // It keeps that one, whoever goes elsewhere.
        s.probed(near("DEF-456", "Veldspar Deposit"), hed, START + 90);
        assert_eq!(titles(&s), [called]);
        let mut s = usual();
        s.probed(site(), hed, START);
        s.add(&goes(10, "HED-GP"));
        s.add(&mines(20, 100));
        assert_eq!(titles(&s), [called]);
        // Not of another system, of other ores, or of long ago.
        for (site, place, at) in [
            (site(), system("Jita"), 0),
            (near("ABC-123", "Large Mercoxit Deposit"), hed, 0),
            (site(), hed, -LATELY - 1),
        ] {
            let mut s = usual();
            s.probed(site, place, START + at);
            s.scanned(scan(0, 1_000));
            assert_eq!(titles(&s), ["HED-GP 08:00"]);
        }
    }

    #[test]
    fn a_typed_name_wins() {
        let mut s = all(&[goes(0, "HED-GP"), mines(10, 1_000)]);
        let id = s.current().unwrap();
        s.rename(id, " Friday Op ");
        s.probed(
            near("ABC-123", "Veldspar Deposit"),
            system("HED-GP"),
            START + 20,
        );
        s.form = "{id}".into();
        let mut s = restart(&s);
        s.form = "{id}".into();
        assert_eq!(titles(&s), ["Friday Op"]);
        assert_eq!(s.tabs(START)[0].usual, "ABC-123");
        s.rename(id, " ");
        assert_eq!(titles(&s), ["ABC-123"]);
    }

    #[test]
    fn its_ores_alone_may_say_what_it_is() {
        let full = contents().of("Large Kylixium Deposit").unwrap();
        let mut scan = scan(10, 0);
        scan.survey.ores = full.ores.iter().copied().collect();
        scan.survey.each = full.ores.clone();
        let mut s = Sessions {
            form: names::USUAL.into(),
            ..Sessions::default()
        };
        s.scanned(scan);
        assert_eq!(titles(&s), ["HED-GP - Large Kylixium Deposit"]);
        let hed = system("HED-GP");
        let of = |place, site| s.of_site(place, site, START + 60);
        assert_eq!(of(hed, "Large Kylixium Deposit"), Some(0));
        assert_eq!(of(hed, "Kylixium Deposit"), None);
        assert_eq!(of(system("Jita"), "Large Kylixium Deposit"), None);
        let title = s.title_of(hed, "Hezorime Deposit");
        assert_eq!(title.text, "HED-GP - Hezorime Deposit");
        assert_eq!(titles(&s).len(), 1);
    }

    #[test]
    fn one_of_before_is_named_by_its_ores_too() {
        let full = contents().of("Large Kylixium Deposit").unwrap();
        let mut scan = scan(10, 0);
        scan.survey.ores = full.ores.iter().copied().collect();
        scan.survey.each.clear();
        let mut s = Sessions::default();
        s.scanned(scan);
        s.now.as_mut().unwrap().kind = None;
        s.begin(START + HOUR);
        let dir = std::env::temp_dir().join(format!("dopamisk-kind-{}", std::process::id()));
        let path = dir.join("mining-sessions.json");
        Sessions::save(&path, &s.text()).unwrap();
        let mut s = Sessions::load(&path).unwrap().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        s.form = names::USUAL.into();
        assert_eq!(titles(&s)[0], "HED-GP - Large Kylixium Deposit");
    }

    #[test]
    fn another_day_has_its_date() {
        assert_eq!(at(START, START + 60), "08:00");
        assert_eq!(at(START, START + 20 * HOUR), "Jan 15, 08:00");
    }
}
