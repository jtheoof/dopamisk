//! The last hour of the feed in a file, for the next start: what nobody tells
//! again. Reports come back from the chat logs, and what EVE notified of from
//! EVE. So nothing of EVE's is in it, which may be a contract, a mail or a
//! project: only which of its notifications alerts asked for, by number.

use super::entry::{Entry, What, EVE_LASTS, LASTS};
use super::History;
use crate::eve_data::universe;
use crate::intel::state::Dated;
use crate::notifications::Origin;
use crate::sovereignty::timer::Told;
use serde::{Deserialize, Serialize};
use serde_json::value::{to_raw_value, RawValue};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// How much of the entries is kept, in bytes: hours of a busy evening, but not
/// each change of a system with a hundred hostiles.
const MOST: usize = 1024 * 1024;
/// A larger file isn't Dopamisk's.
const LARGEST: u64 = 8 * MOST as u64;
/// How far ahead of the clock a time may be, in seconds.
const AHEAD: i64 = 60;
/// No sovereignty timer is further away.
const MONTH: i64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The newest first. One each, so that one that can't be read is left out
    /// alone.
    entries: Vec<Box<RawValue>>,
    /// Up to when the player saw what was reported, by the system's EVE ID.
    seen: HashMap<u32, i64>,
    /// What EVE notified of that alerts asked for.
    asked: HashMap<u64, Asked>,
}

#[derive(Deserialize)]
struct One {
    /// The player hasn't seen it.
    new: bool,
    entry: Entry,
}

/// The same, to write it.
#[derive(Serialize)]
struct Same<'a> {
    new: bool,
    entry: &'a Entry,
}

impl Kept {
    /// None if it isn't there or can't be read.
    pub fn read(file: &Path) -> Option<Kept> {
        let size = std::fs::metadata(file).ok()?.len();
        if size > LARGEST {
            eprintln!("{} is too large to be read: {size} bytes", file.display());
            return None;
        }
        crate::assets::load::read(file)
    }
}

/// Whether something of `time` is still listed after so many seconds.
fn is_within(time: i64, lasts: i64, now: i64) -> bool {
    time <= now.saturating_add(AHEAD) && now.saturating_sub(time) < lasts
}

/// Whether sovereignty timers that were told of can be: EVE lists them a few
/// days ahead, and an entry is kept for an hour.
fn can_be(told: &Told, now: i64) -> bool {
    told.timers.iter().all(|timer| {
        let near = now.saturating_sub(MONTH)..=now.saturating_add(MONTH);
        near.contains(&timer.start) && timer.score.is_none_or(|score| score <= 100)
    })
}

/// Whether nothing in an entry is a time or a score that can't be.
fn is_sound(entry: &Entry, now: i64) -> bool {
    if let What::Note(note) = &entry.what {
        if !note.contested.as_ref().is_none_or(|told| can_be(told, now)) {
            return false;
        }
    }
    let of_what = match &entry.what {
        What::Note(note) => vec![note.time],
        What::Threat(threat) => vec![threat.note.time],
        What::Intel(intel) => {
            let of = |d: &Dated| {
                let mentions = d.mentions.iter().map(|m| m.time);
                let all = mentions.chain([d.time]).chain(d.cleared);
                all.collect::<Vec<_>>()
            };
            intel.found.iter().flat_map(of).collect()
        }
        _ => Vec::new(),
    };
    let all = of_what.into_iter().chain([entry.began]);
    let mut all = all.chain(entry.alerted);
    all.all(|time| (0..=now.saturating_add(AHEAD)).contains(&time))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    time: i64,
    alerts: Vec<String>,
}

/// What's known from the file until it's told of again.
#[derive(Debug, Default)]
pub struct Before {
    /// Up to when the player saw what was reported of each system.
    seen: HashMap<usize, i64>,
    asked: HashMap<u64, Asked>,
    /// The last entry from the file.
    last: u64,
}

impl Before {
    /// The player saw what was reported of a system at `time`.
    pub fn is_seen(&self, system: usize, time: i64) -> bool {
        self.seen.get(&system).is_some_and(|&seen| time <= seen)
    }

    /// Whether an entry is from the file.
    pub fn has(&self, entry: &Entry) -> bool {
        entry.id <= self.last
    }

    /// Have alerts ask for what EVE notified of again.
    pub fn ask(&self, entry: &mut Entry, message: u64) {
        if let Some(asked) = self.asked.get(&message) {
            entry.ask(asked.time, &asked.alerts);
        }
    }
}

/// Whether nobody tells of it again.
fn is_lost(entry: &Entry) -> bool {
    match &entry.what {
        What::Watch(_) | What::Threat(_) | What::Dopamisk { .. } => true,
        What::Note(note) => note.origin != Origin::Eve && note.eve.is_empty(),
        // A kill is told again, but not listed once it's no news.
        What::Intel(intel) => intel.message.is_none() && !intel.clear,
        What::Eve(_) => false,
    }
}

impl History {
    /// What's to be in the file.
    pub fn to_keep(&self, now: i64) -> Kept {
        let is_new = |e: &Entry| self.unseen.contains(&e.id);
        let recent = |time: i64| is_within(time, LASTS, now);
        let mut size = 0;
        let lost = (self.kept.iter()).filter(|e| recent(e.time) && is_lost(e));
        let entries = lost.filter_map(|e| {
            let (new, entry) = (is_new(e), &**e);
            to_raw_value(&Same { new, entry }).ok()
        });
        let entries = entries.take_while(|one| {
            size += one.get().len();
            size <= MOST
        });
        let mut seen = self.before.seen.clone();
        let mut asked = self.before.asked.clone();
        for entry in &self.kept {
            match (&entry.what, entry.system, entry.alerted) {
                (What::Intel(_), Some(system), _) if !is_new(entry) => {
                    let last = seen.entry(system).or_insert(entry.time);
                    *last = entry.time.max(*last);
                }
                (What::Eve(message), _, Some(time)) => {
                    let alerts = entry.alerts.clone();
                    asked.insert(message.id, Asked { time, alerts });
                }
                _ => {}
            }
        }
        let id = |system: usize| universe().systems.get(system).map(|s| s.id);
        let seen = seen.into_iter().filter(|(_, time)| recent(*time));
        asked.retain(|_, asked| is_within(asked.time, EVE_LASTS, now));
        Kept {
            entries: entries.collect(),
            seen: seen.filter_map(|(s, time)| Some((id(s)?, time))).collect(),
            asked,
        }
    }

    /// Begin with what was kept, before anything else is told: that's no news.
    pub fn begin_with(&mut self, kept: Kept, now: i64) {
        let entries = kept.entries.into_iter();
        let entries = entries.filter_map(|one| serde_json::from_str::<One>(one.get()).ok());
        let counts = |e: &Entry| is_within(e.time, LASTS, now) && is_sound(e, now);
        for One { new, mut entry } in entries.filter(|one| counts(&one.entry)) {
            self.count += 1;
            entry.id = self.count;
            if new {
                self.unseen.insert(entry.id);
            }
            self.kept.push(Rc::new(entry));
        }
        let at = |id: u32| universe().with_id(id);
        let seen = kept.seen.into_iter();
        let seen = seen.filter(|(_, time)| is_within(*time, LASTS, now));
        let mut asked = kept.asked;
        asked.retain(|_, asked| is_within(asked.time, EVE_LASTS, now));
        self.before = Before {
            seen: seen
                .filter_map(|(id, time)| Some((at(id)?, time)))
                .collect(),
            asked,
            last: self.count,
        };
        self.tidy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::Sees;
    use crate::assets::load::write;
    use crate::eve_notifications::examples;
    use crate::eve_notifications::kinds::Group;
    use crate::feed::{Message, Threat};
    use crate::intel::kills::{Kill, Pilot};
    use crate::intel::state::{Found, Sense};
    use crate::intel::website::{Sides, Watch};
    use crate::notifications::{Nearest, Notification, Own};
    use crate::sovereignty::timer::{Timer, TimerEvent};
    use crate::test_dir::TestDir;

    const NOW: i64 = 1_797_711_600;

    fn at(system: &str) -> usize {
        universe().find(system).unwrap()
    }

    fn pilot(id: u64, name: &str) -> Found {
        Found::Pilot {
            id,
            name: name.into(),
            ship: None,
        }
    }

    fn local(read: i64, before: &[Found], there: &[Found], came: &[Found]) -> Watch {
        Watch::Local {
            system: at("HED-GP"),
            read,
            before: before.to_vec(),
            there: there.to_vec(),
            came: came.to_vec(),
            said: Sides::new(),
        }
    }

    fn threat(time: i64) -> Threat {
        let note = Notification {
            title: "Rook Mockup".into(),
            own: Some(Own {
                character: "Ana Prime".into(),
                danger: true,
            }),
            nearest: Some(Nearest {
                name: "Ana Prime".into(),
                system: at("SV5-8N"),
                character: true,
            }),
            found: vec![Found::Gate {
                to: at("SV5-8N"),
                ansiblex: false,
            }],
            ..Notification::new(time, Origin::Grid, "On the overview")
        };
        Threat {
            alerts: vec![4],
            identified: false,
            counted: "1 entry on Combat".into(),
            note,
        }
    }

    fn kill(time: i64) -> Kill {
        Kill {
            id: 7,
            time,
            system: at("GE-8JV"),
            lost: 670,
            victim: Some(Pilot::made_up(9, "Odo Example")),
            attackers: Vec::new(),
            ships: Vec::new(),
        }
    }

    /// Through the file, as a restart takes it.
    fn restart(history: &History, now: i64) -> History {
        let dir = TestDir::new();
        write(&dir, "last", &history.to_keep(now)).unwrap();
        let mut after = History::default();
        after.begin_with(Kept::read(&dir.join("last.json")).unwrap(), now);
        after.settle(now);
        after
    }

    /// All but their numbers, which count from one again.
    fn told(history: &History) -> Vec<Entry> {
        let mut all: Vec<Entry> = history.kept().iter().map(|e| Entry::clone(e)).collect();
        for entry in &mut all {
            entry.id = 0;
            if let What::Threat(threat) = &mut entry.what {
                threat.alerts.clear();
            }
        }
        all
    }

    #[test]
    fn what_nobody_tells_again_is_there_after_a_restart() {
        let mut history = History::default();
        let rook = [pilot(3, "Rook Mockup")];
        history.watched("Tower", &local(NOW - 50, &[], &rook, &rook));
        history.threat(threat(NOW - 40), false, false);
        history.say(NOW - 30, "Mining source stopped".into(), "Why".into(), None);
        history.kill(&kill(NOW - 20), true, NOW);
        let text = "Your drones are idle";
        history.note(Notification::new(NOW - 10, Origin::Game, text), None, false);
        let after = restart(&history, NOW);
        assert_eq!(told(&after), told(&history));
        assert_eq!(after.kept().len(), 5);
        // An alert of now has the number of one of before.
        let What::Threat(threat) = &after.kept()[3].what else {
            panic!("{:?}", after.kept()[3]);
        };
        assert!(threat.alerts.is_empty());
        // The same kill is told of again.
        let mut again = restart(&history, NOW);
        again.kill(&kill(NOW - 20), false, NOW);
        assert_eq!(told(&again), told(&history));
        // Older than the window lists it.
        assert_eq!(restart(&history, NOW + 3600 - 25).kept().len(), 2);
        assert!(restart(&history, NOW + 3600).kept().is_empty());
    }

    #[test]
    fn what_was_seen_stays_seen() {
        let mut history = History::default();
        history.say(NOW - 30, "One".into(), String::new(), None);
        history.see([1]);
        history.say(NOW - 20, "Two".into(), String::new(), None);
        let sense = Sense {
            systems: vec![at("HED-GP")],
            found: vec![pilot(3, "Rook Mockup")],
            ..Sense::default()
        };
        let report = |history: &mut History| {
            let message = Message {
                time: NOW - 10,
                author: "Scout".into(),
                channel: "test.intel".into(),
                text: "HED-GP Rook Mockup".into(),
            };
            history.report(message, at("HED-GP"), &sense, NOW);
            history.asked_for(at("HED-GP"), NOW - 10, vec!["Anyone".into()]);
        };
        report(&mut history);
        let new = |h: &History| -> Vec<bool> { h.kept().iter().map(|e| h.is_new(e.id)).collect() };
        assert_eq!(new(&history), [true, true, false]);
        // Chat tells of it again: it isn't in the file.
        let mut after = restart(&history, NOW);
        assert_eq!(new(&after), [true, false]);
        report(&mut after);
        assert_eq!(new(&after), [true, true, false]);

        let last = history.kept()[0].id;
        history.see([last]);
        // Also after two in a row, before chat was read.
        let mut after = restart(&restart(&history, NOW), NOW);
        report(&mut after);
        assert_eq!(new(&after), [false, true, false]);
    }

    #[test]
    fn nothing_that_eve_told_is_in_the_file() {
        let mut history = History::default();
        for (i, group) in Group::ALL.into_iter().enumerate() {
            let Some(mut message) = examples::of(group, NOW - 60) else {
                continue;
            };
            message.id = 100 + i as u64;
            // As if it was listed, whatever it is.
            message.danger = true;
            message.system = Some(at("HED-GP"));
            message.name = Some("A secret".into());
            message.contents = vec!["A secret".into()];
            let message = Rc::new(message);
            history.asked_eve(&message, &["Anything".into()], false);
            let note = Notification {
                eve: vec![message],
                ..Notification::new(NOW - 60, Origin::Eve, "A secret")
            };
            history.note(note, None, false);
        }
        assert!(history.kept().len() > 5);
        let kept = history.to_keep(NOW);
        assert!(kept.entries.is_empty());
        let text = serde_json::to_string(&kept).unwrap();
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn what_alerts_asked_for_of_eve_is_known_once_eve_tells_it_again() {
        let mut message = examples::of(Group::Attacked, NOW - 60).unwrap();
        message.id = 5;
        message.system = Some(at("HED-GP"));
        let message = Rc::new(message);
        assert!(message.is_intel());
        let mut history = History::default();
        history.asked_eve(&message, &["Any of mine".into()], false);
        let mut after = restart(&restart(&history, NOW), NOW);
        assert!(after.kept().is_empty());
        after.eve(&message, false);
        assert_eq!(told(&after), told(&history));
    }

    #[test]
    fn a_watcher_goes_on_from_its_last_line() {
        let (rook, vex) = (pilot(3, "Rook Mockup"), pilot(4, "Vex Placeholder"));
        let both = [rook.clone(), vex.clone()];
        let mut history = History::default();
        history.watched("Tower", &local(NOW - 50, &[], &both, &both));
        // The same are there when it's asked first.
        let mut after = restart(&history, NOW);
        after.watched_quietly("Tower", &local(NOW, &[], &both, &[]));
        assert_eq!(told(&after), told(&history));
        // One left meanwhile.
        let one = [rook.clone()];
        after.watched_quietly("Tower", &local(NOW + 5, &[], &one, &[]));
        let What::Watch(line) = &after.kept()[0].what else {
            panic!("{:?}", after.kept()[0]);
        };
        assert_eq!((line.left, line.joined, line.there.len()), (1, 0, 1));
        // From then on it's told as ever, and so is another watcher.
        after.watched_quietly("Tower", &local(NOW + 9, &[], &one, &[]));
        after.watched_quietly("Lookout", &local(NOW + 9, &[], &both, &[]));
        assert_eq!(after.kept().len(), 4);
    }

    #[test]
    fn a_broken_file_is_as_good_as_none_and_a_broken_line_is_left_out() {
        let dir = TestDir::new();
        let file = dir.join("last.json");
        std::fs::write(&file, "{\"entries\": [{\"new\"").unwrap();
        assert!(Kept::read(&file).is_none());
        // Nor is one read that's far larger than Dopamisk writes them.
        let large = std::fs::File::create(&file).unwrap();
        large.set_len(LARGEST + 1).unwrap();
        assert!(Kept::read(&file).is_none());

        let mut history = History::default();
        history.say(NOW, "One".into(), String::new(), None);
        let mut kept = history.to_keep(NOW);
        let broken = serde_json::json!({ "new": true, "entry": 3 });
        kept.entries.push(to_raw_value(&broken).unwrap());
        write(&dir, "last", &kept).unwrap();
        let mut after = History::default();
        after.begin_with(Kept::read(&file).unwrap(), NOW);
        assert_eq!(told(&after), told(&history));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn what_is_ahead_of_the_clock_is_left_out() {
        let mut history = History::default();
        history.say(NOW, "One".into(), String::new(), None);
        history.kill(&kill(NOW), true, NOW);
        let kept = history.to_keep(NOW);
        let id = universe().systems[at("HED-GP")].id;
        let begin = |time: i64, now: i64| {
            let mut kept = kept.clone();
            for one in &mut kept.entries {
                let text = one.get().replace(&NOW.to_string(), &time.to_string());
                *one = RawValue::from_string(text).unwrap();
            }
            kept.seen = HashMap::from([(id, time)]);
            let alerts = Vec::new();
            kept.asked = HashMap::from([(5, Asked { time, alerts })]);
            let mut after = History::default();
            after.begin_with(kept, now);
            after.settle(now);
            let _ = after.to_keep(now);
            let before = (after.before.seen.len(), after.before.asked.len());
            (after.kept().len(), before)
        };
        assert_eq!(begin(NOW, NOW), (2, (1, 1)));
        assert_eq!(begin(NOW + AHEAD, NOW), (2, (1, 1)));
        for time in [NOW + AHEAD + 1, i64::MAX, i64::MIN, -1] {
            assert_eq!(begin(time, NOW), (0, (0, 0)), "{time}");
        }
        // One time in an entry is enough.
        let mut kept = kept.clone();
        for one in &mut kept.entries {
            let (time, broken) = (format!("\"began\":{NOW}"), "\"began\":-9000000000000000000");
            assert!(one.get().contains(&time), "{one}");
            *one = RawValue::from_string(one.get().replace(&time, broken)).unwrap();
        }
        let mut after = History::default();
        after.begin_with(kept, NOW);
        assert!(after.kept().is_empty());
    }

    #[test]
    fn a_sovereignty_timer_that_cannot_be_is_left_out() {
        let timer = |start, score| Timer {
            id: 1,
            system: at("HED-GP"),
            start,
            defender: None,
            score: Some(score),
        };
        let kept = |start, score| {
            let (event, timers) = (TimerEvent::NearlyDecided, vec![timer(start, score)]);
            let note = Notification {
                contested: Some(Told { event, timers }),
                ..Notification::new(NOW, Origin::Sovereignty, "Example")
            };
            let mut history = History::default();
            history.note(note, None, false);
            let mut after = History::default();
            after.begin_with(history.to_keep(NOW), NOW);
            after.kept().len()
        };
        assert_eq!(kept(NOW - 3600, 100), 1);
        assert_eq!(kept(NOW + 3 * 24 * 3600, 60), 1);
        assert_eq!(kept(NOW, 101), 0);
        for start in [i64::MIN, i64::MAX, NOW + MONTH + 1] {
            assert_eq!(kept(start, 60), 0, "{start}");
        }
    }

    /// A system of `hostiles` where one leaves and one comes, `reads` times.
    fn busy(reads: i64, hostiles: u64) -> History {
        let there = |i: i64| -> Vec<Found> {
            let first = i as u64;
            let one = |id| pilot(id, &format!("Example Pilot {id}"));
            (first..first + hostiles).map(one).collect()
        };
        let mut history = History::default();
        for i in 0..reads {
            let (before, now) = (there(i), there(i + 1));
            let came = now.last().cloned().into_iter().collect::<Vec<_>>();
            history.watched("Tower", &local(NOW - reads + i, &before, &now, &came));
        }
        history
    }

    #[test]
    fn a_busy_hour_fits_and_the_newest_of_more_is_kept() {
        // Ten systems with five hostiles, a change a minute in each.
        let hour = busy(600, 5);
        assert_eq!(hour.to_keep(NOW).entries.len(), 600);
        // A fight of a hundred, a change at every read.
        let fight = busy(900, 100);
        let kept = fight.to_keep(NOW);
        let size: usize = kept.entries.iter().map(|e| e.get().len()).sum();
        assert!((MOST / 2..=MOST).contains(&size), "{size}");
        let mut after = History::default();
        let count = kept.entries.len();
        after.begin_with(kept, NOW);
        assert_eq!(told(&after), told(&fight)[..count]);
    }

    #[test]
    fn a_system_is_in_the_file_by_its_eve_id() {
        let mut history = History::default();
        let blind = Watch::Blind {
            systems: vec![at("HED-GP")],
            since: NOW,
        };
        history.watched("Tower", &blind);
        let kept = history.to_keep(NOW);
        let id = universe().systems[at("HED-GP")].id;
        let one: serde_json::Value = serde_json::from_str(kept.entries[0].get()).unwrap();
        assert_eq!(one["entry"]["system"], id);
        let What::Watch(line) = &restart(&history, NOW).kept()[0].what.clone() else {
            panic!();
        };
        assert_eq!(line.change, Sees::Blind);
    }
}
