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
use std::collections::HashMap;
use std::path::Path;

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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Told {
    source: Source,
    reports: Vec<Report>,
}

/// What a site is like now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    Available,
    /// Nobody saw it, but its time was over then.
    Expected(i64),
    Mined(Back),
    There,
}

impl Now {
    pub fn is_available(self) -> bool {
        matches!(self, Now::Available | Now::Expected(_))
    }
}

/// A site, from all that was said of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub name: String,
    pub kind: Kind,
    /// What's mined there, by type, as far as its name says.
    pub ores: Vec<u32>,
    /// What it has when it's full, if that's known of it there.
    pub holds: Option<&'static Full>,
    pub now: Now,
    pub respawn: Option<i64>,
    /// Whose word `now` is, and from when.
    pub source: Source,
    pub heard: i64,
}

/// What a source said before something else took its place.
#[derive(Debug, Clone)]
pub struct Undo(Told);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    told: Vec<Told>,
}

impl Book {
    /// `source` told all it knows: what it said before is over.
    pub fn replace(&mut self, source: &Source, reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = std::mem::replace(&mut told.reports, tidy(reports));
        self.undo(source, before)
    }

    /// `source` told all it knows of `systems`, and nothing of others.
    pub fn replace_in(&mut self, source: &Source, systems: &[u32], reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = told.reports.clone();
        told.reports.retain(|r| !systems.contains(&r.system));
        let mut all = tidy(reports);
        all.append(&mut told.reports);
        all.truncate(MOST);
        told.reports = all;
        self.undo(source, before)
    }

    /// `source` told of these sites, and nothing of others.
    pub fn add(&mut self, source: &Source, reports: Vec<Report>) -> Undo {
        let told = self.entry(source);
        let before = told.reports.clone();
        for report in tidy(reports) {
            let same = |r: &Report| r.system == report.system && r.name == report.name;
            match told.reports.iter().position(same) {
                Some(at) => told.reports[at] = report,
                None if told.reports.len() < MOST => told.reports.push(report),
                None => {}
            }
        }
        self.undo(source, before)
    }

    /// Forget all that `source` said.
    pub fn forget(&mut self, source: &Source) {
        self.told.retain(|t| t.source != *source);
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
        self.forget(&undo.0.source);
        self.told.push(undo.0);
        self.told.retain(|t| !t.reports.is_empty());
    }

    /// Drop what's too old to count. Whether there was any.
    pub fn expire(&mut self, now: i64) -> bool {
        let before = self.told.clone();
        for told in &mut self.told {
            let keeps = told.source.keeps();
            told.reports.retain(|r| is_fresh(keeps, r.heard, now));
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
        let mut places: HashMap<Place, (Site, bool)> = HashMap::new();
        for told in &self.told {
            let keeps = told.source.keeps();
            let mut seen: HashMap<(u32, String), usize> = HashMap::new();
            for report in &told.reports {
                if !is_fresh(keeps, report.heard, now) {
                    continue;
                }
                let name = key(&report.name);
                let nth = seen.entry((report.system, name.clone())).or_default();
                *nth += 1;
                let site = Site {
                    name: report.name.clone(),
                    kind: report.kind,
                    ores: Vec::new(),
                    holds: None,
                    now: report.state.at(now),
                    respawn: report.respawn,
                    source: told.source.clone(),
                    heard: report.heard,
                };
                let tells = report.state != State::There;
                let place = places.entry((report.system, name, *nth));
                place
                    .and_modify(|(best, best_tells)| {
                        let respawn = best.respawn.or(site.respawn);
                        if (tells, site.heard) > (*best_tells, best.heard) {
                            (*best, *best_tells) = (site.clone(), tells);
                        }
                        best.respawn = best.respawn.or(respawn);
                    })
                    .or_insert((site, tells));
            }
        }
        let mut systems: HashMap<u32, Vec<Site>> = HashMap::new();
        for ((system, ..), (mut site, _)) in places {
            site.ores = eve_data::sites().ores(&site.name);
            let all = &eve_data::universe().systems;
            let at = all.binary_search_by_key(&system, |s| s.id);
            // Somewhere unknown it isn't null security.
            let security = at.map_or(1.0, |i| all[i].security);
            site.holds = eve_data::contents().at(&site.name, security);
            systems.entry(system).or_default().push(site);
        }
        for sites in systems.values_mut() {
            sites.sort_by(|a, b| (a.now.order(), &a.name).cmp(&(b.now.order(), &b.name)));
        }
        systems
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
                [back, keeps.map(|k| r.heard + k + 1)]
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
            });
            self.told.len() - 1
        });
        &mut self.told[at]
    }

    fn undo(&mut self, source: &Source, reports: Vec<Report>) -> Undo {
        self.told.retain(|t| !t.reports.is_empty());
        Undo(Told {
            source: source.clone(),
            reports,
        })
    }
}

impl State {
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
        }
    }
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
            site.holds.map(|full| full.name.as_str())
        };
        assert_eq!(holds(HED_GP, 0), Some("Pristine White Glaze Belt"));
        assert_eq!(holds(JITA, 0), Some("White Glaze Belt"));
        assert_eq!(holds(JITA, 1), Some("Large Hezorime Deposit"));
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
        book.forget(&page());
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
