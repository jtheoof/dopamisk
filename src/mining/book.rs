//! What the sources said of the sites, and what's known of each now.
//!
//! The newest word on a site counts, whoever it's from. Nobody tells when a
//! mined out site is back: once its time is over it's available again, as
//! far as one can expect. That's worked out when it's read, so timers run
//! on with Dopamisk closed.

use crate::eve_data::contents::Full;
use crate::eve_data::{
    self,
    sites::{key, Kind},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

const DAY: i64 = 24 * 3600;
/// The most sites one source can tell of.
pub const MOST: usize = 2000;
/// The longest name kept, in characters.
const LONGEST: usize = 80;

/// Who told.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Probe Scanner results copied in the game.
    Scan,
    /// A sovereignty hub's upgrades copied in the game.
    Hub,
    /// A table copied from anywhere.
    Copied,
    /// One set up in the settings, by its ID there.
    Set(String),
}

impl Source {
    /// The player copied it, and can take it out again.
    pub fn is_copied(&self) -> bool {
        !matches!(self, Source::Set(_))
    }

    /// How long its word counts, in seconds. Anomalies come and go; a hub's
    /// upgrades stay until the next copy.
    fn keeps(&self) -> Option<i64> {
        match self {
            Source::Scan => Some(DAY),
            Source::Hub => None,
            Source::Copied | Source::Set(_) => Some(7 * DAY),
        }
    }
}

/// When a mined out site is there again, Unix time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Back {
    At(i64),
    /// Then at the latest: when it was mined isn't known.
    By(i64),
    Unknown,
}

impl Back {
    /// Of a site said to be mined out at `heard`, that takes `respawn`
    /// seconds to come back.
    pub fn by(heard: i64, respawn: Option<i64>) -> Back {
        respawn.map_or(Back::Unknown, |r| Back::By(heard + r))
    }

    fn time(self) -> Option<i64> {
        match self {
            Back::At(t) | Back::By(t) => Some(t),
            Back::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Available,
    Mined(Back),
    /// The system has it, such as an upgrade of its hub, and nobody said
    /// whether it's mined out.
    There,
}

/// What a source said of one site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The system's EVE ID.
    pub system: u32,
    pub name: String,
    pub kind: Kind,
    pub state: State,
    /// How long it takes to come back, in seconds.
    pub respawn: Option<i64>,
    /// Unix time.
    pub heard: i64,
    /// Since when the source says the same: a website is asked again and
    /// again. None for as long as `heard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// What the Probe Scanner tells it by: "ABC-123".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl Report {
    fn since(&self) -> i64 {
        self.since.unwrap_or(self.heard)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Told {
    source: Source,
    reports: Vec<Report>,
    /// The systems of which it told all there is, by their EVE IDs, and when:
    /// what isn't among its reports of one wasn't there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    whole: Vec<(u32, i64)>,
}

/// What a site is like now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    Available,
    /// Nobody saw it, but its time was over then.
    Expected(i64),
    Mined(Back),
    There,
    /// Somebody else said it's there, before the player's own scan, at that
    /// time, didn't have it.
    Missing(i64),
}

impl Now {
    pub fn is_available(self) -> bool {
        matches!(self, Now::Available | Now::Expected(_))
    }
}

/// What one source says of a site.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub source: Source,
    /// As it calls the site.
    pub name: String,
    pub now: Now,
    pub heard: i64,
    pub id: Option<String>,
    respawn: Option<i64>,
    since: i64,
    kind: Kind,
}

/// A site, from all that was said of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// The game's, if that's known.
    pub name: String,
    /// The hub upgrade it's from, if a source calls it by that.
    pub upgrade: Option<String>,
    pub kind: Kind,
    /// What's mined there, by type, as far as its name says.
    pub ores: Vec<u32>,
    /// What it has when it's full, if that's known of it there.
    pub holds: Option<Arc<Full>>,
    pub now: Now,
    pub respawn: Option<i64>,
    /// Whose word `now` is, and from when.
    pub source: Source,
    pub heard: i64,
    /// What each source says, that one's first.
    pub words: Vec<Word>,
}

/// What sources said before something else took its place.
#[derive(Debug, Clone)]
pub struct Undo(Vec<Told>);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    told: Vec<Told>,
}

impl Book {
    /// `source` told all it knows: what it said before is over.
    pub fn replace(&mut self, source: &Source, reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = told.clone();
        told.reports = tidy(reports);
        if let Source::Set(_) = source {
            told.go_on(&before.reports);
        }
        told.whole.clear();
        self.undo(before)
    }

    /// `source` told all it knows of `systems`, and nothing of others.
    pub fn replace_in(&mut self, source: &Source, systems: &[u32], reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = told.clone();
        told.reports.retain(|r| !systems.contains(&r.system));
        told.whole.retain(|(system, _)| !systems.contains(system));
        let mut all = tidy(reports);
        all.append(&mut told.reports);
        all.truncate(MOST);
        told.reports = all;
        self.undo(before)
    }

    /// What `source` just told of `system`, at `at`, is all there is.
    pub fn is_whole(&mut self, source: &Source, system: u32, at: i64) {
        self.entry(source).whole.push((system, at));
    }

    /// `source` told of these sites, and nothing of others.
    pub fn add(&mut self, source: &Source, reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = told.clone();
        for report in tidy(reports) {
            let same = |r: &Report| r.system == report.system && r.name == report.name;
            match told.reports.iter().position(same) {
                Some(at) => told.reports[at] = report,
                None if told.reports.len() < MOST => told.reports.push(report),
                None => {}
            }
        }
        self.undo(before)
    }

    /// Forget what the player copied of the site that these are of, in
    /// `system`. A scan of the whole system is as it was without it.
    pub fn remove(&mut self, system: u32, words: &[Word]) -> Undo {
        self.leave_out(|told| {
            for word in words.iter().filter(|w| w.source == told.source) {
                let is_it =
                    |r: &Report| r.system == system && r.name == word.name && r.id == word.id;
                if let Some(at) = told.reports.iter().position(is_it) {
                    told.reports.remove(at);
                }
            }
        })
    }

    /// Forget all that the player copied in `system`.
    pub fn remove_in(&mut self, system: u32) -> Undo {
        self.leave_out(|told| {
            told.reports.retain(|r| r.system != system);
            told.whole.retain(|(whole, _)| *whole != system);
        })
    }

    /// Change what was copied.
    fn leave_out(&mut self, change: impl Fn(&mut Told)) -> Undo {
        let copied = self.told.iter_mut().filter(|t| t.source.is_copied());
        let before = copied.map(|told| {
            let before = told.clone();
            change(told);
            before
        });
        let before = before.collect();
        self.told
            .retain(|t| !t.reports.is_empty() || !t.whole.is_empty());
        Undo(before)
    }

    /// The systems of which something was copied, by their EVE IDs.
    pub fn copied_in(&self) -> HashSet<u32> {
        let copied = self.told.iter().filter(|t| t.source.is_copied());
        let systems = copied.flat_map(|t| {
            let whole = t.whole.iter().map(|(system, _)| *system);
            t.reports.iter().map(|r| r.system).chain(whole)
        });
        systems.collect()
    }

    /// Forget the websites that aren't among `ids`. Whether there were any.
    pub fn keep_sets(&mut self, ids: &[String]) -> bool {
        let before = self.told.len();
        self.told
            .retain(|t| !matches!(&t.source, Source::Set(id) if !ids.contains(id)));
        self.told.len() != before
    }

    /// When `source` last told something.
    pub fn heard(&self, source: &Source) -> Option<i64> {
        let told = self.told.iter().find(|t| t.source == *source)?;
        told.reports.iter().map(|r| r.heard).max()
    }

    /// As it was before.
    pub fn take_back(&mut self, undo: Undo) {
        for before in undo.0 {
            self.told.retain(|t| t.source != before.source);
            self.told.push(before);
        }
        self.told.retain(|t| !t.reports.is_empty());
    }

    /// Drop what's too old to count. Whether there was any.
    pub fn expire(&mut self, now: i64) -> bool {
        let before = self.told.clone();
        for told in &mut self.told {
            let keeps = told.source.keeps();
            told.reports.retain(|r| is_fresh(keeps, r.heard, now));
            told.whole.retain(|(_, at)| is_fresh(keeps, *at, now));
        }
        self.told.retain(|t| !t.reports.is_empty());
        self.told != before
    }

    /// How many sites `source` told of, and in how many systems.
    pub fn count(&self, source: &Source) -> (usize, usize) {
        let told = self.told.iter().find(|t| t.source == *source);
        told.map_or((0, 0), |t| count(&t.reports))
    }

    /// How many sites `source` told of in `system`.
    pub fn count_in(&self, source: &Source, system: u32) -> usize {
        let told = self.told.iter().find(|t| t.source == *source);
        let there = told.map(|t| t.reports.iter().filter(|r| r.system == system));
        there.map_or(0, Iterator::count)
    }

    /// The sites of each system, by its EVE ID: those available first, then
    /// the next to be back.
    pub fn sites(&self, now: i64) -> HashMap<u32, Vec<Site>> {
        // Of several sites with one name, a source's first is another's too.
        type Place = (u32, String, usize);
        let mut places: HashMap<Place, Vec<Word>> = HashMap::new();
        for told in &self.told {
            let keeps = told.source.keeps();
            let fresh = told.reports.iter();
            let fresh = fresh.filter(|r| is_fresh(keeps, r.heard, now));
            // Those there first, for one to be the same as another source's.
            let (there, gone): (Vec<_>, Vec<_>) =
                fresh.partition(|r| r.state.at(now).is_available());
            let mut seen: HashMap<(u32, String), usize> = HashMap::new();
            for report in there.into_iter().chain(gone) {
                let security = security_of(report.system);
                let name = eve_data::contents().in_game(&report.name, security);
                let name = key(name.unwrap_or(&report.name));
                let nth = seen.entry((report.system, name.clone())).or_default();
                *nth += 1;
                let word = Word {
                    source: told.source.clone(),
                    name: report.name.clone(),
                    now: report.state.at(now),
                    heard: report.heard,
                    id: report.id.clone(),
                    respawn: report.respawn,
                    since: report.since(),
                    kind: report.kind,
                };
                let place = places.entry((report.system, name, *nth));
                place.or_default().push(word);
            }
        }
        let mut systems: HashMap<u32, Vec<Site>> = HashMap::new();
        for ((system, ..), words) in places {
            let site = self.site(system, words, now);
            systems.entry(system).or_default().push(site);
        }
        for sites in systems.values_mut() {
            sites.sort_by(|a, b| (a.now.order(), &a.name).cmp(&(b.now.order(), &b.name)));
        }
        systems
    }

    /// The site that all of `words` are of.
    fn site(&self, system: u32, mut words: Vec<Word>, now: i64) -> Site {
        // Whose word is the newest, of those that tell.
        words.sort_by_key(|w| std::cmp::Reverse((w.now != Now::There, w.since)));
        let (contents, security) = (eve_data::contents(), security_of(system));
        let respawn = words.iter().find_map(|w| w.respawn);
        let best = &words[0];
        let scanned = self.scanned_whole(system, now);
        let is_scanned = words.iter().any(|w| w.source == Source::Scan);
        let state = match (scanned.filter(|_| !is_scanned), best.now) {
            (Some(at), Now::Available | Now::There) if best.since <= at => {
                let back = respawn.map(|r| at + r).filter(|back| *back <= now);
                back.map_or(Now::Missing(at), Now::Expected)
            }
            (Some(at), Now::Expected(back)) if back <= at => Now::Missing(at),
            (_, state) => state,
        };
        let named = contents.in_game(&best.name, security);
        let name = named.map_or_else(|| best.name.clone(), str::to_string);
        let mut upgrade = words.iter().filter(|w| contents.is_array(&w.name));
        Site {
            upgrade: upgrade.next().map(|w| w.name.clone()),
            kind: best.kind,
            ores: eve_data::sites().ores(&name),
            holds: contents.at(&name, security).cloned(),
            now: state,
            respawn,
            source: best.source.clone(),
            heard: best.heard,
            name,
            words,
        }
    }

    /// When the player last copied all that there is in `system`.
    fn scanned_whole(&self, system: u32, now: i64) -> Option<i64> {
        let told = self.told.iter().find(|t| t.source == Source::Scan)?;
        let of = told.whole.iter().filter(|(of, _)| *of == system);
        let fresh = of.filter(|(_, at)| is_fresh(Source::Scan.keeps(), *at, now));
        fresh.map(|(_, at)| *at).max()
    }

    /// When something next changes by itself: a site is back, or a word is
    /// too old.
    pub fn next_change(&self, now: i64) -> Option<i64> {
        let of = |told: &Told| {
            let keeps = told.source.keeps();
            let times = told.reports.iter().flat_map(move |r| {
                let back = match r.state {
                    State::Mined(back) => back.time(),
                    _ => None,
                };
                // Back since a scan that didn't have it.
                let scans = self.scanned_whole(r.system, now);
                let after = scans.zip(r.respawn).map(|(at, respawn)| at + respawn);
                [back, after, keeps.map(|k| r.heard + k + 1)]
            });
            times.flatten().filter(|&t| t > now).min()
        };
        self.told.iter().filter_map(of).min()
    }

    /// Nothing if the file isn't there or can't be read.
    pub fn load(path: &Path) -> Book {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_string(self)?)?;
        std::fs::rename(&tmp, path)
    }

    fn entry(&mut self, source: &Source) -> &mut Told {
        let at = self.told.iter().position(|t| t.source == *source);
        let at = at.unwrap_or_else(|| {
            self.told.push(Told {
                source: source.clone(),
                reports: Vec::new(),
                whole: Vec::new(),
            });
            self.told.len() - 1
        });
        &mut self.told[at]
    }

    fn undo(&mut self, before: Told) -> Undo {
        self.told.retain(|t| !t.reports.is_empty());
        Undo(vec![before])
    }
}

impl Told {
    /// What's said again is as old as it was the first time.
    fn go_on(&mut self, before: &[Report]) {
        let mut before: Vec<Option<&Report>> = before.iter().map(Some).collect();
        for report in &mut self.reports {
            let same = |r: &&mut Option<&Report>| {
                let is = |r: &Report| {
                    (r.system, &r.name) == (report.system, &report.name)
                        && r.state.is_still(report.state)
                };
                r.is_some_and(is)
            };
            let first = before.iter_mut().find(same).and_then(Option::take);
            if let Some(first) = first {
                report.since = Some(first.since().min(report.heard));
            }
        }
    }
}

/// A countdown in minutes isn't the same time each time it's read.
const ABOUT: i64 = 15 * 60;

impl State {
    /// Whether `now` says nothing new.
    fn is_still(self, now: State) -> bool {
        match (self, now) {
            (State::Mined(Back::At(a)), State::Mined(Back::At(b))) => (a - b).abs() <= ABOUT,
            // It's from when it was read.
            (State::Mined(Back::By(_)), State::Mined(Back::By(_))) => true,
            _ => self == now,
        }
    }

    fn at(self, now: i64) -> Now {
        match self {
            State::Available => Now::Available,
            State::There => Now::There,
            State::Mined(back) => match back.time() {
                Some(time) if time <= now => Now::Expected(time),
                _ => Now::Mined(back),
            },
        }
    }
}

impl Now {
    fn order(self) -> (u8, i64) {
        match self {
            Now::Available | Now::Expected(_) => (0, 0),
            Now::Mined(back) => (1, back.time().unwrap_or(i64::MAX)),
            Now::There => (2, 0),
            Now::Missing(_) => (3, 0),
        }
    }
}

/// Somewhere unknown it isn't null security.
pub fn security_of(system: u32) -> f32 {
    let all = &eve_data::universe().systems;
    let at = all.binary_search_by_key(&system, |s| s.id);
    at.map_or(1.0, |i| all[i].security)
}

/// How many sites, and in how many systems.
pub fn count(reports: &[Report]) -> (usize, usize) {
    let systems: std::collections::HashSet<u32> = reports.iter().map(|r| r.system).collect();
    (reports.len(), systems.len())
}

fn is_fresh(keeps: Option<i64>, heard: i64, now: i64) -> bool {
    keeps.is_none_or(|k| heard + k >= now)
}

/// What strangers wrote, cut to what's reasonable.
fn tidy(mut reports: Vec<Report>) -> Vec<Report> {
    reports.truncate(MOST);
    for report in &mut reports {
        report.name = tidy_name(&report.name);
    }
    reports
}

pub fn tidy_name(name: &str) -> String {
    let name = name.chars().filter(|c| !c.is_control());
    name.take(LONGEST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    const HOUR: i64 = 3600;
    const JITA: u32 = 30000142;
    const AMARR: u32 = 30002187;

    fn site(system: u32, name: &str, state: State, heard: i64) -> Report {
        Report {
            system,
            name: name.into(),
            kind: Kind::Ore,
            state,
            respawn: None,
            heard,
            since: None,
            id: None,
        }
    }

    fn page() -> Source {
        Source::Set("page".into())
    }

    #[test]
    fn a_mined_out_site_comes_back_by_itself() {
        let mut book = Book::default();
        let state = State::Mined(Back::At(NOW + HOUR));
        book.replace(&page(), vec![site(JITA, "Veldspar Deposit", state, NOW)]);
        let at = |now| book.sites(now)[&JITA][0].now;
        assert_eq!(at(NOW), Now::Mined(Back::At(NOW + HOUR)));
        assert_eq!(book.next_change(NOW), Some(NOW + HOUR));
        assert_eq!(at(NOW + HOUR), Now::Expected(NOW + HOUR));
        assert!(at(NOW + HOUR).is_available());
        // The word is old after a week.
        assert_eq!(book.next_change(NOW + HOUR), Some(NOW + 7 * DAY + 1));
        assert!(book.sites(NOW + 7 * DAY + 1).is_empty());
    }

    #[test]
    fn what_a_full_one_holds_there() {
        const HED_GP: u32 = 30001161;
        let mut book = Book::default();
        let of = |system, name| site(system, name, State::Available, NOW);
        let belt = |system| of(system, "White Glaze Belt");
        let array = of(JITA, "Zydrine Prospecting Array 3");
        book.replace(&page(), vec![belt(HED_GP), belt(JITA), array]);
        let sites = book.sites(NOW);
        let holds = |system, i: usize| {
            let site: &Site = &sites[&system][i];
            site.holds.as_ref().map(|full| full.name.as_str())
        };
        assert_eq!(holds(HED_GP, 0), Some("Pristine White Glaze Belt"));
        assert_eq!(holds(JITA, 0), Some("Large Hezorime Deposit"));
        assert_eq!(holds(JITA, 1), Some("White Glaze Belt"));
    }

    #[test]
    fn mined_at_an_unknown_time() {
        assert_eq!(Back::by(NOW, Some(HOUR)), Back::By(NOW + HOUR));
        assert_eq!(Back::by(NOW, None), Back::Unknown);
        let state = State::Mined(Back::Unknown);
        assert_eq!(state.at(NOW + 100 * DAY), Now::Mined(Back::Unknown));
    }

    #[test]
    fn the_newest_word_counts() {
        let mut book = Book::default();
        let name = "Veldspar Deposit";
        let mined = State::Mined(Back::At(NOW + HOUR));
        book.replace(&page(), vec![site(JITA, name, mined, NOW - 60)]);
        // However it's written.
        let seen = site(JITA, "veldspar  deposit", State::Available, NOW);
        book.replace_in(&Source::Scan, &[JITA], vec![seen]);
        // It doesn't say whether it's mined out, so it changes nothing.
        let there = site(JITA, name, State::There, NOW + 60);
        book.replace_in(&Source::Hub, &[JITA], vec![there]);
        let sites = &book.sites(NOW + 60)[&JITA];
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].now, Now::Available);
        assert_eq!(sites[0].source, Source::Scan);
        // When the scan is too old, the page's word is all there is.
        let sites = &book.sites(NOW + DAY + 1)[&JITA];
        assert_eq!(sites[0].source, page());
        // The hub's stays.
        let sites = &book.sites(NOW + 365 * DAY)[&JITA];
        assert_eq!(sites[0].now, Now::There);
    }

    const HED: u32 = 30001161;

    /// A scan of HED-GP with these, `whole` or not.
    fn scan(book: &mut Book, names: &[&str], whole: bool, at: i64) {
        let reports = names.iter().map(|n| site(HED, n, State::Available, at));
        book.replace_in(&Source::Scan, &[HED], reports.collect());
        if whole {
            book.is_whole(&Source::Scan, HED, at);
        }
    }

    fn there(book: &Book, now: i64) -> Vec<(String, Now)> {
        let sites = book.sites(now).remove(&HED).unwrap_or_default();
        sites.into_iter().map(|s| (s.name, s.now)).collect()
    }

    const LARGE: &str = "Large Kylixium Deposit";
    const ARRAY: &str = "Mexallon Prospecting Array 3";

    #[test]
    fn one_site_by_two_names_is_one() {
        let mut book = Book::default();
        scan(&mut book, &[LARGE, "Pristine White Glaze Belt"], false, NOW);
        let back = Back::At(NOW + 9 * HOUR);
        let mined = || site(HED, ARRAY, State::Mined(back), NOW + HOUR);
        let belt = || site(HED, "White Glaze Belt", State::Available, NOW + HOUR);
        book.replace(&page(), vec![mined(), belt()]);
        let ice = |now| ("Pristine White Glaze Belt".to_string(), now);
        let ore = |now| (LARGE.to_string(), now);
        let at = NOW + 2 * HOUR;
        // The website's word is the newer one.
        let said = [ice(Now::Available), ore(Now::Mined(back))];
        assert_eq!(there(&book, at), said);
        let sites = &book.sites(at)[&HED];
        let site = &sites[1];
        assert_eq!(site.upgrade.as_deref(), Some(ARRAY));
        let who: Vec<_> = site.words.iter().map(|w| (&w.source, w.now)).collect();
        let page = page();
        let both = [(&page, Now::Mined(back)), (&Source::Scan, Now::Available)];
        assert_eq!(who, both);
        assert_eq!(sites[0].upgrade, None, "no upgrade is called that");
        assert!(sites.iter().all(|s| s.holds.is_some()));
        // Until a scan after that has it, also once the website is asked again
        // and only says the same.
        scan(&mut book, &[LARGE], false, at);
        assert_eq!(there(&book, at)[0], ore(Now::Available));
        let mut again = mined();
        (again.heard, again.state) = (at + HOUR, State::Mined(Back::At(NOW + 9 * HOUR + 40)));
        book.replace(&page, vec![again]);
        assert_eq!(there(&book, at + HOUR)[0], ore(Now::Available));
        // What it says anew counts.
        let mined = State::Mined(Back::At(NOW + 14 * HOUR));
        let anew = super::tests::site(HED, ARRAY, mined, at + 2 * HOUR);
        book.replace(&page, vec![anew]);
        let back = Back::At(NOW + 14 * HOUR);
        assert_eq!(there(&book, at + 2 * HOUR)[0], ore(Now::Mined(back)));
    }

    #[test]
    fn what_a_whole_scan_has_not_is_not_there() {
        let mut book = Book::default();
        let small = "Small Veldspar Deposit";
        let web = |at| site(HED, ARRAY, State::Available, at);
        book.replace(&page(), vec![web(NOW)]);
        book.replace_in(
            &Source::Hub,
            &[HED],
            vec![site(HED, "Pyerite Prospecting Array 3", State::There, NOW)],
        );
        // Some of it says nothing of the rest.
        scan(&mut book, &[small], false, NOW + 60);
        let states = |book: &Book, now| there(book, now).into_iter().map(|(_, s)| s);
        let gone = |book: &Book, now| {
            let gone = states(book, now).filter(|s| matches!(s, Now::Missing(_)));
            gone.count()
        };
        assert_eq!(gone(&book, NOW + 120), 0);
        scan(&mut book, &[small], true, NOW + 60);
        let missing = Now::Missing(NOW + 60);
        let last = vec![
            (small.to_string(), Now::Available),
            (LARGE.to_string(), missing),
            ("Large Mordunium Deposit".to_string(), missing),
        ];
        assert_eq!(there(&book, NOW + 120), last);
        assert!(!missing.is_available());
        // The website is asked again, and says no more than before.
        book.replace(&page(), vec![web(NOW + 300)]);
        assert_eq!(gone(&book, NOW + 300), 2);
        // Mined and back since.
        let mined = State::Mined(Back::At(NOW + HOUR));
        let mut report = site(HED, ARRAY, mined, NOW + 400);
        report.respawn = Some(10 * HOUR);
        book.replace(&page(), vec![report]);
        assert_eq!(gone(&book, NOW + 2 * HOUR), 1);
        assert!(states(&book, NOW + 2 * HOUR).any(|s| s == Now::Expected(NOW + HOUR)));
        // By then it's back, as far as one can tell.
        let mut report = web(NOW);
        report.respawn = Some(10 * HOUR);
        book.replace(&page(), vec![report]);
        let back = NOW + 60 + 10 * HOUR;
        assert_eq!(gone(&book, back - 1), 2);
        assert!((NOW + 120..=back).contains(&book.next_change(NOW + 120).unwrap()));
        assert!(states(&book, back).any(|s| s == Now::Expected(back)));
        // The scan is a day old.
        assert_eq!(gone(&book, NOW + 60 + DAY + 1), 0);
    }

    #[test]
    fn two_of_one_kind_by_two_names() {
        let mut book = Book::default();
        scan(&mut book, &[LARGE], true, NOW);
        let back = Back::At(NOW + HOUR);
        let two = vec![
            site(HED, ARRAY, State::Mined(back), NOW - 60),
            site(HED, LARGE, State::Available, NOW - 60),
        ];
        book.replace(&page(), two);
        let states: Vec<Now> = there(&book, NOW).into_iter().map(|(_, s)| s).collect();
        assert_eq!(states, [Now::Available, Now::Mined(back)]);
        assert_eq!(book.sites(NOW)[&HED][0].words.len(), 2, "both say so");
    }

    #[test]
    fn copied_sites_can_be_removed() {
        let mut book = Book::default();
        let small = "Small Veldspar Deposit";
        book.replace(&page(), vec![site(HED, LARGE, State::Available, NOW)]);
        scan(&mut book, &[LARGE, small], true, NOW);
        let hub = site(AMARR, LARGE, State::There, NOW);
        book.replace(&Source::Hub, vec![hub]);
        assert_eq!(book.copied_in(), HashSet::from([HED, AMARR]));
        let all = book.clone();
        let find = |book: &Book, name: &str| -> Site {
            let sites = book.sites(NOW).remove(&HED).unwrap();
            sites.into_iter().find(|s| s.name == name).unwrap()
        };
        // Only the player's: a website's stays, and the scan hasn't got it.
        let undo = book.remove(HED, &find(&book, LARGE).words);
        assert_eq!(book.count(&Source::Scan), (1, 1));
        assert_eq!(find(&book, LARGE).now, Now::Missing(NOW));
        book.take_back(undo);
        assert_eq!(book.sites(NOW), all.sites(NOW));
        // All of a system, and only there.
        let undo = book.remove_in(HED);
        assert_eq!(find(&book, LARGE).now, Now::Available);
        assert_eq!(book.copied_in(), HashSet::from([AMARR]));
        assert_eq!(book.count(&Source::Hub), (1, 1));
        book.take_back(undo);
        assert_eq!(book.sites(NOW), all.sites(NOW));
    }

    #[test]
    fn a_whole_scan_can_be_taken_back() {
        let mut book = Book::default();
        book.replace(&page(), vec![site(HED, ARRAY, State::Available, NOW)]);
        let small = vec![site(HED, "Small Veldspar Deposit", State::Available, NOW)];
        let undo = book.replace_in(&Source::Scan, &[HED], small);
        book.is_whole(&Source::Scan, HED, NOW);
        assert_eq!(there(&book, NOW)[1].1, Now::Missing(NOW));
        book.take_back(undo);
        assert_eq!(there(&book, NOW), [(LARGE.to_string(), Now::Available)]);
    }

    #[test]
    fn two_sites_of_one_name_are_two() {
        let mut book = Book::default();
        let name = "Small Veldspar Deposit";
        let two = || vec![site(JITA, name, State::Available, NOW); 2];
        book.replace_in(&Source::Scan, &[JITA], two());
        book.replace(&page(), two());
        assert_eq!(book.sites(NOW)[&JITA].len(), 2);
    }

    #[test]
    fn a_list_replaces_the_one_before_and_can_be_taken_back() {
        let mut book = Book::default();
        let a = site(JITA, "Veldspar Deposit", State::Available, NOW);
        let b = site(AMARR, "Omber Deposit", State::Available, NOW);
        book.replace(&page(), vec![a.clone(), b.clone()]);
        assert_eq!(book.count(&page()), (2, 2));
        let undo = book.replace(&page(), vec![b.clone()]);
        assert!(!book.sites(NOW).contains_key(&JITA));
        book.take_back(undo);
        assert_eq!(book.count(&page()), (2, 2));

        // A scan is of one system only.
        let first = book.replace_in(&Source::Scan, &[JITA], vec![a]);
        book.replace_in(&Source::Scan, &[AMARR], vec![b]);
        assert_eq!(book.count(&Source::Scan), (2, 2));
        let later = site(AMARR, "Omber Deposit", State::Available, NOW + 60);
        let other = site(AMARR, "Gneiss Deposit", State::Available, NOW + 60);
        book.add(&Source::Scan, vec![later, other]);
        assert_eq!(book.count(&Source::Scan), (3, 2));
        book.replace_in(&Source::Scan, &[AMARR], vec![]);
        assert_eq!(book.count(&Source::Scan), (1, 1));
        book.take_back(first);
        assert_eq!(book.count(&Source::Scan), (0, 0));
        assert!(book.keep_sets(&[]));
        assert_eq!(book, Book::default());
    }

    #[test]
    fn available_first_then_the_next_to_be_back() {
        let mut book = Book::default();
        let mined = |hours| State::Mined(Back::At(NOW + hours * HOUR));
        let reports = vec![
            site(JITA, "A", State::There, NOW),
            site(JITA, "B", State::Mined(Back::Unknown), NOW),
            site(JITA, "C", mined(5), NOW),
            site(JITA, "D", mined(2), NOW),
            site(JITA, "E", State::Available, NOW),
        ];
        book.replace(&page(), reports);
        let sites = &book.sites(NOW)[&JITA];
        let names: Vec<&str> = sites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["E", "D", "C", "B", "A"]);
    }

    #[test]
    fn kept_in_a_file() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("cache/mining.json");
        assert_eq!(Book::load(&path), Book::default());
        let mut book = Book::default();
        let mined = State::Mined(Back::By(NOW + HOUR));
        let long = "x".repeat(500) + "\u{1b}[31m";
        book.replace(&page(), vec![site(JITA, &long, mined, NOW)]);
        book.replace(
            &Source::Hub,
            vec![site(JITA, "\u{7}Omber Deposit", State::There, NOW)],
        );
        book.save(&path).unwrap();
        let read = Book::load(&path);
        assert_eq!(read, book);
        let sites = &read.sites(NOW)[&JITA];
        assert_eq!(sites[0].name.len(), LONGEST);
        assert_eq!(sites[1].name, "Omber Deposit");
        std::fs::write(&path, "{").unwrap();
        assert_eq!(Book::load(&path), Book::default());
        let mut old = read;
        assert!(old.expire(NOW + 8 * DAY));
        assert!(!old.expire(NOW + 8 * DAY));
        assert_eq!(old.count(&Source::Hub), (1, 1));
    }
}
