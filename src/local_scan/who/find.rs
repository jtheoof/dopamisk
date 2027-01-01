//! Who the names read belong to.
//!
//! A name counts once EVE has a pilot of that very name; in the overview
//! who they fly for has to match too, when it's shown. One that may have
//! been cut is completed from those known to be in Local, if it can only be
//! one of them. My own characters are left out before anything is asked,
//! and each name is asked about once.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::rows::{Flying, Name};
use super::About;
use super::{Read, Report, Sighting, Sure, Told, Trouble, LATE, READ_FOR};
use crate::eve_api::Api;
use crate::local_scan::Watch;
use crate::pilots::groups::{GroupId, Groups};

/// How long what EVE said is taken for true, and who was there is
/// remembered.
const REMEMBER: Duration = Duration::from_secs(30 * 60);
/// What EVE didn't answer is asked again after that.
const RETRY: Duration = Duration::from_secs(60);

/// What's asked of EVE.
pub trait Eve {
    /// Who has these names: their ID, and the name as EVE writes it. None
    /// for nobody; not in the answer if EVE didn't say.
    fn pilots(&self, names: &[String]) -> HashMap<String, Option<(u64, String)>>;
    /// The tickers of their corporation and their alliance, likewise.
    fn tickers(&self, pilots: &[u64]) -> HashMap<u64, Vec<String>>;
}

/// The longest to wait when the servers said to slow down.
const PATIENCE: Duration = Duration::from_secs(15);

/// EVE itself, through ESI. It waits for the network.
pub struct Online;

impl Online {
    /// ESI, once it may be asked. None: not soon.
    fn ready() -> Option<&'static Api> {
        let api = Api::shared();
        let wait = api.quiet_for().unwrap_or_default();
        (wait < PATIENCE).then(|| {
            std::thread::sleep(wait);
            api
        })
    }
}

impl Eve for Online {
    fn pilots(&self, names: &[String]) -> HashMap<String, Option<(u64, String)>> {
        let Some(api) = Online::ready() else {
            return HashMap::new();
        };
        let found = api.pilots(names).into_iter();
        found
            .map(|(name, pilot)| (name, pilot.map(|p| (p.id, p.name))))
            .collect()
    }

    fn tickers(&self, pilots: &[u64]) -> HashMap<u64, Vec<String>> {
        let Some(api) = Online::ready() else {
            return HashMap::new();
        };
        let (groups, until) = (Groups::shared(), Instant::now() + PATIENCE);
        let sides = api.affiliations(pilots);
        let tickers = sides.into_iter().filter_map(|(pilot, side)| {
            let corporation = Some(GroupId::Corporation(side.corporation));
            let of = corporation
                .into_iter()
                .chain(side.alliance.map(GroupId::Alliance));
            let in_time = || Instant::now() < until;
            let tickers = of.map(|id| {
                let group = in_time().then(|| groups.get_now(id, api))?;
                Some(group?.ticker)
            });
            Some((pilot, tickers.collect::<Option<Vec<String>>>()?))
        });
        let tickers = tickers.collect();
        groups.save();
        tickers
    }
}

/// What's known of an alert while its pictures come.
struct Case {
    told: Arc<Told>,
    /// My characters, in lowercase.
    mine: HashSet<String>,
    /// Those with a name, from all pictures.
    named: Vec<(Name, Flying)>,
    /// The pilots in the picture that had the most of them, and how many
    /// rows more.
    most: (Vec<Flying>, u32),
    /// Not only pilots are there.
    mixed: bool,
    /// The most rats that any picture had.
    rats: u32,
    /// Who they are, by the name read.
    who: HashMap<String, (u64, String, Sure)>,
    trouble: Option<Trouble>,
    end: Instant,
    sent: Option<Report>,
}

impl Case {
    /// Whether it's one of mine, or may be, when it's cut. An empty ship
    /// has its owner's name in its own: "Mia's Sabre".
    fn is_mine(&self, name: &Name) -> bool {
        let text = name.text.to_lowercase();
        self.mine.iter().any(|mine| {
            let after = text.strip_prefix(mine.as_str());
            let named = after.is_some_and(|a| !a.starts_with(char::is_alphanumeric));
            named || (!name.whole && mine.contains(&text))
        })
    }

    fn add(&mut self, read: &Read) {
        let not_mine = |p: &&Flying| p.name.as_ref().is_none_or(|n| !self.is_mine(n));
        let pilots: Vec<Flying> = read.pilots.iter().filter(not_mine).cloned().collect();
        for pilot in &pilots {
            let Some(name) = &pilot.name else { continue };
            match self.named.iter_mut().find(|(n, _)| n.text == name.text) {
                // They may have changed ships.
                Some(known) => *known = (name.clone(), pilot.clone()),
                None => self.named.push((name.clone(), pilot.clone())),
            }
        }
        self.mixed |= read.others > 0;
        self.rats = self.rats.max(read.rats);
        self.trouble = match (&self.trouble, read.trouble) {
            // One good picture is enough.
            (_, None) => None,
            (None, Some(_)) if !self.named.is_empty() || self.mixed => None,
            (_, trouble) => trouble,
        };
        let count = |(pilots, more): &(Vec<Flying>, u32)| pilots.len() as u32 + more;
        let now = (pilots, read.unread);
        if count(&now) >= count(&self.most) {
            self.most = now;
        }
    }

    fn report(&self, before: Option<&HashMap<u64, Instant>>, is_last: bool) -> Report {
        let mut seen: Vec<Sighting> = Vec::new();
        for (name, pilot) in &self.named {
            let Some((id, known_as, sure)) = self.who.get(&name.text) else {
                continue;
            };
            if seen.iter().all(|s| s.pilot != *id) {
                seen.push(Sighting {
                    pilot: *id,
                    name: known_as.clone(),
                    ship: pilot.ship,
                    sure: *sure,
                    is_new: before.is_none_or(|b| !b.contains_key(id)),
                });
            }
        }
        seen.sort_by_key(|s| !s.is_new);
        let is_known = |p: &&Flying| {
            let name = p.name.as_ref();
            name.is_some_and(|n| self.who.contains_key(&n.text))
        };
        let (pilots, more) = &self.most;
        let unknown: Vec<&Flying> = pilots.iter().filter(|p| !is_known(p)).collect();
        let others = match self.told.watch {
            Watch::Local => {
                let all = self.told.count.max(pilots.len() as u32 + more);
                all.saturating_sub(seen.len() as u32)
            }
            // What couldn't be read among rats may be one.
            Watch::Grid if self.mixed => unknown.len() as u32,
            Watch::Grid => unknown.len() as u32 + more,
        };
        Report {
            told: Told::clone(&self.told),
            ships: unknown.iter().filter_map(|p| p.ship).collect(),
            seen,
            others,
            rats: self.rats,
            is_last,
        }
    }
}

#[derive(Default)]
pub struct Finder {
    cases: Vec<Case>,
    /// Who was at a place at its last alerts, for each watcher.
    before: HashMap<About, HashMap<u64, Instant>>,
    /// Who is in a system's Local, by ID.
    there: HashMap<String, HashMap<u64, (String, Instant)>>,
    /// What EVE said of a name. None: nobody's, not as it's written.
    known: HashMap<String, (Instant, Option<u64>)>,
    tickers: HashMap<u64, (Instant, Vec<String>)>,
    /// When EVE didn't answer: for a name, and for who a pilot flies for.
    no_name: HashMap<String, Instant>,
    no_tickers: HashMap<u64, Instant>,
}

impl Finder {
    /// When the next alert is over.
    pub fn next_end(&self) -> Option<Instant> {
        self.cases.iter().map(|c| c.end).min()
    }

    /// Forget the alerts of a watcher whose names aren't wanted.
    pub fn only(&mut self, wanted: impl Fn(Watch) -> bool) {
        self.cases.retain(|c| wanted(c.told.watch));
    }

    /// Something was read for this alert, in a picture from `at`. `mine`: my
    /// characters, in lowercase.
    pub fn saw(&mut self, told: &Arc<Told>, read: &Read, mine: HashSet<String>, at: Instant) {
        let about = told.about();
        let case = self.cases.iter().position(|c| c.told.about() == about);
        let case = match case {
            Some(i) if self.cases[i].told.alert > told.alert => return,
            Some(i) if self.cases[i].told.alert == told.alert => i,
            other => {
                if let Some(old) = other {
                    let old = self.cases.remove(old);
                    self.remember(&old, at);
                }
                self.cases.push(Case {
                    told: Arc::clone(told),
                    mine: HashSet::new(),
                    named: Vec::new(),
                    most: Default::default(),
                    mixed: false,
                    rats: 0,
                    who: HashMap::new(),
                    trouble: Some(Trouble::Nothing),
                    end: at + READ_FOR + LATE,
                    sent: None,
                });
                self.cases.len() - 1
            }
        };
        let case = &mut self.cases[case];
        case.mine = mine;
        case.add(read);
    }

    /// Who was there is no news at the next alert.
    fn remember(&mut self, case: &Case, now: Instant) {
        let before = self.before.entry(case.told.about()).or_default();
        before.extend(case.who.values().map(|(id, ..)| (*id, now)));
    }

    /// Find out who the names read are, asking about those not known yet.
    pub fn ask(&mut self, eve: &dyn Eve) {
        let now = Instant::now();
        self.forget(now);
        // Local first: it completes what's cut in the overview.
        for watch in [Watch::Local, Watch::Grid] {
            self.ask_names(watch, eve, now);
            self.ask_tickers(watch, eve, now);
            self.tell(watch, now);
        }
    }

    fn forget(&mut self, now: Instant) {
        let fresh = |at: &Instant, age| now.saturating_duration_since(*at) < age;
        self.known.retain(|_, (at, _)| fresh(at, REMEMBER));
        self.tickers.retain(|_, (at, _)| fresh(at, REMEMBER));
        self.no_name.retain(|_, at| fresh(at, RETRY));
        self.no_tickers.retain(|_, at| fresh(at, RETRY));
        self.before.retain(|_, b| {
            b.retain(|_, at| fresh(at, REMEMBER));
            !b.is_empty()
        });
        self.there.retain(|_, t| {
            t.retain(|_, (_, at)| fresh(at, REMEMBER));
            !t.is_empty()
        });
    }

    /// The names of the alerts of `watch` that aren't settled, and are to be.
    fn open(&self, watch: Watch) -> impl Iterator<Item = (&Case, &Name, &Flying)> {
        let is_asked = move |c: &&Case| c.told.watch == watch && c.told.names;
        let cases = self.cases.iter().filter(is_asked);
        cases.flat_map(|case| {
            let open = case.named.iter();
            let open = open.filter(|(name, _)| !case.who.contains_key(&name.text));
            open.map(move |(name, pilot)| (case, name, pilot))
        })
    }

    /// The only one in Local whose name begins like this one that's cut.
    fn completed(&self, case: &Case, name: &Name) -> Option<u64> {
        let there = self.there.get(&case.told.place).filter(|_| !name.whole)?;
        let mut fits = there.iter().filter(|(_, (n, _))| n.starts_with(&name.text));
        let first = fits.next()?;
        fits.next().is_none().then_some(*first.0)
    }

    fn ask_names(&mut self, watch: Watch, eve: &dyn Eve, now: Instant) {
        let mut names: Vec<String> = Vec::new();
        for (case, name, pilot) in self.open(watch) {
            // One that may be cut is somebody else's, but for its tickers.
            let worth = name.whole || !pilot.tickers.is_empty();
            let known = self.known.contains_key(&name.text)
                || self.no_name.contains_key(&name.text)
                || self.completed(case, name).is_some();
            if worth && !known && !names.contains(&name.text) {
                names.push(name.text.clone());
            }
        }
        if names.is_empty() {
            return;
        }
        let mut answers = eve.pilots(&names);
        for name in names {
            match answers.remove(&name) {
                Some(pilot) => {
                    // Names are read to the case of their letters.
                    let pilot = pilot.filter(|(_, n)| *n == name).map(|(id, _)| id);
                    self.known.insert(name, (now, pilot));
                }
                None => {
                    self.no_name.insert(name, now);
                }
            }
        }
    }

    /// Who a name can be, by its letters alone.
    fn by_name(&self, case: &Case, name: &Name) -> Option<(u64, Sure)> {
        let completed = self.completed(case, name).map(|id| (id, Sure::Local));
        completed.or_else(|| Some((self.known.get(&name.text)?.1?, Sure::Name)))
    }

    fn ask_tickers(&mut self, watch: Watch, eve: &dyn Eve, now: Instant) {
        let mut pilots: Vec<u64> = Vec::new();
        for (case, name, pilot) in self.open(watch) {
            let who = self
                .by_name(case, name)
                .filter(|_| !pilot.tickers.is_empty());
            let new = who
                .map(|(id, _)| id)
                .filter(|id| !self.tickers.contains_key(id) && !self.no_tickers.contains_key(id));
            pilots.extend(new);
        }
        pilots.sort_unstable();
        pilots.dedup();
        if pilots.is_empty() {
            return;
        }
        let mut answers = eve.tickers(&pilots);
        for id in pilots {
            match answers.remove(&id) {
                Some(tickers) => {
                    self.tickers.insert(id, (now, tickers));
                }
                None => {
                    self.no_tickers.insert(id, now);
                }
            }
        }
    }

    /// Settle who can be, by what's known now.
    fn tell(&mut self, watch: Watch, now: Instant) {
        let mut settled: Vec<(u64, String, (u64, String, Sure))> = Vec::new();
        for (case, name, pilot) in self.open(watch) {
            let Some((id, sure)) = self.by_name(case, name) else {
                continue;
            };
            let sure = match &pilot.tickers[..] {
                [] if sure == Sure::Name && !name.whole => continue,
                [] => sure,
                read => {
                    let theirs = self.tickers.get(&id).map(|(_, t)| t);
                    if !theirs.is_some_and(|t| read.iter().all(|r| t.contains(r))) {
                        continue;
                    }
                    match sure {
                        Sure::Local => sure,
                        _ => Sure::Tickers,
                    }
                }
            };
            let there = self.there.get(&case.told.place);
            let full = match (sure, there.and_then(|t| t.get(&id))) {
                (Sure::Local, Some((full, _))) => full.clone(),
                _ => name.text.clone(),
            };
            settled.push((case.told.alert, name.text.clone(), (id, full, sure)));
        }
        for (alert, text, who) in settled {
            let Some(case) = self.cases.iter_mut().find(|c| c.told.alert == alert) else {
                continue;
            };
            if watch == Watch::Local {
                let there = self.there.entry(case.told.place.clone()).or_default();
                there.insert(who.0, (who.1.clone(), now));
            }
            case.who.insert(text, who);
        }
    }

    /// What's new to say. `over`: the time, once nothing more waits to be
    /// read, to say which of them are the last.
    pub fn reports(&mut self, over: Option<Instant>) -> Vec<Report> {
        let mut reports = Vec::new();
        for case in &mut self.cases {
            let before = self.before.get(&case.told.about());
            let report = case.report(before, over.is_some_and(|now| now >= case.end));
            let says = !report.seen.is_empty() || !report.ships.is_empty() || report.rats > 0;
            if says && case.sent.as_ref() != Some(&report) {
                case.sent = Some(report.clone());
                reports.push(report);
            }
        }
        reports
    }

    /// Be done with the alerts that are over, and say how reading them
    /// went. Call it after `reports`, at the same time.
    pub fn end(&mut self, now: Instant) -> Vec<(Watch, Option<Trouble>)> {
        let (over, open) = (self.cases.drain(..)).partition(|c: &Case| now >= c.end);
        self.cases = open;
        let over: Vec<Case> = over;
        let went = over.into_iter().map(|case| {
            self.remember(&case, now);
            let unanswered = |(n, _): &(Name, Flying)| self.no_name.contains_key(&n.text);
            let silent = case
                .named
                .iter()
                .any(unanswered)
                .then_some(Trouble::NoAnswer);
            (case.told.watch, case.trouble.or(silent))
        });
        went.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An EVE with a few pilots in it, which counts what it's asked.
    #[derive(Default)]
    struct Made {
        pilots: Vec<(u64, &'static str, Vec<&'static str>)>,
        asked: RefCell<Vec<String>>,
        is_down: bool,
    }

    impl Eve for Made {
        fn pilots(&self, names: &[String]) -> HashMap<String, Option<(u64, String)>> {
            self.asked.borrow_mut().extend(names.iter().cloned());
            if self.is_down {
                return HashMap::new();
            }
            let find = |name: &String| {
                let mut all = self.pilots.iter();
                let found = all.find(|p| p.1.eq_ignore_ascii_case(name))?;
                Some((found.0, found.1.to_string()))
            };
            names.iter().map(|n| (n.clone(), find(n))).collect()
        }

        fn tickers(&self, pilots: &[u64]) -> HashMap<u64, Vec<String>> {
            let all = self.pilots.iter().filter(|p| pilots.contains(&p.0));
            all.map(|p| (p.0, p.2.iter().map(|t| t.to_string()).collect()))
                .collect()
        }
    }

    fn eve() -> Made {
        Made {
            pilots: vec![
                (1, "Jane Example", vec!["JANE", "TEST"]),
                (2, "Nobody Example", vec!["MADE."]),
                (3, "Jane Exam", vec!["OTHER"]),
            ],
            ..Made::default()
        }
    }

    fn told(alert: u64, watch: Watch, count: u32) -> Arc<Told> {
        Arc::new(Told {
            alert,
            watch,
            place: "Jita".into(),
            known_system: true,
            seen_by: "Mia".into(),
            time: 100,
            count,
            what: format!("{count} hostiles"),
            rats: 0,
            names: true,
            because: Vec::new(),
            grows: false,
            held_back: false,
            card: true,
            desktop: false,
            urgency: crate::notify::Urgency::Critical,
        })
    }

    fn flying(name: &str, whole: bool, ship: Option<u32>, tickers: &[&str]) -> Flying {
        let text = name.to_string();
        Flying {
            ship,
            name: Some(Name { text, whole }),
            tickers: tickers.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn local(names: &[&str]) -> Read {
        Read {
            pilots: names.iter().map(|n| flying(n, true, None, &[])).collect(),
            ..Read::default()
        }
    }

    fn mine() -> HashSet<String> {
        HashSet::from(["mia testpilot".to_string()])
    }

    /// Show a picture, ask, and give the last of the reports.
    fn see(finder: &mut Finder, told: &Arc<Told>, read: &Read, eve: &Made) -> Option<Report> {
        let now = Instant::now();
        finder.saw(told, read, mine(), now);
        finder.ask(eve);
        finder.reports(None).pop()
    }

    fn names(report: &Report) -> Vec<(&str, bool)> {
        let seen = report.seen.iter();
        seen.map(|s| (s.name.as_str(), s.is_new)).collect()
    }

    #[test]
    fn each_name_is_asked_about_once_and_mine_never() {
        let (eve, mut finder) = (eve(), Finder::default());
        let first = told(1, Watch::Local, 4);
        // The flags of the others are still blinking.
        let read = local(&["Jane Example", "Mia Testpilot", "Ghost Name"]);
        let report = see(&mut finder, &first, &read, &eve).unwrap();
        assert_eq!(names(&report), [("Jane Example", true)]);
        assert_eq!(report.others, 3);
        assert_eq!(report.seen[0].sure, Sure::Name);
        // The same again says nothing new.
        assert_eq!(see(&mut finder, &first, &read, &eve), None);
        let read = local(&["Jane Example", "Nobody Example", "Ghost Name"]);
        let report = see(&mut finder, &first, &read, &eve).unwrap();
        assert_eq!((report.seen.len(), report.others), (2, 2));
        let asked = eve.asked.borrow();
        assert_eq!(asked[..], ["Jane Example", "Ghost Name", "Nobody Example"]);
    }

    #[test]
    fn who_came_is_first_at_the_next_alert() {
        let (eve, mut finder) = (eve(), Finder::default());
        see(
            &mut finder,
            &told(1, Watch::Local, 1),
            &local(&["Jane Example"]),
            &eve,
        );
        let both = local(&["Jane Example", "Nobody Example"]);
        let report = see(&mut finder, &told(2, Watch::Local, 2), &both, &eve).unwrap();
        let now = [("Nobody Example", true), ("Jane Example", false)];
        assert_eq!(names(&report), now);
        // A late picture of the first one.
        assert_eq!(
            see(&mut finder, &told(1, Watch::Local, 1), &both, &eve),
            None
        );
        // Once it's over, too.
        let later = Instant::now() + READ_FOR + LATE;
        assert!(finder.reports(Some(later))[0].is_last);
        assert_eq!(finder.end(later), [(Watch::Local, None)]);
        assert_eq!(finder.next_end(), None);
        let report = see(&mut finder, &told(3, Watch::Local, 3), &both, &eve).unwrap();
        assert!(report.seen.iter().all(|s| !s.is_new));
        assert_eq!(report.others, 1);
    }

    #[test]
    fn pilots_on_grid_fly_for_who_it_says() {
        let (eve, mut finder) = (eve(), Finder::default());
        let read = Read {
            pilots: vec![
                flying("Jane Example", true, Some(587), &["JANE", "TEST"]),
                flying("Nobody Example", true, Some(588), &["ELSE"]),
                flying("Mia Testpilot", true, Some(589), &["MIA"]),
            ],
            unread: 12,
            ..Read::default()
        };
        let report = see(&mut finder, &told(1, Watch::Grid, 15), &read, &eve).unwrap();
        assert_eq!(names(&report), [("Jane Example", true)]);
        let jane = &report.seen[0];
        assert_eq!((jane.ship, jane.sure), (Some(587), Sure::Tickers));
        // The one who flies for another, and the twelve further down.
        assert_eq!((&report.ships[..], report.others), (&[588][..], 13));
        // Among rats, the rest may be rats.
        let rats = Read { others: 3, ..read };
        let report = see(&mut finder, &told(2, Watch::Grid, 18), &rats, &eve).unwrap();
        assert_eq!(report.others, 1);
    }

    #[test]
    fn nobody_is_asked_about_where_names_are_not_wanted() {
        let (eve, mut finder) = (eve(), Finder::default());
        let mut told = Told::clone(&told(1, Watch::Grid, 5));
        told.names = false;
        let read = Read {
            pilots: vec![flying("Jane Example", true, Some(587), &["JANE"])],
            others: 4,
            rats: 3,
            ..Read::default()
        };
        let report = see(&mut finder, &Arc::new(told), &read, &eve).unwrap();
        assert!(report.seen.is_empty() && eve.asked.borrow().is_empty());
        assert_eq!((report.others, report.rats), (1, 3));
    }

    #[test]
    fn a_name_that_may_be_cut_is_never_taken_for_another() {
        let cut = |tickers: &[&str]| Read {
            pilots: vec![flying("Jane Exam", false, Some(587), tickers)],
            ..Read::default()
        };
        // There's a pilot of that name, who flies for others.
        let (eve, mut finder) = (eve(), Finder::default());
        let grid = told(1, Watch::Grid, 1);
        let report = see(&mut finder, &grid, &cut(&["JANE"]), &eve).unwrap();
        assert!(report.seen.is_empty() && report.others == 1);
        // Once Local has Jane, it's her.
        see(
            &mut finder,
            &told(2, Watch::Local, 1),
            &local(&["Jane Example"]),
            &eve,
        );
        let report = see(&mut finder, &grid, &cut(&["JANE"]), &eve);
        let report = report.or_else(|| finder.cases[0].sent.clone()).unwrap();
        assert_eq!(names(&report), [("Jane Example", true)]);
        assert_eq!(report.seen[0].sure, Sure::Local);
        // With nothing to tell by, it isn't asked about.
        let (eve, mut finder) = (self::eve(), Finder::default());
        see(&mut finder, &grid, &cut(&[]), &eve);
        assert!(eve.asked.borrow().is_empty());
        // It may be one of mine.
        let read = Read {
            pilots: vec![flying("Mia Test", false, Some(587), &["MIA"])],
            ..Read::default()
        };
        assert_eq!(
            see(&mut finder, &told(3, Watch::Grid, 1), &read, &eve),
            None
        );
        assert!(eve.asked.borrow().is_empty());
    }

    #[test]
    fn mine_in_any_shape() {
        let (eve, mut finder) = (eve(), Finder::default());
        let read = Read {
            pilots: vec![
                flying("Mia Testpilot's Sabre", true, Some(587), &[]),
                flying("Testpilot", false, Some(587), &["MIA"]),
                flying("MIA TESTPILOT", true, Some(587), &["MIA"]),
            ],
            ..Read::default()
        };
        assert_eq!(
            see(&mut finder, &told(1, Watch::Grid, 3), &read, &eve),
            None
        );
        assert!(eve.asked.borrow().is_empty());
        // Somebody else, whose name only begins alike.
        let read = local(&["Mia Testpilotson"]);
        see(&mut finder, &told(2, Watch::Local, 1), &read, &eve);
        assert_eq!(eve.asked.borrow().len(), 1);
    }

    #[test]
    fn each_character_has_its_own_grid() {
        let (eve, mut finder) = (eve(), Finder::default());
        let read = |name| Read {
            pilots: vec![flying(name, true, Some(587), &[])],
            ..Read::default()
        };
        let by = |alert, who: &str| {
            let mut told = Told::clone(&told(alert, Watch::Grid, 1));
            told.seen_by = who.into();
            Arc::new(told)
        };
        let (mia, ana) = (by(1, "Mia"), by(2, "Ana"));
        see(&mut finder, &mia, &read("Jane Example"), &eve);
        let report = see(&mut finder, &ana, &read("Nobody Example"), &eve).unwrap();
        assert_eq!(report.told.seen_by, "Ana");
        // Mia's goes on.
        let report = see(&mut finder, &mia, &read("Jane Exam"), &eve).unwrap();
        assert_eq!(
            (report.told.seen_by.as_str(), report.seen.len()),
            ("Mia", 2)
        );
        // One turned off.
        finder.only(|watch| watch == Watch::Local);
        assert_eq!(finder.next_end(), None);
    }

    #[test]
    fn without_an_answer_it_says_so_and_does_not_insist() {
        let eve = Made {
            is_down: true,
            ..eve()
        };
        let (mut finder, alert) = (Finder::default(), told(1, Watch::Local, 1));
        let read = local(&["Jane Example"]);
        assert_eq!(see(&mut finder, &alert, &read, &eve), None);
        see(&mut finder, &alert, &read, &eve);
        assert_eq!(eve.asked.borrow().len(), 1);
        let later = Instant::now() + READ_FOR + LATE;
        let went = finder.end(later);
        assert_eq!(went, [(Watch::Local, Some(Trouble::NoAnswer))]);
        // Nothing read at all.
        let nothing = Read {
            trouble: Some(Trouble::Scale),
            ..Read::default()
        };
        see(&mut finder, &told(2, Watch::Local, 1), &nothing, &eve);
        let later = Instant::now() + READ_FOR + LATE;
        assert_eq!(finder.end(later), [(Watch::Local, Some(Trouble::Scale))]);
    }
}
