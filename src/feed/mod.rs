//! What happened lately, also while nobody looks. One entry for what goes
//! on in a system, however many messages tell of it. There's one for all
//! who show it, in `panel::happened`. How it's drawn is in
//! `panel::screens::map::history`.
//!
//! What's listed is chosen ([`MapIntel`]), and so is what opens a popup by
//! itself. More is kept than that: the last [`MOST`] that each choice
//! lists, so that intel from afar doesn't push out what's near, and
//! another choice has something to show at once.
//!
//! It's kept in memory only, and goes when Dopamisk quits.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::config::MapIntel;
use crate::eve_data::{types::Types, universe::Universe};
use crate::intel::kills::Kill;
use crate::intel::range::Range;
use crate::intel::state::{merge, Dated, Found, Sense};
use crate::map::intel::{Intel, NEW};

/// The most entries listed, and kept for each choice of what is.
const MOST: usize = 50;
/// After this long without a word of a system, in seconds, what's said of
/// it next is something else.
const QUIET: i64 = 900;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its index in the universe.
    pub system: usize,
    /// When it was last told of, Unix time.
    pub time: i64,
    /// When it was first.
    pub began: i64,
    /// The system was said to be clear, of what the entry before has.
    pub clear: bool,
    /// The alerts that ask for what was told here, in their sentences, and
    /// when the last of it was: whether they said so or were resting.
    pub alerts: Vec<String>,
    pub alerted: Option<i64>,
    found: Vec<Dated>,
    /// Counts up with each piece of news; 0 for what was old when heard.
    news: u64,
}

/// What an entry says.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// How many, or what there is when nobody said.
    pub first: String,
    /// The rest, what matters the most first.
    pub rest: Vec<String>,
}

#[derive(Debug, Default)]
pub struct History {
    /// All that's kept, the newest first.
    kept: Vec<Entry>,
    /// Those of them that are asked for.
    listed: Rc<Vec<Entry>>,
    which: MapIntel,
    /// The Intel Feed's, and the jumps from the nearest character to each
    /// system.
    range: Range,
    jumps: Rc<HashMap<usize, u32>>,
    news: u64,
    seen: u64,
    /// What alerts asked for: the system, when it was told, and their
    /// sentences. For when the same is read again.
    asked_for: VecDeque<(usize, i64, Vec<String>)>,
}

impl Entry {
    pub fn said(&self, data: &Universe, types: &Types) -> Said {
        let (count, mut rest) = Intel::summary(&self.found, data, types);
        let first = match (self.clear, count) {
            (true, _) => "Reported clear".into(),
            (_, 0) if !rest.is_empty() => rest.remove(0),
            (_, 0) => "Intel".into(),
            (_, 1) => "1 hostile".into(),
            (_, n) => format!("{n} hostiles"),
        };
        Said { first, rest }
    }

    pub fn pilots(&self) -> impl Iterator<Item = u64> + '_ {
        self.found.iter().filter_map(|d| match d.found {
            Found::Pilot { id, .. } => Some(id),
            _ => None,
        })
    }
}

impl History {
    /// What's listed, the newest first. Call [`History::settle`] after
    /// telling it something.
    pub fn entries(&self) -> &Rc<Vec<Entry>> {
        &self.listed
    }

    /// Choose what's listed. Whether that's another choice or range than
    /// before, or a character moved.
    pub fn choose(
        &mut self,
        which: MapIntel,
        range: Range,
        jumps: &Rc<HashMap<usize, u32>>,
    ) -> bool {
        if which == self.which && range == self.range && Rc::ptr_eq(jumps, &self.jumps) {
            return false;
        }
        (self.which, self.range, self.jumps) = (which, range, jumps.clone());
        self.settle();
        true
    }

    pub fn range(&self) -> &Range {
        &self.range
    }

    /// Whether a system is in the Intel Feed's range.
    pub fn is_near(&self, system: usize) -> bool {
        self.range.has(system, &self.jumps)
    }

    /// List what's asked for now, and forget what no choice lists.
    pub fn settle(&mut self) {
        use MapIntel::*;
        let listed = self.list(self.which);
        let mut keep = vec![false; self.kept.len()];
        for which in [Alerts, Feed, All] {
            self.list(which).into_iter().for_each(|i| keep[i] = true);
        }
        let same = listed.len() == self.listed.len()
            && (listed.iter().zip(&*self.listed)).all(|(&i, e)| self.kept[i] == *e);
        if !same {
            self.listed = Rc::new(listed.iter().map(|&i| self.kept[i].clone()).collect());
        }
        let mut keep = keep.into_iter();
        self.kept.retain(|_| keep.next() == Some(true));
    }

    /// The places of those that a choice lists.
    fn list(&self, which: MapIntel) -> Vec<usize> {
        // From the oldest: that a system is clear is listed with what
        // there was before.
        let mut systems = HashSet::new();
        let mut list: Vec<usize> = (self.kept.iter().enumerate().rev())
            .filter(|(_, entry)| {
                let listed = match which {
                    MapIntel::All => true,
                    MapIntel::Feed if self.is_near(entry.system) => true,
                    _ if entry.clear => systems.contains(&entry.system),
                    _ => entry.alerted.is_some(),
                };
                if listed && !entry.clear {
                    systems.insert(entry.system);
                }
                listed
            })
            .map(|(i, _)| i)
            .collect();
        list.reverse();
        list.truncate(MOST);
        list
    }

    /// How many systems there's something about that isn't listed.
    pub fn left_out(&self) -> usize {
        let systems = |entries: &[Entry]| -> HashSet<usize> {
            let there = entries.iter().filter(|e| !e.clear);
            there.map(|e| e.system).collect()
        };
        (systems(&self.kept).difference(&systems(&self.listed))).count()
    }

    /// Since when what's reported of `system`, at `time` the last, opens
    /// a popup by itself, if it does.
    pub fn opens(&self, system: usize, time: i64) -> Option<i64> {
        match self.which {
            MapIntel::All => Some(time),
            MapIntel::Feed if self.is_near(system) => Some(time),
            _ => self.alerted(system)?.alerted,
        }
    }

    /// How many of the systems listed have news since they were last
    /// looked at. That one is clear is none to look for.
    pub fn unseen(&self) -> usize {
        let unseen = |e: &&Entry| e.news > self.seen && !e.clear;
        let systems: HashSet<usize> = (self.listed.iter().filter(unseen))
            .map(|e| e.system)
            .collect();
        systems.len()
    }

    /// What's going on in `system`, if an alert asks for it.
    pub fn alerted(&self, system: usize) -> Option<&Entry> {
        let last = self.kept.iter().find(|e| e.system == system)?;
        (!last.clear && last.alerted.is_some()).then_some(last)
    }

    /// Start over: what was reported is read again.
    pub fn restart(&mut self) {
        self.kept.clear();
        (self.news, self.seen) = (0, 0);
    }

    /// What was told of `system` at `time` is what the alerts with these
    /// sentences ask for.
    pub fn asked_for(&mut self, system: usize, time: i64, alerts: Vec<String>) {
        self.asked_for.push_back((system, time, alerts));
        if self.asked_for.len() > MOST {
            self.asked_for.pop_front();
        }
        self.mark(system, time);
    }

    fn mark(&mut self, system: usize, time: i64) {
        let asked = |(s, t, _): &&(usize, i64, Vec<String>)| (*s, *t) == (system, time);
        let mut asked = self.asked_for.iter().filter(asked).peekable();
        if asked.peek().is_none() {
            return;
        }
        // A kill may be from before the first word of it, but that's only
        // for what no entry has.
        let during = |early: i64| {
            move |e: &Entry| {
                e.system == system && !e.clear && (e.began - early..=e.time).contains(&time)
            }
        };
        let entries = &mut self.kept;
        let place = entries.iter().position(during(0));
        let Some(place) = place.or_else(|| entries.iter().position(during(QUIET))) else {
            return;
        };
        let entry = &mut entries[place];
        entry.alerted = entry.alerted.max(Some(time));
        for alert in asked.flat_map(|a| &a.2) {
            if !entry.alerts.contains(alert) {
                entry.alerts.push(alert.clone());
            }
        }
    }

    /// All of it was looked at.
    pub fn see(&mut self) {
        self.seen = self.news;
    }

    /// A report of `system`, as [`crate::intel::state::State`] takes it.
    pub fn report(&mut self, time: i64, system: usize, sense: &Sense, now: i64) {
        if !sense.questions.is_empty() {
            return;
        }
        if sense.clear {
            self.clear(time, system);
            return;
        }
        let moved = sense.moved_to;
        let found: Vec<Found> = (sense.found.iter())
            .filter(|f| moved.is_none() || f.with_pilots())
            .cloned()
            .collect();
        // A gate, or that nobody was seen, says nothing alone.
        let says = |f: &Found| !matches!(f, Found::Gate { .. } | Found::NoVisual);
        let named = moved.is_some() || !sense.systems.is_empty();
        let news = self.news_at(time, now);
        match self.going_on(system, time) {
            Some(entry) if !found.is_empty() => {
                merge(&mut entry.found, time, named, &found);
                entry.tell(time, news);
            }
            None if found.iter().any(says) => {
                let mut known = Vec::new();
                merge(&mut known, time, named, &found);
                self.begin(system, time, known, news);
            }
            _ => {}
        }
        self.mark(system, time);
        self.tidy();
    }

    /// A kill: part of what goes on there if something does, else
    /// something new if it `counts`.
    pub fn kill(&mut self, kill: &Kill, counts: bool, now: i64) {
        let time = kill.time;
        let lost = Found::Kill {
            id: kill.id,
            lost: kill.lost,
            victim: kill.victim.as_ref().map(|p| p.name.clone()),
        };
        let pilots = kill.attackers.iter().map(|p| Found::Pilot {
            id: p.id,
            name: p.name.clone(),
        });
        let ships = (kill.ships.iter()).map(|&(ship, count)| Found::Ship { ship, count });
        let mut found: Vec<Found> = pilots.chain(ships).collect();
        let news = self.news_at(time, now);
        // What it belongs to may be over.
        let during = |e: &&mut Entry| {
            e.system == kill.system && !e.clear && time <= e.time && time >= e.began - QUIET
        };
        if let Some(entry) = self.kept.iter_mut().find(during) {
            // Who's there was told since.
            merge(&mut entry.found, time, false, &[lost]);
            return;
        }
        found.push(lost);
        if let Some(entry) = self.going_on(kill.system, time) {
            merge(&mut entry.found, time, false, &found);
            entry.tell(time, news);
        } else if counts {
            let mut known = Vec::new();
            merge(&mut known, time, false, &found);
            self.begin(kill.system, time, known, news);
        }
        self.mark(kill.system, time);
        self.tidy();
    }

    /// Only of what was told before: there's nothing else to clear.
    fn clear(&mut self, time: i64, system: usize) {
        match self.kept.iter_mut().find(|e| e.system == system) {
            Some(last) if last.clear => last.time = last.time.max(time),
            Some(last) if last.time <= time => {
                // No news to count.
                self.begin(system, time, Vec::new(), 0);
                self.kept[0].clear = true;
            }
            _ => {}
        }
        self.tidy();
    }

    /// What's happening in a system at `time`, if that isn't over.
    fn going_on(&mut self, system: usize, time: i64) -> Option<&mut Entry> {
        let last = self.kept.iter_mut().find(|e| e.system == system)?;
        (!last.clear && time - last.time < QUIET).then_some(last)
    }

    fn news_at(&mut self, time: i64, now: i64) -> u64 {
        if now - time >= NEW {
            return 0;
        }
        self.news += 1;
        self.news
    }

    fn begin(&mut self, system: usize, time: i64, found: Vec<Dated>, news: u64) {
        let entry = Entry {
            system,
            time,
            began: time,
            clear: false,
            alerts: Vec::new(),
            alerted: None,
            found,
            news,
        };
        // Before those told of in the same second.
        self.kept.insert(0, entry);
    }

    fn tidy(&mut self) {
        self.kept.sort_by_key(|e| std::cmp::Reverse(e.time));
    }
}

impl Entry {
    fn tell(&mut self, time: i64, news: u64) {
        self.time = self.time.max(time);
        self.news = self.news.max(news);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{types, universe};
    use crate::intel::kills::Pilot;

    const HERE: usize = 7;

    /// A history that's settled after each thing it's told.
    #[derive(Default)]
    struct Told(History);

    impl std::ops::Deref for Told {
        type Target = History;
        fn deref(&self) -> &History {
            &self.0
        }
    }

    impl Told {
        fn tell<R>(&mut self, tell: impl FnOnce(&mut History) -> R) -> R {
            let told = tell(&mut self.0);
            self.0.settle();
            told
        }

        fn report(&mut self, time: i64, system: usize, sense: &Sense, now: i64) {
            self.tell(|h| h.report(time, system, sense, now));
        }

        fn kill(&mut self, kill: &Kill, counts: bool, now: i64) {
            self.tell(|h| h.kill(kill, counts, now));
        }

        fn asked_for(&mut self, system: usize, time: i64, alerts: Vec<String>) {
            self.tell(|h| h.asked_for(system, time, alerts));
        }

        fn restart(&mut self) {
            self.tell(History::restart);
        }

        fn see(&mut self) {
            self.0.see();
        }

        /// With the feed's range so many jumps, `HERE` in it, the next
        /// system 5 away, the one after 10 and so on.
        fn choose(&mut self, which: MapIntel, within: u32) {
            let mut range = Range::default();
            range.jumps = within;
            let jumps = (0..500).map(|i| (HERE + i, i as u32 * 5)).collect();
            assert!(self.0.choose(which, range, &Rc::new(jumps)));
        }

        fn systems(&self) -> Vec<usize> {
            self.entries().iter().map(|e| e.system - HERE).collect()
        }
    }

    fn all_intel() -> Told {
        let mut told = Told::default();
        told.choose(MapIntel::All, 0);
        told
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
        }
    }

    fn sense(found: &[Found]) -> Sense {
        Sense {
            systems: vec![HERE],
            found: found.to_vec(),
            ..Default::default()
        }
    }

    fn clear() -> Sense {
        Sense {
            clear: true,
            ..sense(&[])
        }
    }

    fn kill(time: i64) -> Kill {
        Kill {
            id: 77,
            time,
            system: HERE,
            lost: types().ship("Loki").unwrap().id,
            victim: None,
            attackers: vec![Pilot {
                id: 1,
                name: "Pilot 1".into(),
                side: None,
            }],
            ships: vec![(types().ship("Sabre").unwrap().id, 1)],
        }
    }

    /// When and what, the newest first.
    fn all(history: &Told) -> Vec<(i64, String)> {
        let say = |e: &Entry| {
            let said = e.said(universe(), types());
            let what = std::iter::once(said.first).chain(said.rest);
            (e.time, what.collect::<Vec<_>>().join("; "))
        };
        history.entries().iter().map(say).collect()
    }

    #[test]
    fn one_entry_for_what_goes_on_in_a_system() {
        let mut history = all_intel();
        history.report(100, HERE, &sense(&[pilot(1), Found::GateCamp]), 100);
        history.report(110, HERE + 1, &sense(&[Found::Others(3)]), 110);
        assert_eq!(history.unseen(), 2);
        // The same, told again by somebody else, and by who answers.
        history.report(120, HERE, &sense(&[pilot(1), pilot(2)]), 120);
        let answer = Sense {
            systems: vec![],
            ..sense(&[Found::Bubbles])
        };
        history.report(125, HERE, &answer, 125);
        assert_eq!(history.unseen(), 2);
        assert_eq!(
            all(&history),
            [
                (
                    125,
                    "2 hostiles; Gate camp; Bubbles; Pilot 1, Pilot 2".into()
                ),
                (110, "3 hostiles".into()),
            ]
        );
        assert_eq!(history.entries()[0].pilots().collect::<Vec<_>>(), [1, 2]);
        // Much later it's something else.
        history.report(125 + QUIET, HERE, &sense(&[pilot(3)]), 125 + QUIET);
        assert_eq!(all(&history).len(), 3);
        assert_eq!(all(&history)[0].1, "1 hostile; Pilot 3");
    }

    #[test]
    fn counts_what_is_new() {
        let mut history = all_intel();
        // Read from the logs at the start.
        history.report(100, HERE, &sense(&[pilot(1)]), 100 + NEW);
        assert_eq!((history.entries().len(), history.unseen()), (1, 0));
        history.report(170, HERE, &sense(&[pilot(1)]), 171);
        assert_eq!(history.unseen(), 1);
        history.see();
        assert_eq!(history.unseen(), 0);
        history.report(180, HERE, &sense(&[pilot(2)]), 181);
        assert_eq!((history.entries().len(), history.unseen()), (1, 1));
    }

    #[test]
    fn says_once_that_it_is_clear() {
        let mut history = all_intel();
        // Of what?
        history.report(90, HERE, &clear(), 90);
        assert!(history.entries().is_empty());
        history.report(100, HERE, &sense(&[pilot(1)]), 100);
        history.report(130, HERE, &clear(), 130);
        history.report(140, HERE, &clear(), 140);
        let before = (100, "1 hostile; Pilot 1".to_string());
        assert_eq!(all(&history), [(140, "Reported clear".into()), before]);
        assert_eq!(history.unseen(), 1);
        // Back at once: that's new.
        history.report(140, HERE, &sense(&[pilot(1)]), 140);
        assert_eq!(all(&history)[0], (140, "1 hostile; Pilot 1".into()));
        // In one system still.
        assert_eq!((all(&history).len(), history.unseen()), (3, 1));
    }

    #[test]
    fn leaves_out_what_opens_no_popup() {
        let mut history = all_intel();
        let question = Sense {
            questions: vec![crate::intel::read::Question::Location],
            ..sense(&[pilot(1)])
        };
        history.report(100, HERE, &question, 100);
        history.report(100, HERE, &sense(&[]), 100);
        history.report(100, HERE, &sense(&[Found::NoVisual]), 100);
        history.kill(&kill(100), false, 100);
        assert!(history.entries().is_empty());
        history.report(90, HERE + 1, &sense(&[Found::Spike]), 90);
        assert_eq!(all(&history), [(90, "Spike".into())]);
        let mut history = all_intel();
        // "No visual" of somebody does.
        history.report(100, HERE, &sense(&[pilot(1)]), 100);
        history.report(110, HERE, &sense(&[Found::NoVisual]), 110);
        assert_eq!(
            all(&history),
            [(110, "1 hostile; Pilot 1; No visual".into())]
        );
    }

    #[test]
    fn a_kill_is_part_of_what_goes_on() {
        let mut history = all_intel();
        history.kill(&kill(100), true, 110);
        let lost = |time| (time, "1 hostile; Loki lost; Sabre; Pilot 1".to_string());
        assert_eq!(all(&history), [lost(100)]);
        let mut history = all_intel();
        history.report(100, HERE, &sense(&[pilot(1), pilot(2)]), 100);
        history.see();
        // Known late: no news, though it's there.
        history.kill(&kill(200), false, 200 + NEW);
        let both = "2 hostiles; Loki lost; Sabre; Pilot 2, Pilot 1".to_string();
        assert_eq!(all(&history), [(200, both)]);
        assert_eq!(history.unseen(), 0);
        // Later still, when it was over: who's there doesn't change.
        let mut history = all_intel();
        history.report(100, HERE, &sense(&[pilot(2)]), 100);
        history.report(130, HERE, &clear(), 130);
        history.kill(&kill(90), true, 135);
        assert_eq!(
            all(&history)[1],
            (100, "1 hostile; Loki lost; Pilot 2".into())
        );
    }

    #[test]
    fn what_an_alert_asks_for_is_marked() {
        let alert = || vec!["When a Loki is reported in HED-GP".to_string()];
        let mut history = all_intel();
        let tell = |history: &mut Told| {
            history.report(100, HERE, &sense(&[pilot(1)]), 100);
            history.report(130, HERE, &sense(&[pilot(2)]), 130);
        };
        tell(&mut history);
        assert!(history.alerted(HERE).is_none());
        history.asked_for(HERE, 100, alert());
        history.asked_for(HERE, 130, alert());
        let entry = history.alerted(HERE).unwrap();
        assert_eq!((entry.alerts.clone(), entry.alerted), (alert(), Some(130)));
        // Read again, when the alerts don't judge it a second time.
        history.restart();
        assert!(history.entries().is_empty());
        tell(&mut history);
        assert_eq!(history.alerted(HERE).unwrap().alerts, alert());
        // Nothing to mark once it's clear, though it's still there to read.
        history.report(160, HERE, &clear(), 160);
        assert!(history.alerted(HERE).is_none());
        assert_eq!(history.entries()[1].alerts, alert());
        // Nor is what comes next.
        history.report(170, HERE, &sense(&[pilot(3)]), 170);
        assert!(history.alerted(HERE).is_none());
    }

    #[test]
    fn a_late_kill_is_marked_where_it_belongs() {
        let mut history = all_intel();
        history.report(100, HERE, &sense(&[pilot(2)]), 100);
        history.kill(&kill(90), true, 135);
        history.asked_for(HERE, 90, vec!["When a Loki dies".into()]);
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.alerted(HERE).unwrap().alerted, Some(90));
    }

    #[test]
    fn keeps_the_last_ones() {
        let mut history = all_intel();
        for i in 0..MOST + 5 {
            history.report(i as i64, i, &sense(&[pilot(1)]), 0);
        }
        assert_eq!(history.entries().len(), MOST);
        assert_eq!(history.entries()[0].system, MOST + 4);
    }

    /// A report in each system, by its place after `HERE`, and an alert
    /// that asks for one of them.
    fn some(systems: &[usize], asked: usize) -> Told {
        let mut history = all_intel();
        for (i, system) in systems.iter().enumerate() {
            let time = 100 + i as i64;
            history.report(time, HERE + system, &sense(&[pilot(1)]), time);
            if *system == asked {
                history.asked_for(HERE + system, time, vec!["When it's far".into()]);
            }
        }
        history
    }

    #[test]
    fn lists_what_is_chosen() {
        let mut history = some(&[0, 1, 2, 3], 3);
        assert_eq!((history.systems(), history.unseen()), (vec![3, 2, 1, 0], 4));
        // What an alert asked for is always there.
        history.choose(MapIntel::Feed, 5);
        assert_eq!((history.systems(), history.unseen()), (vec![3, 1, 0], 3));
        assert_eq!(history.left_out(), 1);
        history.choose(MapIntel::Alerts, 5);
        assert_eq!((history.systems(), history.unseen()), (vec![3], 1));
        assert_eq!(history.left_out(), 3);
        // The feed's range is another: so is the list.
        history.choose(MapIntel::Feed, 0);
        assert_eq!(history.systems(), [3, 0]);
        history.choose(MapIntel::Feed, 10);
        assert_eq!(history.systems(), [3, 2, 1, 0]);
        // Nothing to list anew, to keep what's drawn.
        let (range, jumps) = (history.range.clone(), history.jumps.clone());
        assert!(!history.0.choose(MapIntel::Feed, range, &jumps));
    }

    #[test]
    fn popups_open_for_what_is_listed() {
        let mut history = some(&[0, 1, 3], 3);
        let opens = |history: &Told| [0, 1, 3].map(|s| history.opens(HERE + s, 200));
        assert_eq!(opens(&history), [Some(200); 3]);
        history.choose(MapIntel::Feed, 0);
        // Since the alert asked for it.
        assert_eq!(opens(&history), [Some(200), None, Some(102)]);
        history.choose(MapIntel::Alerts, 0);
        assert_eq!(opens(&history), [None, None, Some(102)]);
    }

    #[test]
    fn far_intel_pushes_out_nothing_near() {
        let mut history = some(&[0, 3], 3);
        history.choose(MapIntel::Feed, 5);
        for i in 0..2 * MOST {
            let time = 1000 + i as i64;
            history.report(time, HERE + 10 + i, &sense(&[pilot(2)]), time);
        }
        assert_eq!(history.systems(), [3, 0]);
        assert_eq!(history.kept.len(), MOST + 2);
        // As much as there's room for.
        history.choose(MapIntel::All, 5);
        assert_eq!(history.entries().len(), MOST);
        assert_eq!(history.systems()[0], 9 + 2 * MOST);
        history.choose(MapIntel::Alerts, 5);
        assert_eq!(history.systems(), [3]);
        history.choose(MapIntel::Feed, 0);
        assert_eq!(history.systems(), [3, 0]);
    }

    #[test]
    fn clear_is_listed_with_what_it_clears() {
        let mut history = some(&[2, 3], 3);
        for system in [2, 3] {
            history.report(200, HERE + system, &clear(), 200);
        }
        history.choose(MapIntel::Alerts, 5);
        assert_eq!(history.systems(), [3, 3]);
        assert!(history.entries()[0].clear);
        history.choose(MapIntel::Feed, 5);
        assert_eq!(history.systems(), [3, 3]);
        history.choose(MapIntel::Feed, 10);
        assert_eq!(history.entries().len(), 4);
    }

    #[test]
    fn counts_only_what_is_listed() {
        let mut history = some(&[0], 0);
        history.choose(MapIntel::Feed, 5);
        history.see();
        history.report(150, HERE + 2, &sense(&[pilot(1)]), 150);
        assert_eq!(history.unseen(), 0);
        history.report(160, HERE + 1, &sense(&[pilot(1)]), 160);
        assert_eq!(history.unseen(), 1);
        // New once it's listed.
        history.choose(MapIntel::All, 5);
        assert_eq!(history.unseen(), 2);
    }
}
