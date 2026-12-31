//! What happened lately that concerns me, also while nobody looks: intel
//! and kills, whatever an alert asked for, and what Dopamisk has to say.
//! There's one for all who show it, in `panel::happened`.
//!
//! What goes on in a system is one entry, however many messages and kills
//! tell of it, and an alert about it marks it. The other kinds (see
//! [`entry`]) have entries of their own.
//!
//! What's near enough to list is chosen in each Intel window, and the map
//! opens cards by itself for what the main one lists. What an alert asked for
//! always counts. More is kept than that: of each kind, all of the last hour
//! that each choice lists, up to [`LIMIT`], and older ones up to [`MOST`]. So
//! intel from afar doesn't push out what's near, nor kills what was said, and
//! another choice has something to show at once.
//!
//! The last hour of what nobody tells of again is there after a restart: see
//! [`kept`].

pub mod entry;
pub mod kept;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::alerts::engine::{hostiles, local_change};
use crate::alerts::rules::Sees;
use crate::config::Near;
use crate::eve_data;
use crate::eve_notifications::book::without;
use crate::eve_notifications::message as eve;
use crate::intel::kills::Kill;
use crate::intel::range::Range;
use crate::intel::source::{Mention, Source};
use crate::intel::state::{merge, Found, Sense};
use crate::intel::website::{Sides, Watch};
use crate::map::intel::NEW;
use crate::notifications::{reason, Notification, Origin};
use crate::standings::Standings;

pub use entry::{Entry, Kind, Message, Threat, Watched, What};

/// The most entries of a kind kept for each choice of what's listed, once
/// they're as old as they're listed for: what alerts asked for stays.
const MOST: usize = 50;
/// And before that, only for the memory: one every second or so.
pub const LIMIT: usize = 5000;
/// How much of what alerts asked for is remembered.
const ASKED: usize = 500;
/// After this long without a word of a system, in seconds, what's said of
/// it next is something else.
const QUIET: i64 = 900;

#[derive(Debug, Default)]
pub struct History {
    /// All that's kept, the newest first.
    kept: Vec<Rc<Entry>>,
    /// How near is near in the main Intel window, and the jumps from the
    /// nearest character to each system.
    range: Range,
    jumps: Rc<HashMap<usize, u32>>,
    /// The ranges of all of them: what's in one is kept.
    windows: Vec<Range>,
    /// How many entries there were.
    count: u64,
    /// Those with something in them that the player hasn't seen.
    unseen: HashSet<u64>,
    /// What alerts asked for: the system, when it was told, and their
    /// sentences. For when the same is read again.
    asked_for: VecDeque<(usize, i64, Vec<String>)>,
    /// Who's a friend, and the entries where only those are: they're listed,
    /// but no news.
    who: Rc<Standings>,
    friendly: HashSet<u64>,
    /// From before Dopamisk started.
    before: kept::Before,
}

impl History {
    /// All that's kept, the newest first. Call [`History::settle`] after
    /// telling it something.
    pub fn kept(&self) -> &[Rc<Entry>] {
        &self.kept
    }

    /// Whether a system is in the range of one of the Intel windows.
    pub fn is_in_a_window(&self, system: usize) -> bool {
        (self.windows.iter()).any(|range| range.has(system, &self.jumps))
    }

    /// The sentences of the alerts that ask for what was told of `system` at
    /// `time`.
    pub fn alerts_for(&self, system: usize, time: i64) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for (at, when, alerts) in &self.asked_for {
            if (*at, *when) == (system, time) {
                for alert in alerts {
                    if !all.contains(alert) {
                        all.push(alert.clone());
                    }
                }
            }
        }
        all
    }

    /// Choose how near is near. Whether that's another range than before,
    /// or a character moved.
    pub fn choose(
        &mut self,
        range: Range,
        windows: Vec<Range>,
        jumps: &Rc<HashMap<usize, u32>>,
        now: i64,
    ) -> bool {
        let same = range == self.range && windows == self.windows;
        if same && Rc::ptr_eq(jumps, &self.jumps) {
            return false;
        }
        self.windows = windows;
        (self.range, self.jumps) = (range, jumps.clone());
        self.settle(now);
        true
    }

    /// Who's a friend now. Whether that changes what's news.
    pub fn know(&mut self, who: Rc<Standings>) -> bool {
        let before = std::mem::take(&mut self.friendly);
        self.who = who;
        self.find_friends();
        before != self.friendly
    }

    /// What an alert asked for is news all the same.
    fn find_friends(&mut self) {
        let quiet = |e: &&Rc<Entry>| e.alerted.is_none() && e.only_friends(&self.who);
        self.friendly = self.kept.iter().filter(quiet).map(|e| e.id).collect();
    }

    pub fn range(&self) -> &Range {
        &self.range
    }

    /// Whether a system is near enough to count.
    pub fn is_near(&self, system: usize) -> bool {
        self.range.has(system, &self.jumps)
    }

    /// Forget what no choice of how near lists.
    pub fn settle(&mut self, now: i64) {
        let mut keep = vec![false; self.kept.len()];
        let always = [Near::Alerts, Near::Everywhere].map(|near| {
            let mut range = Range::default();
            range.near = near;
            range
        });
        // What's within a window's jumps is kept while it has another choice:
        // it may go back.
        let ranges = || std::iter::once(&self.range).chain(&self.windows);
        let jumps = ranges().map(|range| {
            let mut range = range.clone();
            range.near = Near::Jumps;
            range
        });
        for range in always.into_iter().chain(jumps).chain(ranges().cloned()) {
            self.list(&range, now)
                .into_iter()
                .for_each(|i| keep[i] = true);
        }
        let mut keep = keep.into_iter();
        self.kept.retain(|_| keep.next() == Some(true));
        let there: HashSet<u64> = self.kept.iter().map(|e| e.id).collect();
        self.unseen.retain(|id| there.contains(id));
        self.find_friends();
    }

    /// The places of those in a range, or that an alert asked for: those that
    /// aren't old, and the last of each kind.
    fn list(&self, range: &Range, now: i64) -> Vec<usize> {
        // From the oldest: that a system is clear is listed with what
        // there was before.
        let mut systems = HashSet::new();
        let mut list: Vec<usize> = (self.kept.iter().enumerate().rev())
            .filter(|(_, entry)| {
                if let (Some(system), What::Watch(_)) = (entry.system, &entry.what) {
                    return range.has(system, &self.jumps) || entry.alerted.is_some();
                }
                let (Some(system), What::Intel(intel)) = (entry.system, &entry.what) else {
                    // Not all of it is from alerts.
                    let eve = entry.kind() == Kind::Eve && range.near == Near::Alerts;
                    return !eve || entry.alerted.is_some();
                };
                let before = intel.clear && systems.contains(&system);
                let near = range.has(system, &self.jumps);
                let listed = near || entry.alerted.is_some() || before;
                if listed && !intel.clear {
                    systems.insert(system);
                }
                listed
            })
            .map(|(i, _)| i)
            .collect();
        list.reverse();
        let mut each: HashMap<Kind, usize> = HashMap::new();
        list.retain(|&i| {
            let count = each.entry(self.kept[i].kind()).or_default();
            *count += 1;
            *count <= MOST || (*count <= LIMIT && !self.kept[i].is_old(now))
        });
        list
    }

    /// Since when what's reported of `system`, at `time` the last, opens
    /// a popup by itself, if it does.
    pub fn opens(&self, system: usize, time: i64) -> Option<i64> {
        match self.is_near(system) {
            true => Some(time),
            false => self.alerted(system)?.alerted,
        }
    }

    /// How much of these the player hasn't seen.
    pub fn news_of<'a>(&self, entries: impl Iterator<Item = &'a Rc<Entry>>) -> News {
        let mut news = News::default();
        for entry in entries.filter(|e| self.is_new(e.id)) {
            match entry.alerted.is_some() || entry.kind() == Kind::Threat {
                true => news.asked += 1,
                false => news.others += 1,
            }
        }
        news
    }

    /// Whether there's something in an entry that the player hasn't seen.
    pub fn is_new(&self, id: u64) -> bool {
        self.unseen.contains(&id) && !self.friendly.contains(&id)
    }

    /// The player saw these. Whether any of them was new.
    pub fn see(&mut self, ids: impl IntoIterator<Item = u64>) -> bool {
        let seen = ids.into_iter().filter(|id| self.unseen.remove(id));
        seen.count() > 0
    }

    /// What's going on in `system`, if an alert asks for it.
    pub fn alerted(&self, system: usize) -> Option<&Entry> {
        let last = self.kept.iter().find(|e| is_intel_of(e, system))?;
        (!last.is_clear() && last.alerted.is_some()).then_some(last)
    }

    /// What was reported from `since` on is read again, maybe from other
    /// channels. What alerts asked for before that stays.
    pub fn restart(&mut self, since: i64) {
        let reported = |e: &Entry| matches!(&e.what, What::Intel(i) if i.message.is_some());
        (self.kept).retain(|e| !reported(e) || (e.time < since && e.alerted.is_some()));
    }

    /// What was told of `system` at `time` is what the alerts with these
    /// sentences ask for.
    pub fn asked_for(&mut self, system: usize, time: i64, alerts: Vec<String>) {
        // As notifications have them.
        let alerts = alerts.iter().map(|a| reason(a)).collect();
        self.asked_for.push_back((system, time, alerts));
        if self.asked_for.len() > ASKED {
            self.asked_for.pop_front();
        }
        let is_seen = self.before.is_seen(system, time);
        if let Some(id) = self.mark(system, time).filter(|_| !is_seen) {
            self.unseen.insert(id);
        }
    }

    /// Mark what alerts asked for of `system` at `time`, if they did.
    /// Returns the entry.
    fn mark(&mut self, system: usize, time: i64) -> Option<u64> {
        let asked = |(s, t, _): &&(usize, i64, Vec<String>)| (*s, *t) == (system, time);
        let asked: Vec<String> = (self.asked_for.iter().filter(asked))
            .flat_map(|(.., alerts)| alerts.clone())
            .collect();
        if asked.is_empty() {
            return None;
        }
        let place = self.told_at(system, time)?;
        let entry = Rc::make_mut(&mut self.kept[place]);
        entry.ask(time, &asked);
        Some(entry.id)
    }

    /// The entry that has what was told of `system` at `time`.
    fn told_at(&self, system: usize, time: i64) -> Option<usize> {
        // A kill may be from before the first word of it, but that's only
        // for what no entry has.
        let during = |early: i64| {
            move |e: &Entry| {
                let within = (e.began - early..=e.time).contains(&time);
                is_intel_of(e, system) && !e.is_clear() && within
            }
        };
        let place = self.kept.iter().position(|e| during(0)(e));
        place.or_else(|| self.kept.iter().position(|e| during(QUIET)(e)))
    }

    /// The player saw a notification, or put it away.
    pub fn see_note(&mut self, note: &Notification) -> bool {
        // What it's for may have grown since.
        let is_it = |t: &Threat| t.note.time == note.time && t.is_where(note);
        let place = match note.origin {
            Origin::Intel | Origin::Kill => {
                system_of(note).and_then(|s| self.told_at(s, note.time))
            }
            Origin::Local | Origin::Grid => {
                (self.kept.iter()).position(|e| matches!(&e.what, What::Threat(t) if is_it(t)))
            }
            // One that only counts them hasn't shown them.
            Origin::Eve if note.eve.len() > 1 => return false,
            Origin::Eve => {
                let says = |e: &&Rc<Entry>| match &e.what {
                    What::Eve(m) => note.eve.iter().any(|n| n.id == m.id),
                    _ => false,
                };
                let ids: Vec<u64> = self.kept.iter().filter(says).map(|e| e.id).collect();
                return self.see(ids);
            }
            _ => self.place_of(note),
        };
        let id = place.map(|i| self.kept[i].id);
        self.see(id)
    }

    /// What an alert is for, at `system` if it's known where. `held_back`:
    /// the alert was resting. Returns the entry that has it.
    pub fn note(&mut self, note: Notification, system: Option<usize>, held_back: bool) -> u64 {
        let because = note.because.clone();
        if let Some(i) = self.place_of(&note) {
            // Told already: read in an intel channel, or going on still.
            let entry = Rc::make_mut(&mut self.kept[i]);
            entry.ask(note.time, &because);
            if let What::Note(before) = &mut entry.what {
                entry.time = entry.time.max(note.time);
                entry.system = system.or(entry.system);
                **before = note;
            }
            let id = entry.id;
            if !held_back {
                self.unseen.insert(id);
            }
            self.tidy();
            return id;
        }
        let time = note.time;
        let id = self.begin(system, time, What::Note(Box::new(note)), true);
        Rc::make_mut(&mut self.kept[0]).ask(time, &because);
        self.tidy();
        id
    }

    /// The entry that says what `note` does already.
    fn place_of(&self, note: &Notification) -> Option<usize> {
        let goes_on = |e: &Entry, before: &Notification| {
            let same = (&before.own, &before.title) == (&note.own, &note.title);
            before.own.is_some() && same && note.time - e.time < QUIET
        };
        self.kept.iter().position(|e| match &e.what {
            What::Note(before) => goes_on(e, before) || is_said_in(note, before),
            What::Intel(i) => i.message.as_ref().is_some_and(|m| m.is_of(note)),
            _ => false,
        })
    }

    /// EVE notified my characters of this, or another of them of the same.
    /// Only what's in danger is listed: all of it is in the Notifications
    /// window.
    pub fn eve(&mut self, message: &Rc<eve::Message>, is_new: bool) {
        if !message.is_intel() {
            return;
        }
        self.eve_entry(message, is_new);
        self.tidy();
    }

    /// It's what the alerts with these sentences ask for.
    pub fn asked_eve(&mut self, message: &Rc<eve::Message>, because: &[String], held_back: bool) {
        if !message.is_intel() {
            return;
        }
        let because: Vec<String> = because.iter().map(|b| reason(b)).collect();
        let i = self.eve_entry(message, false);
        let entry = Rc::make_mut(&mut self.kept[i]);
        entry.ask(message.time, &because);
        if !held_back {
            self.unseen.insert(entry.id);
        }
        self.tidy();
    }

    /// The place of the entry for `message`, as it's known now.
    fn eve_entry(&mut self, message: &Rc<eve::Message>, is_new: bool) -> usize {
        let is_it = |e: &Rc<Entry>| matches!(&e.what, What::Eve(m) if m.id == message.id);
        match self.kept.iter().position(is_it) {
            Some(i) => {
                Rc::make_mut(&mut self.kept[i]).what = What::Eve(message.clone());
                i
            }
            None => {
                let what = What::Eve(message.clone());
                self.begin(message.system, message.time, what, is_new);
                self.before.ask(Rc::make_mut(&mut self.kept[0]), message.id);
                0
            }
        }
    }

    /// These characters logged out: what EVE notified only them of goes.
    pub fn logged_out(&mut self, gone: &HashSet<u64>) {
        self.kept.retain_mut(|entry| {
            let What::Eve(message) = &entry.what else {
                return true;
            };
            let mut left = vec![message.clone()];
            without(&mut left, gone, |m| m);
            let Some(left) = left.pop() else {
                return false;
            };
            if left != *message {
                Rc::make_mut(entry).what = What::Eve(left);
            }
            true
        });
    }

    /// An intel watcher saw Local change: a line for each change in a
    /// system, or each system it can't see any more, whether alerts ask for
    /// such a change or not.
    pub fn watched(&mut self, watcher: &str, watch: &Watch) {
        for (system, time, watched) in self.watch_lines(watcher, watch) {
            self.watch_entry(system, time, watched);
        }
        self.tidy();
    }

    /// The same, of what's no news: who was there already when it was asked
    /// first. After a restart that's told since the last line about it.
    pub fn watched_quietly(&mut self, watcher: &str, watch: &Watch) {
        let mut watch = watch.clone();
        if let Watch::Local { system, before, .. } = &mut watch {
            let last = self.kept.iter().find_map(|e| match &e.what {
                What::Watch(w) if e.system == Some(*system) && w.watcher == watcher => Some((e, w)),
                _ => None,
            });
            let last = last.filter(|(e, _)| before.is_empty() && self.before.has(e));
            if let Some((_, last)) = last {
                *before = last.there.clone();
            }
        }
        self.watched(watcher, &watch);
    }

    /// Alerts with these sentences went off for what a watcher saw.
    pub fn asked_watch(&mut self, watcher: &str, watch: &Watch, because: &[String]) {
        for (system, time, watched) in self.watch_lines(watcher, watch) {
            let id = self.watch_entry(system, time, watched);
            if let Some(entry) = self.kept.iter_mut().find(|e| e.id == id) {
                Rc::make_mut(entry).ask(time, because);
                self.unseen.insert(id);
            }
        }
        self.tidy();
    }

    /// The lines of what a watcher saw: where, when, and what. Friends never
    /// count, nor are they counted.
    fn watch_lines(&self, watcher: &str, watch: &Watch) -> Vec<(usize, i64, Watched)> {
        match watch {
            Watch::Local {
                system,
                read,
                before,
                there,
                came,
                said,
            } => {
                let hostiles_of = |found: &[Found]| self.who.without_friends(found, |_| false);
                let (before, there, came) =
                    (hostiles_of(before), hostiles_of(there), hostiles_of(came));
                let Some(moved) = Moved::between(&before, &there, came) else {
                    return Vec::new();
                };
                let watched = Watched {
                    watcher: watcher.to_string(),
                    change: moved.change,
                    there,
                    came: moved.came,
                    joined: moved.joined,
                    left: moved.left,
                    said: said.clone(),
                };
                vec![(*system, *read, watched)]
            }
            Watch::Blind { systems, since } => {
                let blind = Watched {
                    watcher: watcher.to_string(),
                    change: Sees::Blind,
                    there: Vec::new(),
                    came: Vec::new(),
                    joined: 0,
                    left: 0,
                    said: Sides::new(),
                };
                let lines = systems.iter().map(|&s| (s, *since, blind.clone()));
                lines.collect()
            }
        }
    }

    /// The ID of the entry of a line, which may be there already: what was
    /// seen and what alerts went off for come apart.
    fn watch_entry(&mut self, system: usize, time: i64, watched: Watched) -> u64 {
        let same = |e: &&Rc<Entry>| {
            (e.system, e.time) == (Some(system), time)
                && matches!(&e.what, What::Watch(w)
                    if (&w.watcher, w.change) == (&watched.watcher, watched.change))
        };
        match self.kept.iter().find(same) {
            Some(entry) => entry.id,
            // News only if an alert says so: reads come every few seconds.
            None => self.begin(Some(system), time, What::Watch(Box::new(watched)), false),
        }
    }

    /// Dopamisk has something to say of itself: of an intel website to log
    /// in to again, by its ID, if `website`.
    pub fn say(&mut self, time: i64, title: String, text: String, website: Option<String>) {
        let what = What::Dopamisk {
            title,
            text,
            website,
        };
        self.begin(None, time, what, true);
        self.tidy();
    }

    /// An alert went off for who was seen in my own client. `grows`: others
    /// were there already, so it's still the same. `held_back`: the alert was
    /// resting.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn threat(&mut self, mut threat: Threat, grows: bool, held_back: bool) {
        let (time, because) = (threat.note.time, threat.note.because.clone());
        let goes_on = |e: &Rc<Entry>| {
            let same = matches!(&e.what, What::Threat(t) if t.is_where(&threat.note));
            same && grows && time - e.time < QUIET
        };
        match self.kept.iter().position(goes_on) {
            Some(i) => {
                let entry = Rc::make_mut(&mut self.kept[i]);
                entry.time = entry.time.max(time);
                entry.ask(time, &because);
                if let What::Threat(before) = &mut entry.what {
                    threat.keep(&before.note);
                    threat.alerts.splice(0..0, before.alerts.drain(..));
                    **before = threat;
                }
                if !held_back {
                    self.unseen.insert(entry.id);
                }
            }
            None => {
                let system = system_of(&threat.note);
                self.begin(system, time, What::Threat(Box::new(threat)), true);
                Rc::make_mut(&mut self.kept[0]).ask(time, &because);
            }
        }
        self.tidy();
    }

    /// `note` knows more of who the alert with this number was for. That's
    /// nothing new to be told of.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn identify(&mut self, alert: u64, note: Notification) {
        let is_it = |e: &Rc<Entry>| matches!(&e.what, What::Threat(t) if t.alerts.contains(&alert));
        let Some(i) = self.kept.iter().position(is_it) else {
            return;
        };
        if let What::Threat(threat) = &mut Rc::make_mut(&mut self.kept[i]).what {
            if threat.alerts.last() == Some(&alert) {
                (threat.note, threat.identified) = (note, true);
            } else if !threat.identified {
                // Late, and the last one may not ask who they are.
                threat.keep(&note);
            }
        }
    }

    /// A report of `system`, as [`crate::intel::state::State`] takes it.
    pub fn report(&mut self, message: Message, system: usize, sense: &Sense, now: i64) {
        let time = message.time;
        if !sense.questions.is_empty() {
            return;
        }
        if sense.clears() {
            self.clear(message, system);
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
        let news = now - time < NEW && !self.before.is_seen(system, time);
        let of = message.clone();
        match self.going_on(system, time) {
            Some(entry) if !found.is_empty() => {
                entry.learn(time, named, &found, Some(message));
                let id = entry.id;
                news.then(|| self.unseen.insert(id));
            }
            None if found.iter().any(says) => {
                let what = What::Intel(entry::Intel::default());
                self.begin(Some(system), time, what, news);
                Rc::make_mut(&mut self.kept[0]).learn(time, named, &found, Some(message));
            }
            _ => {}
        }
        self.mark(system, time);
        self.tidy();
        self.join(&of);
    }

    /// The same message may have been told already, for an alert about
    /// chat: the entry of its system has it now.
    fn join(&mut self, message: &Message) {
        let is_it = |e: &Rc<Entry>| matches!(&e.what, What::Note(n) if message.is_of(n));
        let has = |e: &Rc<Entry>| matches!(&e.what, What::Intel(i) if i.message.as_ref() == Some(message));
        let Some(to) = self.kept.iter().position(has) else {
            return;
        };
        if let Some(at) = self.kept.iter().position(is_it) {
            let note = self.kept[at].clone();
            let to = Rc::make_mut(&mut self.kept[to]);
            to.ask(note.time, &note.alerts);
            if self.unseen.remove(&note.id) {
                self.unseen.insert(to.id);
            }
            self.kept.remove(at);
        }
    }

    /// A kill: part of what goes on there if something does, else
    /// something new if it `counts`.
    pub fn kill(&mut self, kill: &Kill, counts: bool, now: i64) {
        let time = kill.time;
        let lost = Found::Kill {
            id: kill.id,
            lost: kill.lost,
            victim: kill.victim.as_ref().map(|p| (p.id, p.name.clone())),
        };
        let pilots = kill.attackers.iter().map(|p| Found::Pilot {
            id: p.id,
            name: p.name.clone(),
            ship: p.ship,
        });
        let ships = (kill.ships.iter()).map(|&(ship, count)| Found::Ship { ship, count });
        let mut found: Vec<Found> = pilots.chain(ships).collect();
        let news = now - time < NEW && !self.before.is_seen(kill.system, time);
        // What it belongs to may be over.
        let during = |e: &&mut Rc<Entry>| {
            let within = time <= e.time && time >= e.began - QUIET;
            is_intel_of(e, kill.system) && !e.is_clear() && within
        };
        if let Some(entry) = self.kept.iter_mut().find(during) {
            // Who's there was told since.
            Rc::make_mut(entry).learn(time, false, &[lost], None);
            return;
        }
        found.push(lost);
        if let Some(entry) = self.going_on(kill.system, time) {
            entry.learn(time, false, &found, None);
            let id = entry.id;
            news.then(|| self.unseen.insert(id));
        } else if counts {
            let what = What::Intel(entry::Intel::default());
            self.begin(Some(kill.system), time, what, news);
            Rc::make_mut(&mut self.kept[0]).learn(time, false, &found, None);
        }
        self.mark(kill.system, time);
        self.tidy();
    }

    /// Only of what was told before: there's nothing else to clear.
    fn clear(&mut self, message: Message, system: usize) {
        let time = message.time;
        let last = self.kept.iter_mut().find(|e| is_intel_of(e, system));
        match last {
            Some(last) if last.is_clear() => {
                Rc::make_mut(last).learn(time, false, &[], Some(message));
            }
            Some(last) if last.time <= time => {
                let intel = entry::Intel {
                    clear: true,
                    message: Some(message),
                    ..Default::default()
                };
                // No news to count.
                self.begin(Some(system), time, What::Intel(intel), false);
            }
            _ => {}
        }
        self.tidy();
    }

    /// What's happening in a system at `time`, if that isn't over.
    fn going_on(&mut self, system: usize, time: i64) -> Option<&mut Entry> {
        let last = self.kept.iter_mut().find(|e| is_intel_of(e, system))?;
        (!last.is_clear() && time - last.time < QUIET).then(|| Rc::make_mut(last))
    }

    /// Returns its ID. It's the first until [`History::tidy`] puts it in
    /// its place, before those told of in the same second.
    fn begin(&mut self, system: Option<usize>, time: i64, what: What, news: bool) -> u64 {
        self.count += 1;
        let id = self.count;
        let entry = Entry {
            id,
            time,
            began: time,
            system,
            alerts: Vec::new(),
            alerted: None,
            what,
        };
        if news {
            self.unseen.insert(id);
        }
        self.kept.insert(0, Rc::new(entry));
        id
    }

    fn tidy(&mut self) {
        self.kept.sort_by_key(|e| std::cmp::Reverse(e.time));
    }
}

/// Who came and who left, between two reads of Local.
struct Moved {
    change: Sees,
    /// Those with a name.
    came: Vec<Found>,
    joined: u32,
    left: u32,
}

impl Moved {
    /// `came`: those the watcher says came. None if the same are there. One
    /// who has a name now, or has none any more, neither came nor left.
    fn between(before: &[Found], there: &[Found], came: Vec<Found>) -> Option<Moved> {
        let (was, now) = (hostiles(before), hostiles(there));
        let named = |found: &Found| matches!(found, Found::Pilot { .. });
        let not_in = |all: &[Found], others: &[Found]| -> Vec<Found> {
            let is_new = |f: &&Found| named(f) && !others.iter().any(|o| o.same(f));
            all.iter().filter(is_new).cloned().collect()
        };
        let unnamed = |found: &[Found]| {
            let named = found.iter().filter(|f| named(f)).count();
            hostiles(found).saturating_sub(u32::try_from(named).unwrap_or(u32::MAX))
        };
        let (others_were, others_are) = (unnamed(before), unnamed(there));
        // So many of `found` at least, but for those who may be the others.
        let moved = |found: &[Found], others: u32, by_count: u32| {
            (hostiles(found).saturating_sub(others)).max(by_count)
        };
        let gone = not_in(before, there);
        let left = moved(
            &gone,
            others_are.saturating_sub(others_were),
            was.saturating_sub(now),
        );
        let change = local_change(was, now, hostiles(&came));
        let (came, joined) = match change {
            Some(_) => {
                let joined = hostiles(&came);
                (came.into_iter().filter(named).collect(), joined)
            }
            None => {
                let came = not_in(there, before);
                let others = others_were.saturating_sub(others_are);
                let joined = moved(&came, others, now.saturating_sub(was));
                (came, joined)
            }
        };
        let change = match change {
            Some(change) => change,
            None if joined > 0 => Sees::Joins,
            None if left > 0 => Sees::Hostiles,
            None => return None,
        };
        Some(Moved {
            change,
            came,
            joined,
            left,
        })
    }
}

/// How much is new: what my alerts asked for, or Dopamisk saw near my
/// characters, and the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct News {
    pub asked: usize,
    pub others: usize,
    /// All that's new, for a window that has nothing else.
    pub new: usize,
}

/// Where a notification is about, by its index in the universe.
fn system_of(note: &Notification) -> Option<usize> {
    let systems = &eve_data::universe().systems;
    let id = note.system?;
    systems.iter().position(|s| s.id == id)
}

/// An entry for what goes on in `system`.
fn is_intel_of(entry: &Entry, system: usize) -> bool {
    matches!(entry.what, What::Intel(_)) && entry.system == Some(system)
}

/// Both are of the same chat message.
fn is_said_in(a: &Notification, b: &Notification) -> bool {
    a.author.is_some()
        && (&a.author, &a.channel, &a.text) == (&b.author, &b.channel, &b.text)
        && a.time == b.time
}

impl Message {
    /// Whether an alert was about this one. Its words may be put together
    /// another way.
    fn is_of(&self, note: &Notification) -> bool {
        let is = |a: &str, b: &Option<String>| Some(reason(a)) == *b;
        self.time == note.time && is(&self.author, &note.author) && is(&self.channel, &note.channel)
    }
}

impl Entry {
    /// What was `found` in its system, with `replace` in place of who was
    /// there before, and who said so.
    fn learn(&mut self, time: i64, replace: bool, found: &[Found], said: Option<Message>) {
        let What::Intel(intel) = &mut self.what else {
            return;
        };
        // Without a message, it's a kill.
        let by = (said.as_ref()).map_or(Source::ZKILLBOARD, |m| Source::channel(&m.channel));
        merge(&mut intel.found, &Mention::new(by, time), replace, found);
        // They may be read in another order than they were said.
        let last = intel.message.as_ref().map_or(i64::MIN, |m| m.time);
        if let Some(said) = said.filter(|m| m.time >= last) {
            intel.message = Some(said);
        }
        self.time = self.time.max(time);
    }

    fn ask(&mut self, time: i64, alerts: &[String]) {
        self.alerted = self.alerted.max(Some(time));
        for alert in alerts {
            if !self.alerts.contains(alert) {
                self.alerts.push(alert.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{types, universe};
    use crate::intel::kills::Pilot;
    use crate::notifications::Own;

    const HERE: usize = 7;
    /// When all that's told here is old.
    const OLD: i64 = 10_000_000_000;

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
            self.0.settle(OLD);
            told
        }

        fn report(&mut self, time: i64, system: usize, sense: &Sense, now: i64) {
            self.tell(|h| h.report(said(time, "Scout", "test.intel"), system, sense, now));
        }

        fn kill(&mut self, kill: &Kill, counts: bool, now: i64) {
            self.tell(|h| h.kill(kill, counts, now));
        }

        fn asked_for(&mut self, system: usize, time: i64, alerts: Vec<String>) {
            self.tell(|h| h.asked_for(system, time, alerts));
        }

        fn restart(&mut self) {
            self.tell(|h| h.restart(0));
        }

        fn see(&mut self) {
            let all: Vec<u64> = self.entries().iter().map(|e| e.id).collect();
            self.0.see(all);
        }

        /// What's new, whoever asked for it.
        fn unseen(&self) -> usize {
            self.news().asked + self.news().others
        }

        /// With the main window's range so many jumps, `HERE` in it, the next
        /// system 5 away, the one after 10 and so on.
        fn choose(&mut self, near: Near, within: u32) {
            let mut range = Range::default();
            (range.near, range.jumps) = (near, within);
            let jumps = (0..500).map(|i| (HERE + i, i as u32 * 5)).collect();
            assert!(self.0.choose(range, Vec::new(), &Rc::new(jumps), OLD));
        }

        /// What the main window's range lets in.
        fn entries(&self) -> Vec<Rc<Entry>> {
            let list = self.list(&self.range, OLD).into_iter();
            list.map(|i| self.kept[i].clone()).collect()
        }

        fn news(&self) -> News {
            self.news_of(self.entries().iter())
        }

        fn systems(&self) -> Vec<usize> {
            self.entries()
                .iter()
                .map(|e| e.system.unwrap() - HERE)
                .collect()
        }
    }

    fn said(time: i64, author: &str, channel: &str) -> Message {
        Message {
            time,
            author: author.into(),
            channel: channel.into(),
            text: "As it was said".into(),
        }
    }

    fn all_intel() -> Told {
        let mut told = Told::default();
        told.choose(Near::Everywhere, 0);
        told
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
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
            attackers: vec![Pilot::made_up(1, "Pilot 1")],
            ships: vec![(types().ship("Sabre").unwrap().id, 1)],
        }
    }

    /// When and what, the newest first.
    fn all(history: &Told) -> Vec<(i64, String)> {
        let say = |e: &Rc<Entry>| {
            let said = e.said(universe(), types(), &Standings::default());
            let what = std::iter::once(said.first).chain(said.rest);
            (e.time, what.collect::<Vec<_>>().join("; "))
        };
        history.entries().iter().map(say).collect()
    }

    /// What a watcher saw in Local `at`: `was` hostiles before, nobody
    /// named, then `there` of whom `came` came.
    fn local(at: usize, read: i64, was: u32, there: &[u64], came: &[u64]) -> Watch {
        Watch::Local {
            system: at,
            read,
            before: match was {
                0 => Vec::new(),
                n => vec![Found::Others(n)],
            },
            there: there.iter().map(|&id| pilot(id)).collect(),
            came: came.iter().map(|&id| pilot(id)).collect(),
            said: Sides::new(),
        }
    }

    #[test]
    fn a_watcher_line_tells_reds_from_neutrals() {
        use crate::intel::website::Side;
        let mut history = all_intel();
        let mut watch = local(HERE, 100, 0, &[1, 2, 3], &[1, 2, 3]);
        if let Watch::Local { said, .. } = &mut watch {
            *said = Sides::from([(1, Side::Red), (2, Side::Neutral)]);
        }
        history.tell(|h| h.watched("Tower", &watch));
        assert_eq!(
            all(&history),
            [(
                100,
                "1 red, 1 neutral, 1 other in Local:; Pilot 1; Pilot 2; Pilot 3".into()
            )]
        );
    }

    #[test]
    fn a_line_for_each_change_a_watcher_saw() {
        let mut history = all_intel();
        let saw = |history: &mut Told, watch: Watch| history.tell(|h| h.watched("Tower", &watch));
        saw(&mut history, local(HERE, 100, 0, &[1, 2], &[1, 2]));
        saw(&mut history, local(HERE, 110, 2, &[3, 1, 2], &[3]));
        saw(&mut history, local(HERE, 120, 3, &[], &[]));
        saw(
            &mut history,
            Watch::Blind {
                systems: vec![HERE, HERE + 1],
                since: 130,
            },
        );
        // Nobody named: the count alone.
        let unnamed = Watch::Local {
            system: HERE + 2,
            read: 135,
            before: Vec::new(),
            there: vec![Found::Others(2)],
            came: Vec::new(),
            said: Sides::new(),
        };
        saw(&mut history, unnamed);
        // Fewer, but not none: no alert asks for that.
        saw(&mut history, local(HERE, 140, 3, &[1, 2], &[]));
        assert_eq!(
            all(&history),
            [
                (140, "1 left, 2 hostiles in Local:; Pilot 1; Pilot 2".into()),
                (135, "2 hostiles in Local".into()),
                (130, "Not read for 2 minutes".into()),
                (130, "Not read for 2 minutes".into()),
                (120, "No hostiles in Local any more".into()),
                (
                    110,
                    "3 hostiles in Local, 1 joined:; Pilot 3; Pilot 1; Pilot 2".into()
                ),
                (100, "2 hostiles in Local:; Pilot 1; Pilot 2".into()),
            ]
        );
        assert!(history.entries().iter().all(|e| e.kind() == Kind::Watcher));
        assert_eq!(history.entries()[0].sources(), [Source::website("Tower")]);
        // Reads come every few seconds: none is news by itself.
        assert_eq!(history.unseen(), 0);
    }

    #[test]
    fn a_line_whenever_who_is_in_local_changes() {
        use crate::standings::tests::{ana_and, FRIEND};
        // Who was there, who is, and who came as far as the watcher knows.
        let line = |before: &[Found], there: &[Found], came: &[Found]| {
            let mut history = all_intel();
            history.0.know(Rc::new(ana_and()));
            let watch = Watch::Local {
                system: HERE,
                read: 100,
                before: before.to_vec(),
                there: there.to_vec(),
                came: came.to_vec(),
                said: Sides::new(),
            };
            history.tell(|h| h.watched("Tower", &watch));
            assert_eq!(history.unseen(), 0);
            all(&history).pop().map(|(_, line)| line)
        };
        let says = |line: &str| Some(line.to_string());
        let (ana, bob, cyd, friend) = (pilot(2), pilot(3), pilot(4), pilot(FRIEND));
        let others = |n| Found::Others(n);
        let both = [ana.clone(), bob.clone()];
        // There already when Dopamisk started.
        assert_eq!(
            line(&[], &both, &[]),
            says("2 hostiles in Local:; Pilot 2; Pilot 3")
        );
        assert_eq!(
            line(&both, &both[1..], &[]),
            says("1 left, 1 hostile in Local:; Pilot 3")
        );
        assert_eq!(
            line(&[others(3)], &[others(1)], &[]),
            says("2 left, 1 hostile in Local")
        );
        // One for another: a new one, and one who was there a while ago.
        for came in [&both[1..], &[]] {
            assert_eq!(
                line(&both[..1], &both[1..], came),
                says("1 left, 1 hostile in Local, 1 joined:; Pilot 3")
            );
        }
        // More of them, that no alert has as joining.
        assert_eq!(
            line(&both[..1], &both, &[]),
            says("2 hostiles in Local, 1 joined:; Pilot 3; Pilot 2")
        );
        assert_eq!(
            line(&both[..1], &[ana.clone(), others(2)], &[]),
            says("3 hostiles in Local, 2 joined:; Pilot 2; +2")
        );
        assert_eq!(line(&both, &[], &[]), says("No hostiles in Local any more"));
        // The same, in another order, or with a name that was looked up since
        // or that can't be read any more.
        assert_eq!(line(&both, &[bob.clone(), ana.clone()], &[]), None);
        let unsure = [ana.clone(), others(1)];
        assert_eq!(line(&unsure, &both, &[]), None);
        assert_eq!(line(&both, &unsure, &[]), None);
        // Friends never count.
        let with_friend = [ana.clone(), friend.clone()];
        assert_eq!(line(&with_friend, &both[..1], &[]), None);
        assert_eq!(
            line(&both[..1], &with_friend, std::slice::from_ref(&friend)),
            None
        );
        assert_eq!(line(&[], &[friend], &[]), None);
        // Nobody's counted twice: one who came has no name yet.
        assert_eq!(
            line(&[others(2)], &[cyd, others(3)], &[others(1)]),
            says("4 hostiles in Local, 1 joined:; Pilot 4; +3")
        );
    }

    #[test]
    fn every_line_stays_for_its_hour() {
        let mut history = all_intel();
        let range = history.range.clone();
        let lines = |history: &Told, now| history.list(&range, now).len();
        let blind = |i: i64| Watched {
            watcher: format!("Tower {i}"),
            change: Sees::Blind,
            there: Vec::new(),
            came: Vec::new(),
            joined: 0,
            left: 0,
            said: Sides::new(),
        };
        for i in 0..200 {
            let there: &[u64] = if i % 2 == 0 { &[1] } else { &[] };
            let watch = local(HERE, i, (i % 2) as u32, there, there);
            history.0.watched("Tower", &watch);
            history.0.settle(i);
        }
        assert_eq!(lines(&history, 200), 200);
        // The first ones are an hour old, then all but the last few.
        assert_eq!(lines(&history, 3600), 199);
        assert_eq!(lines(&history, 3600 + 100), 99);
        history.0.settle(3600 + 190);
        assert_eq!(history.kept.len(), MOST);
        // What EVE told is listed for a day.
        use crate::eve_notifications::{examples, kinds::Group};
        let start = 1_797_711_600;
        for id in 0..80 {
            let mut message = examples::of(Group::Attacked, start + id).unwrap();
            message.id = id as u64;
            history.0.eve(&Rc::new(message), true);
        }
        history.0.settle(start + 86_400 - 1);
        assert_eq!(history.kept.len(), MOST + 80);
        history.0.settle(start + 90_000);
        assert_eq!(history.kept.len(), 2 * MOST);
        // Only so many, for the memory.
        for i in 0..LIMIT as i64 + 10 {
            history.0.watch_entry(HERE, start + i / 5, blind(i));
        }
        history.0.tidy();
        history.0.settle(start);
        assert_eq!(history.kept.len(), LIMIT + MOST);
    }

    #[test]
    fn a_watchers_line_gets_the_alerts_bell() {
        let mut history = all_intel();
        let watch = local(HERE, 100, 0, &[1], &[1]);
        // The alert may come first.
        history.tell(|h| h.asked_watch("Tower", &watch, &["Near".into()]));
        history.tell(|h| h.watched("Tower", &watch));
        let entries = history.entries();
        assert_eq!(entries.len(), 1, "one line");
        assert_eq!(entries[0].alerts, ["Near"]);
        assert_eq!(history.unseen(), 1);
    }

    #[test]
    fn a_watchers_lines_are_as_near_as_their_systems() {
        let mut history = Told::default();
        history.choose(Near::Jumps, 5);
        for (i, at) in [HERE, HERE + 1, HERE + 2].into_iter().enumerate() {
            let watch = local(at, 100 + i as i64, 0, &[1], &[1]);
            history.tell(|h| h.watched("Tower", &watch));
        }
        assert_eq!(history.systems(), [1, 0]);
    }

    #[test]
    fn says_which_alerts_asked_for_what_was_said() {
        let mut history = Told::default();
        history.asked_for(HERE, 100, vec!["Near".into(), "Titans".into()]);
        history.asked_for(HERE, 100, vec!["Near".into()]);
        assert_eq!(history.alerts_for(HERE, 100), ["Near", "Titans"]);
        assert!(history.alerts_for(HERE, 101).is_empty());
        assert!(history.alerts_for(HERE + 1, 100).is_empty());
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
        // Both, but not that it was clear.
        assert_eq!((all(&history).len(), history.unseen()), (3, 2));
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
        let lost = |time| (time, "Kill: Loki; Sabre; Pilot 1".to_string());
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
        assert_eq!(history.entries()[0].system, Some(MOST + 4));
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
        history.choose(Near::Jumps, 5);
        assert_eq!((history.systems(), history.unseen()), (vec![3, 1, 0], 3));
        history.choose(Near::Alerts, 5);
        assert_eq!((history.systems(), history.unseen()), (vec![3], 1));
        // The range is another: so is the list.
        history.choose(Near::Jumps, 0);
        assert_eq!(history.systems(), [3, 0]);
        history.choose(Near::Jumps, 10);
        assert_eq!(history.systems(), [3, 2, 1, 0]);
        // Nothing to list anew, to keep what's drawn.
        let (range, jumps) = (history.range.clone(), history.jumps.clone());
        assert!(!history.0.choose(range, Vec::new(), &jumps, OLD));
    }

    #[test]
    fn popups_open_for_what_is_listed() {
        let mut history = some(&[0, 1, 3], 3);
        let opens = |history: &Told| [0, 1, 3].map(|s| history.opens(HERE + s, 200));
        assert_eq!(opens(&history), [Some(200); 3]);
        history.choose(Near::Jumps, 0);
        // Since the alert asked for it.
        assert_eq!(opens(&history), [Some(200), None, Some(102)]);
        history.choose(Near::Alerts, 0);
        assert_eq!(opens(&history), [None, None, Some(102)]);
    }

    #[test]
    fn far_intel_pushes_out_nothing_near() {
        let mut history = some(&[0, 3], 3);
        history.choose(Near::Jumps, 5);
        for i in 0..2 * MOST {
            let time = 1000 + i as i64;
            history.report(time, HERE + 10 + i, &sense(&[pilot(2)]), time);
        }
        assert_eq!(history.systems(), [3, 0]);
        assert_eq!(history.kept.len(), MOST + 2);
        // As much as there's room for.
        history.choose(Near::Everywhere, 5);
        assert_eq!(history.entries().len(), MOST);
        assert_eq!(history.systems()[0], 9 + 2 * MOST);
        history.choose(Near::Alerts, 5);
        assert_eq!(history.systems(), [3]);
        history.choose(Near::Jumps, 0);
        assert_eq!(history.systems(), [3, 0]);
    }

    #[test]
    fn clear_is_listed_with_what_it_clears() {
        let mut history = some(&[2, 3], 3);
        for system in [2, 3] {
            history.report(200, HERE + system, &clear(), 200);
        }
        history.choose(Near::Alerts, 5);
        assert_eq!(history.systems(), [3, 3]);
        assert!(history.entries()[0].is_clear());
        history.choose(Near::Jumps, 5);
        assert_eq!(history.systems(), [3, 3]);
        history.choose(Near::Jumps, 10);
        assert_eq!(history.entries().len(), 4);
    }

    #[test]
    fn counts_only_what_is_listed() {
        let mut history = some(&[0], 0);
        history.choose(Near::Jumps, 5);
        history.see();
        history.report(150, HERE + 2, &sense(&[pilot(1)]), 150);
        assert_eq!(history.unseen(), 0);
        history.report(160, HERE + 1, &sense(&[pilot(1)]), 160);
        assert_eq!(history.unseen(), 1);
        // New once it's listed.
        history.choose(Near::Everywhere, 5);
        assert_eq!(history.unseen(), 2);
    }
    fn chat(time: i64, author: &str) -> Notification {
        let said = said(time, author, "test.intel");
        Notification {
            title: format!("{author} in test.intel"),
            author: Some(said.author),
            channel: Some(said.channel),
            because: vec!["When somebody writes".into()],
            ..Notification::new(time, Origin::Chat, said.text)
        }
    }

    fn attacked(time: i64, by: &str) -> Notification {
        Notification {
            title: "Mia is attacked".into(),
            own: Some(Own {
                character: "Mia".into(),
                danger: true,
            }),
            because: vec!["When one is attacked".into()],
            ..Notification::new(time, Origin::Game, format!("By {by}"))
        }
    }

    #[test]
    fn other_alerts_have_their_own_entries() {
        let mut history = all_intel();
        history.choose(Near::Alerts, 0);
        history.tell(|h| h.note(chat(100, "Ana"), None, false));
        history.tell(|h| h.note(attacked(110, "Bob"), Some(HERE), false));
        assert_eq!(
            history.news(),
            News {
                asked: 2,
                others: 0,
                ..News::default()
            }
        );
        history.see();
        // It goes on: the same entry, and nothing new while the alert rests.
        history.tell(|h| h.note(attacked(130, "Cyd"), Some(HERE), true));
        assert_eq!(history.entries().len(), 2);
        assert_eq!(all(&history)[0], (130, "Attacked; Mia; by Cyd".into()));
        assert_eq!(history.news(), News::default());
        history.tell(|h| h.note(attacked(140, "Cyd"), Some(HERE), false));
        assert_eq!(history.news().asked, 1);
        // Its notification was clicked.
        assert!(history.0.see_note(&attacked(140, "Cyd")));
        assert!(!history.0.see_note(&attacked(140, "Cyd")));
        // Later it's another one.
        history.tell(|h| h.note(attacked(140 + QUIET, "Cyd"), Some(HERE), false));
        assert_eq!(history.entries().len(), 3);
        // Nothing of it is in the channels.
        history.restart();
        assert_eq!(history.entries().len(), 3);
    }

    #[test]
    fn a_message_is_one_entry_whatever_asks_for_it() {
        for chat_first in [true, false] {
            let mut history = all_intel();
            let intel = |h: &mut Told| h.report(100, HERE, &sense(&[pilot(1)]), 100);
            if !chat_first {
                intel(&mut history);
            }
            history.tell(|h| h.note(chat(100, "Scout"), None, false));
            if chat_first {
                intel(&mut history);
            }
            assert_eq!(history.entries().len(), 1, "chat first: {chat_first}");
            let entry = &history.entries()[0];
            assert_eq!(entry.kind(), Kind::Intel);
            assert_eq!(entry.alerts, ["When somebody writes"]);
            assert_eq!(
                history.news(),
                News {
                    asked: 1,
                    others: 0,
                    ..News::default()
                }
            );
            // Somebody else's is another.
            history.tell(|h| h.note(chat(100, "Ana"), None, false));
            assert_eq!(history.entries().len(), 2);
        }
    }

    #[test]
    fn one_kind_does_not_push_out_another() {
        let mut history = all_intel();
        history.tell(|h| h.note(chat(1, "Ana"), None, false));
        history.report(2, HERE + 400, &sense(&[pilot(1)]), 2);
        for i in 0..MOST + 5 {
            let kill = Kill {
                id: i as u64,
                system: i,
                ..kill(10 + i as i64)
            };
            history.kill(&kill, true, 10);
        }
        let of = |kind| (history.entries().iter().filter(|e| e.kind() == kind)).count();
        assert_eq!(
            (of(Kind::Chat), of(Kind::Intel), of(Kind::Kill)),
            (1, 1, MOST)
        );
    }

    /// So many in Local of `HERE`, or on Mia's overview.
    fn threat(alert: u64, time: i64, origin: Origin, count: u32, by: &str) -> Threat {
        let local = origin == Origin::Local;
        Threat {
            alerts: vec![alert],
            identified: false,
            counted: format!("{count} {}", if local { "hostiles" } else { "entries" }),
            note: Notification {
                system: Some(universe().systems[HERE].id),
                found: local.then_some(Found::Others(count)).into_iter().collect(),
                because: vec!["When a hostile shows up".into()],
                own: Some(Own {
                    character: by.into(),
                    danger: true,
                }),
                ..Notification::new(time, origin, "")
            },
        }
    }

    #[test]
    fn what_eve_notifies_of_is_listed_once() {
        use crate::eve_notifications::{examples, kinds::Group};
        let attacked = |id, time, to: &[u64]| {
            let mut message = examples::of(Group::Attacked, time).unwrap();
            message.id = id;
            message.to = to.iter().map(|id| (*id, format!("Pilot {id}"))).collect();
            Rc::new(message)
        };
        let mut history = all_intel();
        let first = attacked(1, 1_797_711_600, &[1]);
        history.tell(|h| h.eve(&first, false));
        assert_eq!((history.entries().len(), history.unseen()), (1, 0));
        let said = all(&history)[0].1.clone();
        let wanted =
            "Under attack; Shield 94%; Jorin Vask (Example Raiders); Astrahus Example Haven";
        assert_eq!(said, wanted);
        assert!(history.entries()[0].is_danger(&Standings::default()));
        // Another was told as well, then an alert asks for it.
        let both = attacked(1, 1_797_711_600, &[1, 2]);
        history.tell(|h| h.eve(&both, false));
        let because = ["When it happens".to_string()];
        history.tell(|h| h.asked_eve(&both, &because, true));
        assert_eq!((history.entries().len(), history.unseen()), (1, 0));
        history.tell(|h| h.asked_eve(&both, &because, false));
        assert_eq!(history.news().asked, 1);
        let mut note = Notification::new(0, Origin::Eve, "");
        note.eve = vec![both];
        // One that counts several hasn't shown them.
        let mut counts = note.clone();
        counts.eve.push(attacked(3, 1_797_711_600, &[1]));
        assert!(!history.0.see_note(&counts));
        assert!(history.0.see_note(&note));
        // Of those not asked for, none with Only Alerts.
        history.tell(|h| h.eve(&attacked(2, 1_797_711_700, &[1]), true));
        assert_eq!((history.entries().len(), history.news().others), (2, 1));
        history.choose(Near::Alerts, 0);
        assert_eq!(history.entries().len(), 1);
        history.choose(Near::Everywhere, 0);
        // Who logs out takes theirs along.
        history.tell(|h| h.logged_out(&HashSet::from([1])));
        let left = history.entries().clone();
        assert_eq!(left.len(), 1);
        assert!(matches!(&left[0].what, What::Eve(m) if m.told_to() == "Pilot 2"));
        history.tell(|h| h.logged_out(&HashSet::from([2])));
        assert!(history.entries().is_empty());
    }

    /// EVE's own notifications have a window: only attacks stay, and nothing
    /// that comes from elsewhere goes with the rest.
    #[test]
    fn only_eves_own_news_left_for_its_window() {
        use crate::config::{IntelKind, IntelWindow};
        use crate::eve_notifications::{examples, kinds::Group};
        let mut history = all_intel();
        let because = ["When it happens".to_string()];
        for (id, group) in Group::ALL.into_iter().enumerate() {
            let mut message = examples::of(group, 1_797_711_600).unwrap();
            (message.id, message.time) = (id as u64, 100);
            let message = Rc::new(message);
            history.tell(|h| h.eve(&message, true));
            // Nor with an alert for it.
            history.tell(|h| h.asked_eve(&message, &because, false));
        }
        let of_eve: Vec<bool> = history
            .entries()
            .iter()
            .map(|e| e.system.is_some())
            .collect();
        assert_eq!(of_eve, [true, true], "an attack, and an entosis link");

        history.report(200, HERE, &sense(&[pilot(1)]), 200);
        history.kill(&kill(300 + QUIET), true, 300 + QUIET);
        let watch = local(HERE, 100, 0, &[1], &[1]);
        history.tell(|h| h.watched("Tower", &watch));
        history.tell(|h| h.asked_watch("Tower", &watch, &["Near".into()]));
        history.tell(|h| h.threat(threat(1, 100, Origin::Local, 1, "Mia"), false, false));
        history.tell(|h| {
            h.note(
                Notification::new(100, Origin::Chat, "In a chat"),
                None,
                false,
            )
        });
        history.tell(|h| h.say(100, "Logged out".into(), String::new(), None));
        let entries = history.entries();
        let sources: HashSet<Source> = entries.iter().flat_map(|e| e.sources()).collect();
        let kinds = [
            IntelKind::EveNotifications,
            IntelKind::ZKillboard,
            IntelKind::Threats,
            IntelKind::OtherChats,
            IntelKind::Dopamisk,
        ];
        let wanted = kinds.map(Source::Kind).into_iter();
        let wanted = wanted.chain([Source::channel("test.intel"), Source::website("Tower")]);
        assert_eq!(sources, wanted.collect());
        // The website's line has its alert, and a window shows all of them.
        let tower = |e: &&Rc<Entry>| e.sources() == [Source::website("Tower")];
        assert_eq!(entries.iter().find(tower).unwrap().alerts, ["Near"]);
        let own = IntelWindow::default();
        assert!(sources.iter().all(|s| s.is_shown(&own)));
    }

    #[test]
    fn who_is_seen_near_me_counts() {
        use Origin::{Grid, Local};
        let mut history = all_intel();
        history.choose(Near::Alerts, 0);
        history.tell(|h| h.threat(threat(1, 100, Local, 1, "Mia"), false, false));
        assert_eq!(history.news().asked, 1);
        assert_eq!(history.entries()[0].alerts, ["When a hostile shows up"]);
        // More come, whoever sees them.
        history.see();
        history.tell(|h| h.threat(threat(2, 120, Local, 3, "Ana"), true, false));
        assert_eq!((history.entries().len(), history.news().asked), (1, 1));
        assert!(all(&history)[0].1.starts_with("3 hostiles; In Local"));
        // Each has an overview of their own, and what's said of the system
        // is apart.
        history.tell(|h| h.threat(threat(3, 121, Grid, 2, "Mia"), true, false));
        history.tell(|h| h.threat(threat(4, 122, Grid, 2, "Ana"), true, false));
        history.report(123, HERE, &sense(&[pilot(1)]), 123);
        history.asked_for(HERE, 123, vec!["When somebody's there".into()]);
        assert_eq!(history.entries().len(), 4);
        // They had left before the next one came.
        history.tell(|h| h.threat(threat(5, 200, Local, 1, "Mia"), false, false));
        assert_eq!(history.entries().len(), 5);
        // The channels have nothing of it.
        history.restart();
        assert_eq!(history.entries().len(), 4);
        history.tell(|h| h.threat(threat(6, 200 + QUIET, Local, 2, "Mia"), true, false));
        assert_eq!(history.entries().len(), 5);
    }

    #[test]
    fn a_long_attack_leaves_room_for_threats() {
        use crate::eve_notifications::{examples, kinds::Group};
        let mut history = all_intel();
        let start = 1_797_711_600;
        history.tell(|h| h.threat(threat(1, start, Origin::Local, 1, "Mia"), false, false));
        for id in 0..60 {
            let mut message = examples::of(Group::Attacked, start + 60 + id).unwrap();
            message.id = id as u64;
            history.tell(|h| h.eve(&Rc::new(message), true));
        }
        let of = |history: &Told, kind| {
            let entries = history.entries();
            entries.iter().filter(|e| e.kind() == kind).count()
        };
        assert_eq!(
            (of(&history, Kind::Threat), of(&history, Kind::Eve)),
            (1, MOST)
        );
        // Nor the other way round, each system's Local being one.
        for i in 0..60 {
            let at = start + 200 + i * 2 * QUIET;
            history.tell(|h| h.threat(threat(2, at, Origin::Local, 1, "Mia"), false, false));
        }
        assert_eq!(
            (of(&history, Kind::Threat), of(&history, Kind::Eve)),
            (MOST, MOST)
        );
    }

    #[test]
    fn a_resting_alert_adds_to_what_it_told_of() {
        let mut history = all_intel();
        let more = |alert, count| threat(alert, 100 + alert as i64, Origin::Local, count, "Mia");
        history.tell(|h| h.threat(more(1, 1), false, false));
        history.see();
        history.tell(|h| h.threat(more(2, 2), true, true));
        assert_eq!(history.news().asked, 0);
        assert!(all(&history)[0].1.starts_with("2 hostiles"));
        // Somebody else, whom nothing told of: that's news here.
        history.tell(|h| h.threat(more(3, 1), false, true));
        assert_eq!(history.news().asked, 1);
    }

    #[test]
    fn who_they_are_comes_into_the_same_entry() {
        let mut history = all_intel();
        let local = |alert, count| threat(alert, 100 + alert as i64, Origin::Local, count, "Mia");
        let known = |alert, count, pilots: &[u64]| {
            let mut note = local(alert, count).note;
            note.found = pilots.iter().copied().map(pilot).collect();
            let others = count - pilots.len() as u32;
            note.found
                .extend((others > 0).then_some(Found::Others(others)));
            note
        };
        let said = |history: &Told| all(history)[0].1.clone();
        history.tell(|h| h.threat(local(1, 2), false, false));
        // Its card was dismissed before it's known who they are.
        assert!(history.0.see_note(&local(1, 2).note));
        history.tell(|h| h.identify(1, known(1, 2, &[1])));
        assert_eq!((history.entries().len(), history.unseen()), (1, 0));
        let by = "Seen by Mia's client";
        assert_eq!(
            said(&history),
            format!("2 hostiles; In Local; Pilot 1 +1; {by}")
        );
        // Somebody comes: who was known still is.
        history.tell(|h| h.threat(local(2, 3), true, false));
        assert_eq!(
            said(&history),
            format!("3 hostiles; In Local; Pilot 1 +2; {by}")
        );
        // Without a system no rows have them, only this.
        assert_eq!(
            history.entries()[0].details(&Standings::default()).text,
            "Pilot 1, 2 more"
        );
        // Of another one.
        history.tell(|h| h.identify(9, known(9, 2, &[1, 2])));
        assert_eq!(
            said(&history),
            format!("3 hostiles; In Local; Pilot 1 +2; {by}")
        );
        // The card of the first doesn't say that there are more.
        assert!(!history.0.see_note(&known(1, 2, &[1])));
        assert!(history.0.see_note(&known(2, 3, &[1, 2, 3])));
        // Late, of the first: it helps until the last one is known.
        history.tell(|h| h.identify(1, known(1, 2, &[1, 2])));
        assert!(said(&history).starts_with("3 hostiles; In Local; Pilot 1, Pilot 2 +1;"));
        history.tell(|h| h.identify(2, known(2, 3, &[3])));
        history.tell(|h| h.identify(1, known(1, 2, &[1, 2])));
        assert!(said(&history).starts_with("3 hostiles; In Local; Pilot 3 +2;"));
    }

    #[test]
    fn who_flies_what_stays_when_more_come() {
        let mut history = all_intel();
        let grid = |alert, count| threat(alert, 100 + alert as i64, Origin::Grid, count, "Mia");
        history.tell(|h| h.threat(grid(1, 1), false, false));
        let mut known = grid(1, 1).note;
        known.found = vec![pilot(1)];
        known.text = "Loki: Pilot 1".into();
        history.tell(|h| h.identify(1, known));
        history.tell(|h| h.threat(grid(2, 2), true, false));
        let entry = history.entries()[0].clone();
        assert_eq!(entry.details(&Standings::default()).text, "Loki: Pilot 1");
        assert_eq!(entry.pilots().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn what_alerts_asked_for_outlives_the_channels() {
        let mut history = some(&[0, 1], 1);
        // Read again from later on.
        history.tell(|h| h.restart(1000));
        assert_eq!(history.systems(), [1]);
    }
}
