//! Which rules something new sets off, and what to show for it. No clock,
//! thread or window here: it's told the time, and says what to do.
//!
//! One thing sets off one alert, whatever the rules it matches, and a
//! rule rests after one until its pause is over: for what happens in the
//! game, each character on its own.
//!
//! What happened before Dopamisk started, or too long ago, is no news.
//! EVE's notifications are late by nature: see `eve`.

pub mod eve;
pub mod sovereignty;

use super::game_log::{Event, Happened};
use super::rules::{
    AlertSettings, Cause, Chat, Cue, Game, GoodNews, Happening, Intel, MiningEvent, Near, Reported,
    Rule, Sees, Watchers, When,
};
use crate::eve_data;
use crate::feed::entry::lost_by;
use crate::intel::chat_log::{Message, EVE_SYSTEM};
use crate::intel::follow::Heard;
use crate::intel::kills::Kill;
use crate::intel::state::Found;
use crate::intel::website::{judged, Count, Sides, Watch};
use crate::notifications::{Nearest, Notification, Origin, Own};
use crate::notify::Urgency;
use crate::sovereignty::book::Change;
use crate::standings::Standings;
use crate::tackled::Holder;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// How old news may be, in seconds: the pilots of a message are looked up
/// first, and the computer's clock may not be EVE's.
const FRESH: i64 = 120;
/// What's depleted within so many seconds of the last is the same asteroid.
/// Each module that's on it stops at the end of its own cycle, and EVE doesn't
/// say which asteroid it was. The lines of one usually come less than 30 s
/// apart, and those of the next much later.
const SAME_ASTEROID: i64 = 30;
/// The same for a kill, which zKillboard has a minute or two later.
const FRESH_KILL: i64 = 300;
/// The same words by the same player within so many seconds are the same
/// report, also in another channel.
const SAME_REPORT: i64 = 30;
/// A kill this much before an alert in its system is what the alert was
/// about.
const SAME_FIGHT: i64 = 60;
/// Notifications that may come at once, and how long until one more may.
const BURST: u32 = 5;
const REFILL: i64 = 3;
/// So long after the last that was said of hostiles in a system, in seconds,
/// nobody waits to hear that it's clear.
const FORGOTTEN: i64 = 30 * 60;
/// The same sound isn't played twice within so many seconds.
const SOUND_GAP: i64 = 2;
/// Nor within so many for holds: a fleet's are full one after the other.
const HOLDS_GAP: i64 = 60;

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// What to say.
    pub note: Notification,
    /// Another alert told of it already: this one only adds to it.
    pub repeats: bool,
    pub popup: bool,
    pub desktop: bool,
    /// How urgent the desktop's is.
    pub urgency: Urgency,
    pub sound: Option<Cue>,
}

/// When a rule last alerted, and about what.
#[derive(Debug, Clone)]
struct Rest {
    rule: Rule,
    /// Of my characters, for what happens in the game.
    character: Option<String>,
    /// For what happens in the game: its sort. For what EVE notifies of: the
    /// type, and what it's about. For what
    /// an intel watcher sees: what, and the system.
    event: Option<(String, u64)>,
    at: i64,
    system: Option<usize>,
}

impl Rest {
    fn lasts(&self) -> i64 {
        i64::from(match self.character {
            Some(_) => self.rule.pause_in_game(),
            None => self.rule.repeat_secs,
        })
    }
}

/// What alerts told of a system, until it's clear.
#[derive(Debug)]
struct Story {
    /// The last time.
    at: i64,
    /// Those that told it.
    rules: Vec<Rule>,
}

/// A system that alerts told of is clear again.
#[derive(Debug, Clone, PartialEq)]
pub struct Cleared {
    /// By its EVE ID.
    pub system: u32,
    /// What to do, but for none if the alerts or Good News don't want any.
    pub alert: Option<Alert>,
}

/// An asteroid that was depleted, by the times in the logs.
#[derive(Debug)]
struct Asteroid {
    id: u64,
    first: i64,
    last: i64,
}

/// A character in combat, whose end a rule waits for.
#[derive(Debug, Clone)]
struct Fight {
    rule: Rule,
    character: String,
    last: i64,
    opponent: String,
}

#[derive(Debug)]
pub struct Engine {
    /// Nothing from before counts.
    started: i64,
    rules: Vec<Rule>,
    /// The names of my characters.
    pub mine: HashSet<String>,
    /// Who's a friend: they set nothing off. Whoever isn't known does, at
    /// once.
    pub who: Rc<Standings>,
    /// Where my characters in the game are.
    pub positions: Vec<(String, usize)>,
    /// Those of them known to be docked: ask for the ones
    /// [`Engine::unsure`] names. Anyone else may be in space.
    pub docked: HashSet<String>,
    rests: Vec<Rest>,
    /// The timers whose start was told of, by whose rule, ID and start.
    warned: Vec<(Rule, u64, i64)>,
    /// What changed about timers whose defender has no name yet, and when:
    /// for the rules that ask for some alliances only.
    unnamed: Vec<(Change, i64)>,
    fights: Vec<Fight>,
    /// The last messages, which may be repeated, or read again: their
    /// time, author and text.
    said: VecDeque<(i64, String, String)>,
    /// The last kills, by time and number.
    kills: VecDeque<(i64, u64)>,
    /// What the last messages set off, by time and what was said: the same
    /// one is heard as intel and as chat.
    told: VecDeque<(i64, String, Alert)>,
    tokens: u32,
    refilled: i64,
    sounded: Option<(i64, Cue)>,
    /// The same for holds.
    reminded: Option<(i64, Cue)>,
    /// The sentences of the rules that the last report or kill fits, also
    /// when they rest or there's no room for another alert.
    fits: Vec<String>,
    /// What was last said or happened, if a rule asks for it, also then.
    asked: Option<Notification>,
    /// By the system's index.
    stories: HashMap<usize, Story>,
    good_news: GoodNews,
    /// How loud all alerts are that have no volume of their own.
    volume: u8,
    cleared: Vec<Cleared>,
    /// When each system was last said to be clear: a kill from before that is
    /// part of what's over.
    clears: HashMap<usize, i64>,
    /// See [`Engine::take_sound_of_tackle`].
    of_tackle: Option<Cue>,
    /// Whose rest a clear system ended, where and when.
    ended: Vec<(Rule, usize, i64)>,
    /// By their EVE IDs: see [`Engine::take_hostile`].
    hostile: Vec<u32>,
    /// The last that were depleted.
    asteroids: Vec<Asteroid>,
    last_asteroid: u64,
    /// See [`Engine::take_asteroid`].
    of_asteroid: Option<u64>,
}

impl Engine {
    pub fn new(now: i64) -> Self {
        Engine {
            started: now,
            rules: Vec::new(),
            mine: HashSet::new(),
            who: Rc::default(),
            positions: Vec::new(),
            docked: HashSet::new(),
            rests: Vec::new(),
            warned: Vec::new(),
            unnamed: Vec::new(),
            fights: Vec::new(),
            said: VecDeque::new(),
            kills: VecDeque::new(),
            told: VecDeque::new(),
            tokens: BURST,
            refilled: now,
            sounded: None,
            reminded: None,
            fits: Vec::new(),
            asked: None,
            stories: HashMap::new(),
            good_news: GoodNews::default(),
            volume: AlertSettings::default().volume,
            cleared: Vec::new(),
            clears: HashMap::new(),
            ended: Vec::new(),
            of_tackle: None,
            hostile: Vec::new(),
            asteroids: Vec::new(),
            last_asteroid: 0,
            of_asteroid: None,
        }
    }

    /// Which asteroid was depleted at `time`, by a number of its own, and
    /// whether it's the first that's heard of it. One character's log may be
    /// read later than another's.
    fn asteroid(&mut self, time: i64, now: i64) -> (u64, bool) {
        (self.asteroids).retain(|a| now - a.last <= FRESH + SAME_ASTEROID);
        let same =
            |a: &&mut Asteroid| (a.first - SAME_ASTEROID..=a.last + SAME_ASTEROID).contains(&time);
        if let Some(a) = self.asteroids.iter_mut().find(same) {
            (a.first, a.last) = (a.first.min(time), a.last.max(time));
            return (a.id, false);
        }
        self.last_asteroid += 1;
        self.asteroids.push(Asteroid {
            id: self.last_asteroid,
            first: time,
            last: time,
        });
        (self.last_asteroid, true)
    }

    /// Which asteroid what just [`Engine::happened`] was about, by a number of
    /// its own. Only the first that's heard of it may be an alert.
    pub fn take_asteroid(&mut self) -> Option<u64> {
        self.of_asteroid.take()
    }

    /// The systems that what was just [`Engine::heard`] or
    /// [`Engine::watched`] says are clear, of those an alert told of. Once
    /// each, until it tells of them again.
    pub fn take_cleared(&mut self) -> Vec<Cleared> {
        std::mem::take(&mut self.cleared)
    }

    /// The systems that what was just [`Engine::heard`] or
    /// [`Engine::watched`] says hostiles are in, whether or not that alerts:
    /// that they're clear isn't true any more.
    pub fn take_hostile(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.hostile)
    }

    /// The sentences of the rules that what was just [`Engine::heard`] or
    /// [`Engine::killed`] fits, whether it alerted or a rule's pause held
    /// it back. Also for what's from before Dopamisk started, which never
    /// alerts. None for what isn't judged: what's old, or repeated.
    pub fn take_fits(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fits)
    }

    /// What was just [`Engine::said`] or [`Engine::happened`], if a rule
    /// asks for it, whether it alerted or was held back.
    pub fn take_asked(&mut self) -> Option<Notification> {
        self.asked.take()
    }

    /// The sound of what just [`Engine::happened`], if one of those that alert
    /// asks for being scrambled itself, not for any attack.
    pub fn take_sound_of_tackle(&mut self) -> Option<Cue> {
        self.of_tackle.take()
    }

    /// The rules that count from now on. One that was changed starts
    /// over.
    pub fn set_rules(&mut self, settings: &AlertSettings) {
        self.rules = Vec::new();
        for rule in settings.active() {
            // Twice the same is once.
            if rule.when.problem().is_none() && !self.rules.contains(rule) {
                self.rules.push(rule.clone());
            }
        }
        let rules = &self.rules;
        self.rests.retain(|r| rules.contains(&r.rule));
        self.fights.retain(|f| rules.contains(&f.rule));
        self.good_news.clone_from(&settings.good_news);
        self.volume = settings.volume;
        self.stories.retain(|_, story| {
            story.rules.retain(|r| rules.contains(r));
            !story.rules.is_empty()
        });
    }

    /// The characters for whom it matters, for what was just heard or seen on
    /// a killmail, whether they're docked: rules for undocked ones that it
    /// would set off near them.
    pub fn unsure<'a>(
        &self,
        heard: impl Iterator<Item = &'a Heard>,
        kills: impl Iterator<Item = &'a Kill>,
        now: i64,
    ) -> HashSet<String> {
        let rules = || {
            self.rules.iter().filter_map(|r| match &r.when {
                When::Intel(intel) if intel.asks_docked() => Some(intel),
                _ => None,
            })
        };
        let mut unsure = HashSet::new();
        if rules().next().is_none() {
            return unsure;
        }
        let heard = heard
            .filter(|h| self.is_news(h.report.time, now, FRESH))
            .map(|h| (h.sense.found.clone(), places(h), false));
        let kills = kills
            .filter(|k| self.is_news(k.time, now, FRESH_KILL))
            .map(|k| (seen(k), vec![k.system], true));
        for (found, systems, is_kill) in heard.chain(kills) {
            for intel in rules().filter(|i| i.kills || !is_kill) {
                if self.what(intel, &found).is_none() {
                    continue;
                }
                for &system in &systems {
                    let near = intel.near(system, &self.positions);
                    unsure.extend(near.map(|(_, (name, _))| name.clone()));
                }
            }
        }
        unsure
    }

    /// What of `found` a rule is about, for a title. Friends don't count,
    /// unless it names them.
    fn what(&self, rule: &Intel, found: &[Found]) -> Option<String> {
        rule.what(&self.who.without_friends(found, |f| rule.names(f)))
    }

    fn is_news(&self, time: i64, now: i64, fresh: i64) -> bool {
        time >= self.started && now - time <= fresh
    }

    /// Something was said in an intel channel.
    pub fn heard(&mut self, heard: &Heard, now: i64) -> Option<Alert> {
        self.fits.clear();
        self.fit_before_the_start(heard);
        let report = &heard.report;
        if !self.is_news(report.time, now, FRESH) || report.author == EVE_SYSTEM {
            return None;
        }
        let words: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
        let text = words.join(" ");
        if self.repeated(report.time, &report.author, &text) {
            return None;
        }
        self.reported(heard, text, now)
    }

    /// A message heard before has the ships of the scan it links to now: it
    /// may be what's asked for with them. What an alert did about it already
    /// isn't done again.
    pub fn scanned(&mut self, heard: &Heard, now: i64) -> Option<Alert> {
        self.fits.clear();
        self.fit_before_the_start(heard);
        let report = &heard.report;
        if !self.is_news(report.time, now, FRESH) || report.author == EVE_SYSTEM {
            return None;
        }
        let words: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
        let text = words.join(" ");
        // Said again a moment later, it was left out.
        let before = |(at, author, said): &(i64, String, String)| {
            (1..=SAME_REPORT).contains(&(report.time - at))
                && *author == report.author
                && *said == text
        };
        if self.said.iter().any(before) {
            return None;
        }
        self.reported(heard, text, now)
    }

    /// `text` is what `heard` says.
    fn reported(&mut self, heard: &Heard, text: String, now: i64) -> Option<Alert> {
        let report = &heard.report;
        // A question says nothing of what's there.
        if !heard.sense.questions.is_empty() {
            return None;
        }
        let found = self.whom(heard);
        let systems = places(heard);
        // Whoever moved on isn't where it was said to be clear.
        if heard.sense.clears() {
            if let Some(&system) = systems.first() {
                let note = Notification {
                    author: Some(report.author.clone()),
                    channel: Some(report.channel.clone()),
                    ..Notification::new(report.time, Origin::Intel, text.clone())
                };
                self.over(system, note, Vec::new());
            }
        }
        self.are_hostile(&found, &systems, report.time);
        let said = format!("{}: {text}", report.author);
        let note = Notification {
            author: Some(report.author.clone()),
            channel: Some(report.channel.clone()),
            ..Notification::new(report.time, Origin::Intel, text)
        };
        let alert = self.intel(&found, &systems, note, now)?;
        self.once(report.time, &said, alert)
    }

    /// Whether the same was said a moment ago, or this is read again.
    fn repeated(&mut self, time: i64, author: &str, text: &str) -> bool {
        let old = |(at, ..): &mut (i64, String, String)| time - *at > FRESH + SAME_REPORT;
        while self.said.pop_front_if(old).is_some() {}
        let same = |(at, a, t): &(i64, String, String)| {
            (time - at).abs() <= SAME_REPORT && a == author && t == text
        };
        let repeated = self.said.iter().any(same);
        self.said.push_back((time, author.into(), text.into()));
        repeated
    }

    /// `alert`, about a message, without what another alert about it did.
    fn once(&mut self, time: i64, said: &str, mut alert: Alert) -> Option<Alert> {
        // Intel is put together from its words again.
        let said: String = said.chars().filter(|c| c.is_alphanumeric()).collect();
        let old = |(at, ..): &mut (i64, String, Alert)| time - *at > FRESH;
        while self.told.pop_front_if(old).is_some() {}
        // Intel and chat are read apart: with this computer's clock behind,
        // each has the time when it read it.
        let same = |(at, text, told): &&(i64, String, Alert)| {
            let apart = (time - at).abs();
            let other = told.note.origin != alert.note.origin;
            *text == said && (apart == 0 || (other && apart <= SAME_REPORT))
        };
        for (_, _, told) in self.told.iter().filter(same) {
            alert.repeats = true;
            // Either kind of notification says it.
            if told.popup || told.desktop {
                (alert.popup, alert.desktop) = (false, false);
            }
            if told.sound.is_some() {
                alert.sound = None;
            }
        }
        self.told.push_back((time, said, alert.clone()));
        alert.does_something().then_some(alert)
    }

    /// Whether we, or friends, made it.
    fn is_ours(&self, kill: &Kill) -> bool {
        kill.attackers.iter().any(|p| {
            self.mine.contains(&p.name)
                || (p.who())
                    .is_some_and(|p| self.who.of_one(&p).is_some_and(|s| s.flag.is_friend()))
        })
    }

    /// What was `heard` of others than my characters.
    fn whom(&self, heard: &Heard) -> Vec<Found> {
        let mut found = heard.sense.found.clone();
        if heard.sense.clears() {
            found.retain(|f| !f.clearable());
        }
        found.retain(|f| !matches!(f, Found::Pilot { name, .. } if self.mine.contains(name)));
        found
    }

    /// What was said before Dopamisk started sets nothing off any more, but
    /// is what the rules ask for all the same.
    fn fit_before_the_start(&mut self, heard: &Heard) {
        let report = &heard.report;
        if report.time < self.started && report.author != EVE_SYSTEM {
            self.fits = self.fitting(&self.whom(heard), &places(heard), false);
        }
    }

    /// The sentences of the rules that ask for this.
    fn fitting(&self, found: &[Found], systems: &[usize], is_kill: bool) -> Vec<String> {
        let asks = |rule: &&Rule| match &rule.when {
            When::Intel(intel) => self.asks(intel, found, systems, is_kill).is_some(),
            _ => false,
        };
        let fits = self.rules.iter().filter(asks);
        let mut fits: Vec<String> = fits.map(|rule| rule.when.sentence()).collect();
        // Rules that differ in what they do say the same.
        fits.dedup();
        fits
    }

    /// What of `found` in `systems` a rule asks for, for a title, and the
    /// nearest of them: how far from what.
    fn asks(
        &self,
        intel: &Intel,
        found: &[Found],
        systems: &[usize],
        is_kill: bool,
    ) -> Option<(String, usize, u32, From)> {
        if found.is_empty() || (is_kill && !intel.kills) {
            return None;
        }
        let title = self.what(intel, found)?;
        let places = systems.iter().filter_map(|&system| {
            let (jumps, from) = intel.place(system, &self.positions, &self.docked)?;
            Some((system, jumps, from))
        });
        let (system, jumps, from) = places.min_by_key(|p| p.1)?;
        Some((title, system, jumps, from))
    }

    /// Somebody was killed.
    pub fn killed(&mut self, kill: &Kill, now: i64) -> Option<Alert> {
        self.fits.clear();
        if kill.time < self.started && !self.is_ours(kill) {
            self.fits = self.fitting(&seen(kill), &[kill.system], true);
        }
        if !self.is_news(kill.time, now, FRESH_KILL) {
            return None;
        }
        let old = |(at, _): &mut (i64, u64)| now - *at > FRESH_KILL;
        while self.kills.pop_front_if(old).is_some() {}
        if self.kills.contains(&(kill.time, kill.id)) {
            return None;
        }
        self.kills.push_back((kill.time, kill.id));
        if self.is_ours(kill) {
            return None;
        }
        let found = seen(kill);
        let lost = eve_data::types().get(kill.lost).map(|t| t.name.as_str());
        let said = lost_by(lost, kill.victim.as_ref().map(|v| v.name.as_str()));
        let note = Notification {
            kill: Some(kill.id),
            found: vec![Found::Kill {
                id: kill.id,
                lost: kill.lost,
                victim: kill.victim.as_ref().map(|v| (v.id, v.name.clone())),
            }],
            ..Notification::new(kill.time, Origin::Kill, said)
        };
        self.intel(&found, &[kill.system], note, now)
    }

    /// `note` says what's known before it's known where that is.
    fn intel(
        &mut self,
        found: &[Found],
        systems: &[usize],
        mut note: Notification,
        now: i64,
    ) -> Option<Alert> {
        let killed = note.kill.map(|_| note.time);
        if found.is_empty() || systems.is_empty() {
            return None;
        }
        let has_room = self.has_room(now);
        let mut hits: Vec<Hit> = Vec::new();
        for rule in &self.rules {
            let When::Intel(intel) = &rule.when else {
                continue;
            };
            let asks = self.asks(intel, found, systems, killed.is_some());
            let Some((title, system, jumps, from)) = asks else {
                continue;
            };
            self.fits.push(rule.when.sentence());
            let is_over = |time: i64| self.clears.get(&system).is_some_and(|at| time <= *at);
            let resting = killed.is_some_and(is_over)
                || self.rests.iter().any(|r| {
                    let paused = now - r.at < i64::from(rule.repeat_secs);
                    let same_fight = killed
                        .is_some_and(|time| r.system == Some(system) && time - r.at < SAME_FIGHT);
                    r.rule == *rule && (paused || same_fight)
                });
            if !resting {
                hits.push(Hit {
                    rule: rule.clone(),
                    title,
                    system,
                    jumps,
                    from,
                });
            }
        }
        // Rules that differ in what they do say the same.
        self.fits.dedup();
        if !has_room {
            return None;
        }
        // The nearest tells it best.
        hits.sort_by_key(|h| h.jumps);
        for hit in &hits {
            self.rest(Rest {
                rule: hit.rule.clone(),
                character: None,
                event: None,
                at: now,
                system: Some(hit.system),
            });
        }
        let first = hits.first()?;
        let system = &eve_data::universe().systems[first.system];
        note.title = format!("{} in {}", first.title, system.name);
        note.place.clone_from(&first.from.0);
        note.nearest = Some(first.from.1.clone());
        note.system = Some(system.id);
        note.found.extend_from_slice(found);
        let asked = |f: &&Found| hits.iter().any(|h| h.rule.when.names(f));
        note.asked = found.iter().filter(asked).cloned().collect();
        let rules: Vec<&Rule> = hits.iter().map(|h| &h.rule).collect();
        self.told_of(first.system, &rules, note.time);
        self.alert(&rules, &[], note, now)
    }

    /// What was `found` is in `systems`, as said at `time`, if it's more than
    /// friends.
    fn are_hostile(&mut self, found: &[Found], systems: &[usize], time: i64) {
        let found = self.who.without_friends(found, |_| false);
        let is_hostile = |f: &Found| f.clearable() && !matches!(f, Found::Gate { .. });
        if !found.iter().any(is_hostile) {
            return;
        }
        let all = &eve_data::universe().systems;
        self.hostile.extend(systems.iter().map(|s| all[*s].id));
        for system in systems {
            if let Some(story) = self.stories.get_mut(system) {
                story.at = story.at.max(time);
            }
        }
    }

    /// `rules` tell of hostiles in `system`: once it's clear, that's news.
    fn told_of(&mut self, system: usize, rules: &[&Rule], at: i64) {
        let rules = rules.iter().filter(|r| r.does_something());
        let rules: Vec<Rule> = rules.map(|r| (*r).clone()).collect();
        if rules.is_empty() {
            return;
        }
        let story = self.stories.entry(system).or_insert(Story {
            at,
            rules: Vec::new(),
        });
        story.at = story.at.max(at);
        for rule in rules {
            if !story.rules.contains(&rule) {
                story.rules.push(rule);
            }
        }
    }

    /// `system` is clear, as `note` says: the good end of what an alert told
    /// of it. `asks`: the rules that ask for that alone.
    fn over(&mut self, system: usize, mut note: Notification, asks: Vec<Rule>) {
        self.stories
            .retain(|_, story| note.time - story.at <= FORGOTTEN);
        // Something was told since.
        if self.stories.get(&system).is_some_and(|s| s.at > note.time) {
            return;
        }
        self.clears.retain(|_, at| note.time - *at <= FRESH_KILL);
        let at = self.clears.entry(system).or_insert(note.time);
        *at = note.time.max(*at);
        let story = self.stories.remove(&system);
        if story.is_none() && asks.is_empty() {
            return;
        }
        let told = story.into_iter().flat_map(|s| s.rules);
        let told: Vec<Rule> = told.collect();
        // It's told: whoever comes there next is news again. But once per
        // pause: no two people in a channel make an alert of each message.
        self.ended
            .retain(|(rule, _, at)| note.time - at < i64::from(rule.repeat_secs));
        let ended: Vec<Rule> = (told.iter())
            .filter(|rule| !(self.ended.iter()).any(|(r, s, _)| (r, *s) == (*rule, system)))
            .cloned()
            .collect();
        self.rests
            .retain(|r| r.system != Some(system) || !ended.contains(&r.rule));
        let ended = ended.into_iter().map(|rule| (rule, system, note.time));
        self.ended.extend(ended);
        let mut rules: Vec<Rule> = told.into_iter().filter(|r| r.when.wants_clear()).collect();
        rules.extend(asks);
        let there = &eve_data::universe().systems[system];
        // Where they are now: nobody may be near any more.
        let near = rules.iter().filter_map(|r| match &r.when {
            When::Intel(intel) => intel.place(system, &self.positions, &self.docked),
            When::Watchers(w) => w.as_intel().place(system, &self.positions, &self.docked),
            _ => None,
        });
        if let Some((_, (place, nearest))) = near.min_by_key(|(jumps, _)| *jumps) {
            (note.place, note.nearest) = (place, Some(nearest));
        }
        note.title = format!("{} is clear again", there.name);
        note.system = Some(there.id);
        note.good = true;
        note.because = rules.iter().map(|r| r.when.sentence()).collect();
        note.because.dedup();
        let good = &self.good_news;
        let alert = Alert {
            note: note.tidied(),
            repeats: false,
            popup: good.show && rules.iter().any(|r| r.popup),
            desktop: good.show && rules.iter().any(|r| r.desktop),
            // Nothing that has to stay until it's seen.
            urgency: urgency(&rules.iter().collect::<Vec<_>>()).min(Urgency::Normal),
            sound: good.cue().filter(|_| rules.iter().any(Rule::has_sound)),
        };
        self.cleared.push(Cleared {
            system: there.id,
            alert: alert.does_something().then_some(alert),
        });
    }

    /// Whether nobody's left where hostiles were, for the rules that told of
    /// them.
    fn is_clear(&self, system: usize, before: &[Found], there: &[Found]) -> bool {
        let told = self.stories.get(&system).map_or(&[][..], |s| &s.rules);
        let named = |f: &Found| told.iter().any(|r| r.when.names(f));
        let count = |found| hostiles(&self.who.without_friends(found, named));
        count(before) > 0 && count(there) == 0
    }

    /// What an intel watcher called `watcher` saw.
    pub fn watched(&mut self, watcher: &str, watch: &Watch, now: i64) -> Option<Alert> {
        self.fits.clear();
        let (systems, time) = match watch {
            Watch::Local { system, read, .. } => (vec![*system], *read),
            Watch::Blind { systems, since } => (systems.clone(), *since),
        };
        if matches!(watch, Watch::Local { .. }) && !self.is_news(time, now, FRESH) {
            return None;
        }
        let has_room = self.has_room(now);
        type Event = Option<(String, u64)>;
        let mut hits: Vec<(Hit, Saw, Event)> = Vec::new();
        // Those that ask for a clear system alone.
        let mut asks = Vec::new();
        for rule in &self.rules {
            let When::Watchers(watchers) = &rule.when else {
                continue;
            };
            if !watchers.watches(watcher) {
                continue;
            }
            let intel = watchers.as_intel();
            let Some(saw) = self.sees(watchers, &intel, watch) else {
                continue;
            };
            let places: Vec<_> = (systems.iter())
                .filter_map(|&system| {
                    let (jumps, from) = intel.place(system, &self.positions, &self.docked)?;
                    Some((system, jumps, from))
                })
                .collect();
            let more = places.len().saturating_sub(1);
            let Some((system, jumps, from)) = places.into_iter().min_by_key(|p| p.1) else {
                continue;
            };
            self.fits.push(rule.when.sentence());
            // Each thing it sees in each system rests on its own: a system
            // clear again isn't why hostiles there are left out.
            let event = Some((format!("{:?}", saw.sees), system as u64));
            let resting = (self.rests.iter()).any(|r| {
                r.rule == *rule && r.event == event && now - r.at < i64::from(rule.repeat_secs)
            });
            if saw.sees == Sees::Clear {
                if !resting && !rule.when.asks_for_hostiles() {
                    asks.push((system, rule.clone(), event));
                }
            } else if !resting {
                let title = saw.title(watcher, &eve_data::universe().systems[system].name, more);
                let rule = rule.clone();
                hits.push((
                    Hit {
                        rule,
                        title,
                        system,
                        jumps,
                        from,
                    },
                    saw,
                    event,
                ));
            }
        }
        self.fits.dedup();
        for (system, rule, event) in &asks {
            self.rest(Rest {
                rule: rule.clone(),
                character: None,
                event: event.clone(),
                at: now,
                system: Some(*system),
            });
        }
        if let Watch::Local {
            system,
            before,
            there,
            ..
        } = watch
        {
            self.are_hostile(there, &[*system], time);
            if !asks.is_empty() || self.is_clear(*system, before, there) {
                let note = Notification {
                    channel: Some(watcher.to_string()),
                    ..Notification::new(time, Origin::Website, "No hostiles in Local")
                };
                let asks = asks.into_iter().map(|(_, rule, _)| rule).collect();
                self.over(*system, note, asks);
            }
        }
        if !has_room {
            return None;
        }
        hits.sort_by_key(|(h, _, _)| h.jumps);
        for (hit, _, event) in &hits {
            self.rest(Rest {
                rule: hit.rule.clone(),
                character: None,
                event: event.clone(),
                at: now,
                system: Some(hit.system),
            });
        }
        let (
            first,
            Saw {
                found, news, count, ..
            },
            _,
        ) = hits.first()?;
        let minutes = crate::intel::website::BLIND / 60;
        let text = match (watch, count.said()) {
            (Watch::Blind { systems, .. }, _) if systems.len() > 1 => {
                format!("None read for {minutes} minutes: who's there is unknown.")
            }
            (Watch::Blind { .. }, _) => {
                format!("Not read for {minutes} minutes: who's there is unknown.")
            }
            (Watch::Local { .. }, there) => {
                let there = there.unwrap_or_else(|| "Hostiles".into());
                format!("{there} in Local")
            }
        };
        let system = &eve_data::universe().systems[first.system];
        let mut note = Notification {
            channel: Some(watcher.to_string()),
            title: first.title.clone(),
            place: first.from.0.clone(),
            nearest: Some(first.from.1.clone()),
            system: Some(system.id),
            found: found.clone(),
            ..Notification::new(time, Origin::Website, text)
        };
        let asked =
            |f: &&Found| news.contains(f) || hits.iter().any(|(h, _, _)| h.rule.when.names(f));
        note.asked = found.iter().filter(asked).cloned().collect();
        let joined: Vec<&str> = (news.iter())
            .filter_map(|f| match f {
                Found::Pilot { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        if !joined.is_empty() {
            note.facts.push(("Joined", joined.join(", ")));
        }
        let rules: Vec<&Rule> = hits.iter().map(|(h, _, _)| &h.rule).collect();
        if matches!(watch, Watch::Local { .. }) {
            self.told_of(first.system, &rules, time);
        }
        self.alert(&rules, &[], note, now)
    }

    /// What of `watch` a rule about intel watchers is for, if anything.
    fn sees(&self, rule: &Watchers, intel: &Intel, watch: &Watch) -> Option<Saw> {
        let of = |s: Sees| rule.of.contains(&s);
        let (before, there, came, said) = match watch {
            Watch::Blind { .. } => {
                return of(Sees::Blind).then(|| Saw {
                    sees: Sees::Blind,
                    what: String::new(),
                    found: Vec::new(),
                    news: Vec::new(),
                    count: Count::default(),
                });
            }
            Watch::Local {
                before,
                there,
                came,
                said,
                ..
            } => (before, there, came, said),
        };
        // Friends don't count, nor are they counted: a system with only
        // friends in it is clear.
        let named = |f: &Found| intel.names(f);
        let was = hostiles(&self.who.without_friends(before, named));
        let there = self.who.without_friends(there, named);
        let came = self.who.without_friends(came, named);
        let now = hostiles(&there);
        // Reds and neutrals, by EVE's flags or as the website said.
        let sides = judged(&there, said, &self.who);
        let count = Count::of(&there, &sides);
        let saw = |sees: Sees, what: Option<String>| {
            what.map(|what| Saw {
                sees,
                what,
                found: there.clone(),
                news: match sees {
                    Sees::Joins => came.clone(),
                    _ => Vec::new(),
                },
                count,
            })
        };
        let who = |found: &[Found]| intel.what_of(found, &sides);
        let change = local_change(was, now, hostiles(&came));
        Sees::ALL
            .into_iter()
            .filter(|s| of(*s))
            .find_map(|s| match s {
                Sees::Hostiles if change == Some(s) => saw(s, who(&there)),
                Sees::Joins if change == Some(s) => {
                    // By name, when it's one.
                    let what = match &came[..] {
                        [Found::Pilot { name, .. }] => who(&came).map(|_| name.clone()),
                        _ => who(&came),
                    };
                    saw(s, what.map(|what| format!("{what} joined Local")))
                }
                Sees::AtLeast if was < rule.hostiles && now >= rule.hostiles => {
                    let what = match count.is_told() {
                        true => count.said(),
                        false => Some(format!("{now} hostiles")),
                    };
                    saw(s, who(&there).and(what))
                }
                Sees::Clear if change == Some(s) => saw(s, Some(String::new())),
                _ => None,
            })
    }

    /// Something was said in any channel.
    pub fn said(&mut self, message: &Message, now: i64) -> Option<Alert> {
        self.asked = None;
        if !self.is_news(message.time, now, FRESH) {
            return None;
        }
        let mine = self.mine.contains(&message.author);
        let rules: Vec<Rule> = (self.rules.iter())
            .filter(|r| matches!(&r.when, When::Chat(chat) if chat.matches(message, mine)))
            .cloned()
            .collect();
        let note = Notification {
            title: format!("{} in {}", message.author, message.channel),
            author: Some(message.author.clone()),
            channel: Some(message.channel.clone()),
            ..Notification::new(message.time, Origin::Chat, message.text.clone())
        };
        let alert = self.unless_resting(rules, None, &[], note, now)?;
        let said = format!("{}: {}", message.author, message.text);
        self.once(message.time, &said, alert)
    }

    /// Something happened to one of my characters.
    pub fn happened(&mut self, happened: &Happened, now: i64) -> Option<Alert> {
        (self.asked, self.of_tackle, self.of_asteroid) = (None, None, None);
        if !self.is_news(happened.time, now, FRESH) {
            return None;
        }
        self.fight(happened, now);
        if let Event::AsteroidDepleted(_) = &happened.event {
            let (id, is_new) = self.asteroid(happened.time, now);
            self.of_asteroid = Some(id);
            if !is_new {
                return None;
            }
        }
        let character = &happened.character;
        let causes = happened.event.causes();
        let mut rules: Vec<Rule> = (self.rules.iter())
            .filter(|r| match &r.when {
                When::Mining(_) => r.when.causes().iter().any(|c| causes.contains(c)),
                when => when.happens().is_some_and(|game| game.matches(happened)),
            })
            .cloned()
            .collect();
        let mut of_tackle = Vec::new();
        if let Event::ScrambledBy(_) = &happened.event {
            let asks = |r: &Rule| {
                let game = r.when.happens();
                game.is_some_and(|game| game.of.contains(&Happening::Scrambled))
            };
            // The first one's sound is played.
            rules.sort_by_key(|r| !asks(r));
            of_tackle.extend(rules.iter().filter(|r| asks(r)).map(|r| r.cue(&causes)));
        }
        let (title, line) = happened.event.words(character);
        let note = Notification {
            title,
            own: Some(Own {
                character: character.clone(),
                danger: happened.event.is_danger(),
            }),
            ..Notification::new(happened.time, Origin::Game, line)
        };
        // What's of another sort is news, also right after this.
        let sort = (happened.event.sort().to_string(), 0);
        let alert = self.unless_resting(rules, Some((character, sort)), &causes, note, now);
        let sound = alert.as_ref().map(|a| a.sound.clone());
        self.of_tackle = sound.filter(|s| of_tackle.contains(s)).flatten();
        alert
    }

    /// The hold of `who` is so full as those of `rules` ask, or the minutes of
    /// all are over. It's told once by who counts, so however much comes at
    /// once it isn't dropped.
    pub fn reminded(
        &mut self,
        rules: &[Rule],
        cause: MiningEvent,
        who: Option<&String>,
        (title, text): (String, String),
        now: i64,
    ) -> Option<Alert> {
        let event = Some(("hold".to_string(), 0));
        let rules: Vec<&Rule> = (rules.iter())
            .filter(|r| self.rules.contains(r) && !self.rests(r, who, &event, now))
            .collect();
        for rule in &rules {
            self.rest(Rest {
                rule: (*rule).clone(),
                character: who.cloned(),
                event: event.clone(),
                at: now,
                system: None,
            });
        }
        if rules.is_empty() {
            return None;
        }
        let tokens = self.tokens;
        let note = Notification {
            title,
            own: who.map(|who| Own {
                character: who.clone(),
                danger: false,
            }),
            ..Notification::new(now, Origin::Game, text)
        };
        let mut alert = self.alert(&rules, &[Cause::Mining(cause)], note, now)?;
        self.tokens = tokens;
        if let Some(sound) = alert.sound.clone() {
            let played = |(at, last): &(i64, Cue)| now - at < HOLDS_GAP && *last == sound;
            match self.reminded.as_ref().is_some_and(played) {
                true => alert.sound = None,
                false => self.reminded = Some((now, sound)),
            }
        }
        Some(alert)
    }

    /// The alert of those of `rules`, which all ask for this, that don't
    /// rest, unless it's too much at once. Mining comes in bursts, and never
    /// takes the room of what's dangerous.
    fn unless_resting(
        &mut self,
        mut rules: Vec<Rule>,
        character: Option<(&String, (String, u64))>,
        causes: &[Cause],
        note: Notification,
        now: i64,
    ) -> Option<Alert> {
        if rules.is_empty() {
            return None;
        }
        let mut asked = note.clone();
        asked.because = rules.iter().map(|r| r.when.sentence()).collect();
        asked.because.dedup();
        self.asked = Some(asked.tidied());
        let only_mining = rules.iter().all(|r| matches!(r.when, When::Mining(_)));
        if !only_mining && !self.has_room(now) {
            return None;
        }
        let tokens = self.tokens;
        let (character, event) = character.unzip();
        rules.retain(|r| !self.rests(r, character, &event, now));
        for rule in &rules {
            self.rest(Rest {
                rule: rule.clone(),
                character: character.cloned(),
                event: event.clone(),
                at: now,
                system: None,
            });
        }
        let alert = self.alert(&rules.iter().collect::<Vec<_>>(), causes, note, now);
        if only_mining {
            self.tokens = tokens;
        }
        alert
    }

    /// A character fights: the rules that wait for the end of it.
    fn fight(&mut self, happened: &Happened, now: i64) {
        let Some(opponent) = happened.event.opponent() else {
            return;
        };
        let character = &happened.character;
        for rule in &self.rules {
            let Some(game) = rule.when.happens() else {
                continue;
            };
            if !game.of.contains(&Happening::CombatOver)
                || !game.chooses(opponent, happened.shows_more)
            {
                continue;
            }
            let same = |f: &&mut Fight| f.rule == *rule && f.character == *character;
            match self.fights.iter_mut().find(same) {
                Some(fight) => {
                    fight.last = now;
                    fight.opponent = opponent.into();
                }
                None => self.fights.push(Fight {
                    rule: rule.clone(),
                    character: character.clone(),
                    last: now,
                    opponent: opponent.into(),
                }),
            }
        }
    }

    /// Whether a fight's end is waited for: then call [`Engine::tick`]
    /// every second or so.
    pub fn is_waiting(&self) -> bool {
        !self.fights.is_empty()
    }

    /// The fights that are over.
    pub fn tick(&mut self, now: i64) -> Vec<Alert> {
        if !self.has_room(now) {
            return Vec::new();
        }
        let over = |f: &mut Fight| match f.rule.when.happens() {
            Some(game) => now - f.last >= i64::from(game.over_secs),
            None => true,
        };
        let over: Vec<Fight> = self.fights.extract_if(.., over).collect();
        let mut alerts = Vec::new();
        for (i, fight) in over.iter().enumerate() {
            let same = |f: &&Fight| f.character == fight.character;
            if over[..i].iter().any(|f| same(&f)) {
                continue;
            }
            let rules: Vec<&Rule> = over.iter().filter(same).map(|f| &f.rule).collect();
            let last = format!("Last with {}", fight.opponent);
            let note = Notification {
                title: format!("{} is out of combat", fight.character),
                own: Some(Own {
                    character: fight.character.clone(),
                    danger: false,
                }),
                good: true,
                ..Notification::new(now, Origin::Game, last)
            };
            let over = [Cause::Game(Happening::CombatOver)];
            alerts.extend(self.alert(&rules, &over, note, now));
        }
        alerts
    }

    fn rests(
        &self,
        rule: &Rule,
        character: Option<&String>,
        event: &Option<(String, u64)>,
        now: i64,
    ) -> bool {
        self.rests.iter().any(|r| {
            r.rule == *rule
                && r.character.as_ref() == character
                && r.event == *event
                && now - r.at < r.lasts()
        })
    }

    /// Only the last of a rule counts, per character and event.
    fn rest(&mut self, rest: Rest) {
        let same = |r: &Rest| {
            (&r.character, &r.event) == (&rest.character, &rest.event) && r.rule == rest.rule
        };
        // Nor does that of an event once it's over: there are ever new ones.
        let over = |r: &Rest| r.event.is_some() && rest.at - r.at >= r.lasts();
        self.rests.retain(|r| !same(r) && !over(r));
        self.rests.push(rest);
    }

    /// Whether another alert wouldn't be too much at once. What doesn't
    /// get one is as if it hadn't happened: the rules don't rest.
    fn has_room(&mut self, now: i64) -> bool {
        let more = (now - self.refilled).max(0) / REFILL;
        if more > 0 {
            self.refilled = now;
            self.tokens = BURST.min(self.tokens + u32::try_from(more).unwrap_or(BURST));
        }
        self.tokens > 0
    }

    /// One alert that does what all of `rules` say, with the first's
    /// sound for any of `causes`, the one that matters most first.
    fn alert(
        &mut self,
        rules: &[&Rule],
        causes: &[Cause],
        mut note: Notification,
        now: i64,
    ) -> Option<Alert> {
        note.because = rules.iter().map(|r| r.when.sentence()).collect();
        // Rules that differ in what they do say the same.
        note.because.dedup();
        let mut alert = Alert {
            note: note.tidied(),
            repeats: false,
            popup: rules.iter().any(|r| r.popup),
            desktop: rules.iter().any(|r| r.desktop),
            urgency: urgency(rules),
            // One at volume 0 doesn't stand in for one that's heard.
            sound: (rules.iter().filter_map(|r| r.cue(causes)))
                .find(|cue| cue.is_heard(self.volume)),
        };
        let played =
            |(at, sound): &(i64, Cue)| now - at < SOUND_GAP && alert.sound.as_ref() == Some(sound);
        if self.sounded.as_ref().is_some_and(played) {
            alert.sound = None;
        }
        if !alert.does_something() {
            return None;
        }
        self.tokens = self.tokens.saturating_sub(1);
        if let Some(sound) = &alert.sound {
            self.sounded = Some((now, sound.clone()));
        }
        Some(alert)
    }
}

/// The most urgent of the desktop notifications they ask for, or else of
/// those it stands in for.
pub fn urgency(rules: &[&Rule]) -> Urgency {
    let most = |of: fn(&Rule) -> bool| {
        let rules = rules.iter().filter(|r| of(r));
        rules.map(|r| r.urgency).max()
    };
    most(|r| r.desktop)
        .or_else(|| most(|r| r.popup))
        .unwrap_or(Urgency::Normal)
}

impl Alert {
    fn does_something(&self) -> bool {
        self.popup || self.desktop || self.sound.is_some()
    }

    /// The rest of it, where the tackled alert does a part of it: there's a
    /// card, or a sound.
    pub fn beside_tackled(mut self, card: bool, sound: bool) -> Option<Alert> {
        self.popup &= !card;
        self.sound.take_if(|_| sound);
        self.does_something().then_some(self)
    }
}

/// Where what was heard is: where they are now, or any system named with it.
fn places(heard: &Heard) -> Vec<usize> {
    match heard.sense.moved_to {
        Some(to) => vec![to],
        None if heard.sense.systems.is_empty() => heard.system.into_iter().collect(),
        None => heard.sense.systems.clone(),
    }
}

/// Who killed, and in what.
fn seen(kill: &Kill) -> Vec<Found> {
    let pilots = kill.attackers.iter().map(|p| Found::Pilot {
        id: p.id,
        name: p.name.clone(),
        ship: p.ship,
    });
    let ships = (kill.ships.iter()).map(|&(ship, count)| Found::Ship { ship, count });
    pilots.chain(ships).collect()
}

/// What a rule about intel watchers is for, and who is there.
struct Saw {
    sees: Sees,
    /// Who, for what's about pilots: "2 hostiles", "Ana Prime joined".
    what: String,
    found: Vec<Found>,
    /// What the card shows first: who joined.
    news: Vec<Found>,
    /// Reds, neutrals and hostiles there.
    count: Count,
}

impl Saw {
    /// "2 hostiles in HED-GP". Blind, with so many `more` systems.
    fn title(&self, watcher: &str, system: &str, more: usize) -> String {
        match self.sees {
            Sees::Blind if more > 0 => {
                format!("{watcher} can't see Local in {system} and {more} more")
            }
            Sees::Blind => format!("{watcher} can't see Local in {system}"),
            _ => format!("{} in {system}", self.what),
        }
    }
}

/// What changed of the hostiles in a system's Local, for alerts and
/// Messages alike: so many `was` there, `now` are, and `came` of them are
/// new, friends taken out first. None if it's none of these.
pub fn local_change(was: u32, now: u32, came: u32) -> Option<Sees> {
    if was == 0 && now > 0 {
        Some(Sees::Hostiles)
    } else if was > 0 && came > 0 {
        Some(Sees::Joins)
    } else if was > 0 && now == 0 {
        Some(Sees::Clear)
    } else {
        None
    }
}

/// How many pilots there are, named or not.
pub fn hostiles(found: &[Found]) -> u32 {
    let one = |f: &Found| match f {
        Found::Pilot { .. } => 1,
        Found::Others(n) => *n,
        _ => 0,
    };
    found.iter().map(one).fold(0, u32::saturating_add)
}

/// A rule set off by intel.
struct Hit {
    rule: Rule,
    title: String,
    system: usize,
    jumps: u32,
    from: From,
}

/// "2 jumps from Ana Prime", and who that is.
type From = (Option<String>, Nearest);

impl When {
    /// Whether it wants to know once a system it told of is clear.
    fn wants_clear(&self) -> bool {
        match self {
            When::Watchers(watchers) => watchers.of.contains(&Sees::Clear),
            _ => true,
        }
    }

    fn asks_for_hostiles(&self) -> bool {
        let hostiles = [Sees::Hostiles, Sees::Joins, Sees::AtLeast];
        matches!(self, When::Watchers(w) if hostiles.iter().any(|s| w.of.contains(s)))
    }

    /// Whether it asks for `found` by name or by its class.
    fn names(&self, found: &Found) -> bool {
        match self {
            When::Intel(intel) => intel.names(found),
            When::Watchers(watchers) => watchers.as_intel().names(found),
            _ => false,
        }
    }
}

impl Intel {
    /// Whether it asks for this in particular, rather than for any pilot
    /// or ship.
    fn names(&self, found: &Found) -> bool {
        let any = |of: Reported| self.of.contains(&of);
        match found {
            Found::Pilot { name, .. } => self.pilots.iter().any(|p| p.eq_ignore_ascii_case(name)),
            Found::Ship { ship, .. } => {
                let group = eve_data::types().group_of(*ship);
                let same = |c: &String| group.is_some_and(|g| c.eq_ignore_ascii_case(&g.name));
                self.ship_classes.iter().any(same)
            }
            Found::Wormhole => any(Reported::Wormhole),
            Found::Ess => any(Reported::Ess),
            Found::Skyhook => any(Reported::Skyhook),
            _ => false,
        }
    }

    /// What of `found` it's about, for a title. None if nothing is.
    fn what(&self, found: &[Found]) -> Option<String> {
        self.what_of(found, &Sides::new())
    }

    /// The same, with reds and neutrals counted apart, if `sides` says
    /// what some pilots are.
    fn what_of(&self, found: &[Found], sides: &Sides) -> Option<String> {
        let named = || found.iter().filter(|f| self.names(f));
        let chosen = named().find_map(|f| match f {
            Found::Pilot { name, .. } => Some(name.clone()),
            _ => None,
        });
        let class = || {
            named().find_map(|f| match f {
                Found::Ship { ship, count } => ships(*ship, *count),
                _ => None,
            })
        };
        let any = |of: Reported| self.of.contains(&of);
        let has = |f: fn(&Found) -> bool| found.iter().any(f);
        let pilots = || {
            let named = found.iter().filter(|f| matches!(f, Found::Pilot { .. }));
            let others: u32 = (found.iter())
                .map(|f| match f {
                    Found::Others(n) => *n,
                    _ => 0,
                })
                .sum();
            let count = u32::try_from(named.count()).unwrap_or(u32::MAX);
            let told = Some(Count::of(found, sides)).filter(Count::is_told);
            match count.saturating_add(others) {
                0 if has(|f| matches!(f, Found::Spike)) => Some("Spike".to_string()),
                0 => None,
                _ if told.is_some() => told?.title(),
                1 => Some("Hostile".into()),
                n => Some(format!("{n} hostiles")),
            }
        };
        let ship = || {
            found.iter().find_map(|f| match f {
                Found::Ship { ship, count } => ships(*ship, *count),
                _ => None,
            })
        };
        let keyword = |of: Reported, f: fn(&Found) -> bool, says: &str| {
            (any(of) && has(f)).then(|| says.to_string())
        };
        chosen
            .or_else(class)
            .or_else(|| {
                keyword(
                    Reported::GateCamp,
                    |f| matches!(f, Found::GateCamp),
                    "Gate camp",
                )
            })
            .or_else(|| any(Reported::Pilots).then(pilots)?)
            .or_else(|| any(Reported::Ships).then(ship)?)
            .or_else(|| {
                keyword(
                    Reported::Bubbles,
                    |f| matches!(f, Found::Bubbles),
                    "Bubbles",
                )
            })
            .or_else(|| {
                keyword(
                    Reported::Wormhole,
                    |f| matches!(f, Found::Wormhole),
                    "Wormhole",
                )
            })
            .or_else(|| keyword(Reported::Ess, |f| matches!(f, Found::Ess), "ESS"))
            .or_else(|| {
                keyword(
                    Reported::Skyhook,
                    |f| matches!(f, Found::Skyhook),
                    "Skyhook",
                )
            })
    }

    /// How far `system` is, if it's near enough, and from where.
    fn place(
        &self,
        system: usize,
        positions: &[(String, usize)],
        docked: &HashSet<String>,
    ) -> Option<(u32, From)> {
        let universe = eve_data::universe();
        match &self.near {
            Near::System(name) => {
                let there = universe.find(name)?;
                let jumps = *within(there, self.to).get(&system)?;
                let name = &universe.systems[there].name;
                let words = (jumps > 0).then(|| from(name, jumps));
                let nearest = Nearest {
                    name: name.clone(),
                    system: there,
                    character: false,
                };
                (jumps >= self.from).then_some((jumps, (words, nearest)))
            }
            _ => (self.near(system, positions))
                .filter(|(_, (name, _))| !(self.undocked && docked.contains(*name)))
                .min()
                .map(|(jumps, (name, at))| {
                    let nearest = Nearest {
                        name: name.clone(),
                        system: at,
                        character: true,
                    };
                    (jumps, (Some(from(name, jumps)), nearest))
                }),
        }
    }

    /// The characters it's about that are near enough to `system`, docked
    /// or not, and how near.
    fn near<'a>(
        &self,
        system: usize,
        positions: &'a [(String, usize)],
    ) -> impl Iterator<Item = (u32, (&'a String, usize))> + use<'a, '_> {
        let (from, to) = (self.from, self.to);
        let chosen = |name: &str| match &self.near {
            Near::AnyCharacter => true,
            Near::Character(chosen) => chosen.eq_ignore_ascii_case(name),
            Near::System(_) => false,
        };
        (positions.iter())
            .filter(move |(name, _)| chosen(name))
            .filter_map(move |(name, at)| Some((*within(*at, to).get(&system)?, (name, *at))))
            .filter(move |(jumps, _)| *jumps >= from)
    }
}

/// The systems at most `to` jumps from `there`, a rule's system or that of a
/// character, and how far each is. As far as from them: gates go both ways.
/// Worked out once, as all that's said at the start asks for the same few.
fn within(there: usize, to: u32) -> Rc<HashMap<usize, u32>> {
    /// More than the rules and characters need, as those move around.
    const MOST: usize = 64;
    type Ranges = HashMap<(usize, u32), Rc<HashMap<usize, u32>>>;
    thread_local! {
        static RANGES: RefCell<Ranges> = RefCell::default();
    }
    RANGES.with_borrow_mut(|ranges| {
        if ranges.len() >= MOST && !ranges.contains_key(&(there, to)) {
            ranges.clear();
        }
        let range = ranges.entry((there, to));
        let range = range.or_insert_with(|| Rc::new(eve_data::universe().jumps([there], to)));
        Rc::clone(range)
    })
}

/// How far it is from a character or system.
fn from(name: &str, jumps: u32) -> String {
    match jumps {
        0 => format!("In {name}'s system"),
        1 => format!("1 jump from {name}"),
        n => format!("{n} jumps from {name}"),
    }
}

/// "3 × Sabre".
fn ships(ship: u32, count: u32) -> Option<String> {
    let name = &eve_data::types().get(ship)?.name;
    Some(match count {
        0 | 1 => name.clone(),
        n => format!("{n} × {name}"),
    })
}

impl Chat {
    fn matches(&self, message: &Message, mine: bool) -> bool {
        let sender = match &self.sender {
            Some(sender) => sender.eq_ignore_ascii_case(&message.author),
            None => !mine && message.author != EVE_SYSTEM,
        };
        let channel = |c: &String| c.eq_ignore_ascii_case(&message.channel);
        sender
            && self.channel.as_ref().is_none_or(channel)
            && (self.text.is_empty() || {
                let said = message.text.to_lowercase();
                self.text.iter().any(|t| said.contains(&t.to_lowercase()))
            })
    }
}

impl Game {
    /// Whether the rule is about a fight with them.
    fn chooses(&self, opponent: &str, shows_more: bool) -> bool {
        let has = |name: &String| opponent.to_lowercase().contains(&name.to_lowercase());
        let is_rat = || self.only_players && Holder::read(opponent, shows_more).is_rat;
        self.name.as_ref().is_none_or(has) && !is_rat()
    }

    fn matches(&self, happened: &Happened) -> bool {
        let chooses = |who: &str| self.chooses(who, happened.shows_more);
        let causes = happened.event.causes();
        let asks = (self.of.iter()).any(|h| causes.contains(&Cause::Game(*h)));
        asks && match &happened.event {
            Event::ScrambledBy(who) | Event::AttackedBy(who) | Event::Attacking(who) => {
                chooses(who)
            }
            Event::DecloakedBy(what) => {
                let what = what.to_lowercase();
                !(self.decloaked_not_by.iter()).any(|w| what.contains(&w.to_lowercase()))
            }
            _ => true,
        }
    }
}

impl Event {
    pub fn opponent(&self) -> Option<&str> {
        match self {
            Event::AttackedBy(who) | Event::Attacking(who) | Event::ScrambledBy(who) => Some(who),
            _ => None,
        }
    }

    /// What it sets off alerts as, what matters most first.
    fn causes(&self) -> Vec<Cause> {
        use Happening::*;
        let of: &[Happening] = match self {
            Event::ScrambledBy(_) => &[Scrambled, Attacked, InCombat],
            Event::AttackedBy(_) => &[Attacked, InCombat],
            Event::Attacking(_) => &[InCombat],
            Event::DecloakedBy(_) => &[Decloaked],
            Event::OutOfCharges(_) => &[OutOfCharges],
            Event::AsteroidDepleted(_) => {
                let mined = Cause::Mining(MiningEvent::AsteroidDepleted);
                return vec![Cause::Game(AsteroidDepleted), mined];
            }
            Event::CrystalDestroyed { .. } => {
                return vec![Cause::Mining(MiningEvent::CrystalDestroyed)];
            }
            Event::InvitedBy(_) => &[Invited],
            Event::JumpedTo(_) => &[],
        };
        of.iter().map(|h| Cause::Game(*h)).collect()
    }

    /// What rests together: a fight is one thing.
    fn sort(&self) -> &'static str {
        match self {
            Event::AttackedBy(_) | Event::Attacking(_) | Event::ScrambledBy(_) => "fight",
            Event::DecloakedBy(_) => "decloaked",
            Event::OutOfCharges(_) => "charges",
            Event::AsteroidDepleted(_) => "asteroid",
            Event::CrystalDestroyed { .. } => "crystal",
            Event::InvitedBy(_) => "invited",
            Event::JumpedTo(_) => "jumped",
        }
    }

    /// They may lose their ship.
    fn is_danger(&self) -> bool {
        use Event::*;
        matches!(self, AttackedBy(_) | ScrambledBy(_) | DecloakedBy(_))
    }

    /// The title and the line under it.
    fn words(&self, character: &str) -> (String, String) {
        match self {
            Event::AttackedBy(who) => (format!("{character} is attacked"), format!("By {who}")),
            Event::Attacking(whom) => (format!("{character} is in combat"), format!("With {whom}")),
            Event::ScrambledBy(who) => (
                format!("{character} is warp scrambled"),
                format!("By {who}"),
            ),
            Event::DecloakedBy(what) => (
                format!("{character} is decloaked"),
                format!("Too near to {what}"),
            ),
            Event::OutOfCharges(module) => (
                format!("{character} is out of charges"),
                format!("{module} needs to be loaded"),
            ),
            Event::AsteroidDepleted(module) => (
                format!("{character} depleted an asteroid"),
                format!("{module} stopped"),
            ),
            Event::CrystalDestroyed { crystal, module } => (
                format!("{character}'s mining crystal is destroyed"),
                format!("{crystal} in {module}"),
            ),
            Event::InvitedBy(who) => (
                format!("{character} is invited to a conversation"),
                format!("By {who}"),
            ),
            Event::JumpedTo(system) => (format!("{character} jumped"), format!("To {system}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rules::BuiltIn;
    use super::*;
    use crate::alerts::rules::Sound;
    use crate::eve_api::{Activity, Affiliation, Pilot};
    use crate::eve_data::{types, universe};
    use crate::intel::kills;
    use crate::intel::read;
    use crate::intel::state::{Report, State};
    use crate::standings::tests::ana_and;

    /// When Dopamisk started.
    const START: i64 = 1000;
    /// Those known by name, their IDs as they come.
    const PILOTS: [&str; 4] = ["Ana", "Bob", "Cyd", "Mia"];

    fn at(system: &str) -> usize {
        universe().find(system).unwrap()
    }

    /// A system `jumps` gates from `from`.
    fn away(from: &str, jumps: u32) -> String {
        let all = universe().jumps([at(from)], jumps);
        let system = all.iter().filter(|(_, &j)| j == jumps).map(|(&i, _)| i);
        universe().systems[system.min().unwrap()].name.clone()
    }

    fn rule(when: When) -> Rule {
        Rule::new(when, BuiltIn::Chime)
    }

    fn near(near: Near, from: u32, to: u32) -> Intel {
        Intel {
            of: vec![Reported::Pilots],
            near,
            from,
            to,
            ..Default::default()
        }
    }

    fn system(name: &str) -> Near {
        Near::System(name.into())
    }

    /// An engine, and the intel channel it hears.
    struct Game {
        engine: Engine,
        state: State,
        reports: Vec<Report>,
    }

    fn game(rules: Vec<Rule>) -> Game {
        let mut engine = Engine::new(START);
        engine.set_rules(&AlertSettings {
            rules,
            ..Default::default()
        });
        engine.mine = ["Mia".to_string(), "Max".to_string()].into();
        Game {
            engine,
            state: State::default(),
            reports: Vec::new(),
        }
    }

    fn intel(intel: Intel) -> Game {
        game(vec![rule(When::Intel(intel))])
    }

    impl Game {
        fn hear(&mut self, time: i64, author: &str, text: &str) -> Heard {
            let names = PILOTS.iter().enumerate().map(|(i, name)| {
                let pilot = Pilot {
                    id: i as u64,
                    name: name.to_string(),
                    activity: Activity::Active,
                };
                (name.to_string(), Some(pilot))
            });
            let tokens = read::read(text, &[], &names.collect());
            let report = Report::new(time, "intel".into(), author.into(), tokens);
            let (sense, system) = self.state.report(&report, &self.reports);
            self.reports.push(report.clone());
            Heard::new(report, sense, system)
        }

        fn say(&mut self, time: i64, author: &str, text: &str) -> Option<Alert> {
            let heard = self.hear(time, author, text);
            self.engine.heard(&heard, time)
        }

        fn title(&mut self, time: i64, author: &str, text: &str) -> Option<String> {
            self.say(time, author, text).map(|a| a.note.title)
        }
    }

    fn message(time: i64, channel: &str, author: &str, text: &str) -> Message {
        Message {
            time,
            channel: channel.into(),
            author: author.into(),
            text: text.into(),
            listener: "Mia".into(),
        }
    }

    #[test]
    fn near_a_system() {
        let mut game = intel(near(system("HED-GP"), 0, 2));
        let alert = game.say(1001, "Scout", "HED-GP  Ana").unwrap();
        assert_eq!(alert.note.title, "Hostile in HED-GP");
        assert_eq!(alert.note.lines(0), ["Scout: HED-GP Ana"]);
        assert_eq!(alert.note.channel.as_deref(), Some("intel"));
        assert_eq!(
            alert.note.because,
            ["When any pilot is reported within 2 jumps of HED-GP"]
        );
        let there = &universe().systems[at("HED-GP")];
        assert_eq!((alert.note.system, alert.note.time), (Some(there.id), 1001));
        assert!(alert.popup && !alert.desktop);
        assert_eq!(alert.sound, Some(BuiltIn::Chime.into()));
        for (from, to, jumps, alerts) in [
            (0, 2, 2, true),
            (0, 2, 3, false),
            (0, 0, 0, true),
            (0, 0, 1, false),
            (2, 3, 1, false),
            (2, 3, 2, true),
            (2, 3, 3, true),
            (2, 3, 4, false),
        ] {
            let mut game = intel(near(system("HED-GP"), from, to));
            let said = format!("{}  Ana", away("HED-GP", jumps));
            let alert = game.say(1001, "Scout", &said);
            assert_eq!(alert.is_some(), alerts, "{from} to {to}, {jumps} away");
        }
    }

    #[test]
    fn near_my_characters() {
        let far = away("HED-GP", 4);
        let place = |game: &mut Game| {
            game.engine.positions = vec![("Mia".into(), at(&far)), ("Max".into(), at("HED-GP"))];
        };
        let mut any = intel(near(Near::AnyCharacter, 0, 5));
        assert_eq!(any.say(1001, "Scout", "HED-GP  Ana"), None, "nobody's in");
        place(&mut any);
        let alert = any.say(1002, "Scout", "HED-GP  Bob").unwrap();
        assert_eq!(alert.note.lines(0)[0], "In Max's system", "the nearest");
        // At least 1 jump: of the other one, then.
        let mut any = intel(near(Near::AnyCharacter, 1, 5));
        place(&mut any);
        let alert = any.say(1001, "Scout", "HED-GP  Ana").unwrap();
        assert_eq!(alert.note.lines(0)[0], "4 jumps from Mia");
        // Whose way it is, for the card.
        let mia = Nearest {
            name: "Mia".into(),
            system: at(&far),
            character: true,
        };
        assert_eq!(alert.note.nearest, Some(mia));

        let mut mia = intel(near(Near::Character("mia".into()), 0, 3));
        place(&mut mia);
        assert_eq!(mia.say(1001, "Scout", "HED-GP  Ana"), None);
        assert!(mia.say(1002, "Scout", &format!("{far}  Ana")).is_some());
        let mut gone = intel(near(Near::Character("Ben".into()), 0, 3));
        place(&mut gone);
        assert_eq!(gone.say(1001, "Scout", "HED-GP  Ana"), None);
    }

    #[test]
    fn only_undocked_characters() {
        let far = away("HED-GP", 4);
        let undocked = |near: Near, to: u32| {
            let mut game = intel(Intel {
                undocked: true,
                ..self::near(near, 0, to)
            });
            game.engine.positions = vec![("Mia".into(), at(&far)), ("Max".into(), at("HED-GP"))];
            game
        };
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        let max = || Near::Character("max".into());
        // Who it depends on.
        let unsure = |game: &mut Game, said: &str| {
            let heard = game.hear(1001, "Scout", said);
            let news = [&heard].into_iter();
            game.engine.unsure(news, [].into_iter(), 1001)
        };
        let mut any = undocked(Near::AnyCharacter, 5);
        assert_eq!(unsure(&mut any, "HED-GP  Ana"), names(&["Mia", "Max"]));
        assert_eq!(unsure(&mut any, "HED-GP  clear"), names(&[]));
        assert_eq!(unsure(&mut any, "Jita  Ana"), names(&[]));
        let mut near_by = undocked(Near::AnyCharacter, 3);
        assert_eq!(unsure(&mut near_by, "HED-GP  Ana"), names(&["Max"]));
        assert_eq!(
            unsure(&mut undocked(max(), 5), "HED-GP  Ana"),
            names(&["Max"])
        );
        let mut place = undocked(system("HED-GP"), 5);
        assert_eq!(unsure(&mut place, "HED-GP  Ana"), names(&[]));
        let dead = kill(7, 1001, &[("Ana", 5)]);
        let by_kill =
            |game: &Game, now| game.engine.unsure([].into_iter(), [&dead].into_iter(), now);
        assert_eq!(by_kill(&near_by, 1001), names(&["Max"]));
        assert_eq!(by_kill(&near_by, 2000), names(&[]), "no news");
        let mut plain = intel(self::near(Near::AnyCharacter, 0, 5));
        plain.engine.positions.clone_from(&any.engine.positions);
        assert_eq!(unsure(&mut plain, "HED-GP  Ana"), names(&[]));

        // Nothing known: as any rule.
        let alert = any.say(1002, "Scout", "HED-GP  Bob").unwrap();
        assert_eq!(alert.note.lines(0)[0], "In Max's system");
        let line = |docked: &[&str], near: Near| {
            let mut game = undocked(near, 5);
            game.engine.docked = names(docked);
            let alert = game.say(1001, "Scout", "HED-GP  Ana");
            alert.map(|a| a.note.lines(0)[0].clone())
        };
        let from_mia = Some("4 jumps from Mia".to_string());
        assert_eq!(line(&["Max"], Near::AnyCharacter), from_mia);
        assert_eq!(line(&["Max", "Mia"], Near::AnyCharacter), None);
        assert_eq!(line(&["Max"], max()), None);
        assert!(line(&["Mia"], max()).is_some());
        assert!(line(&["Max", "Mia"], system("HED-GP")).is_some());
        // Docked is nothing to a rule that doesn't ask.
        plain.engine.docked = names(&["Max", "Mia"]);
        assert!(plain.say(1002, "Scout", "HED-GP  Bob").is_some());
    }

    #[test]
    fn the_nearest_of_several_systems() {
        let next = away("HED-GP", 1);
        let mut game = intel(near(system("HED-GP"), 0, 2));
        let title = game.title(1001, "Scout", &format!("{next}  HED-GP  Ana"));
        assert_eq!(title.unwrap(), "Hostile in HED-GP");
        let mut game = intel(near(system("HED-GP"), 0, 0));
        assert_eq!(game.title(1001, "Scout", "Jita  Ana"), None);
    }

    #[test]
    fn what_is_reported() {
        let of = |of: &[Reported]| Intel {
            of: of.to_vec(),
            ..near(system("HED-GP"), 0, 0)
        };
        let named = Intel {
            pilots: vec!["bob".into()],
            ..of(&[])
        };
        let class = Intel {
            ship_classes: vec!["Interdictor".into()],
            ..of(&[])
        };
        use Reported::*;
        for (intel_rule, said, title) in [
            (
                of(&[Pilots]),
                "HED-GP  Ana  Bob",
                Some("2 hostiles in HED-GP"),
            ),
            (
                of(&[Pilots]),
                "HED-GP  Ana +3",
                Some("4 hostiles in HED-GP"),
            ),
            (of(&[Pilots]), "HED-GP  Mia", None),
            (of(&[Pilots]), "HED-GP  sabre", None),
            (of(&[Ships]), "HED-GP  sabre", Some("Sabre in HED-GP")),
            (of(&[Ships]), "HED-GP  Ana", None),
            (
                of(&[GateCamp]),
                "HED-GP  gate camp",
                Some("Gate camp in HED-GP"),
            ),
            (of(&[Bubbles]), "HED-GP  bubble", Some("Bubbles in HED-GP")),
            (of(&[Ess]), "HED-GP  ess", Some("ESS in HED-GP")),
            (of(&[Skyhook]), "HED-GP  skyhook", Some("Skyhook in HED-GP")),
            (of(&[Wormhole]), "HED-GP  wh", Some("Wormhole in HED-GP")),
            (of(&[Wormhole]), "HED-GP  Ana", None),
            (named.clone(), "HED-GP  Ana  Bob", Some("Bob in HED-GP")),
            (named, "HED-GP  Ana", None),
            (class.clone(), "HED-GP  sabre", Some("Sabre in HED-GP")),
            (class, "HED-GP  loki", None),
        ] {
            let title_is = intel(intel_rule).title(1001, "Scout", said);
            assert_eq!(title_is.as_deref(), title, "{said}");
        }
    }

    #[test]
    fn clear_and_questions_are_no_alarm() {
        for said in ["HED-GP  clear", "HED-GP  clr", "HED-GP  status?", "HED-GP"] {
            let mut game = intel(near(system("HED-GP"), 0, 0));
            assert_eq!(game.title(1001, "Scout", said), None, "{said}");
        }
    }

    #[test]
    fn an_answer_has_its_system() {
        let mut game = intel(near(system("HED-GP"), 0, 0));
        assert_eq!(game.title(1001, "Asker", "HED-GP  status?"), None);
        assert!(game.title(1005, "Scout", "Ana").is_some());
    }

    #[test]
    fn a_repeated_report_alerts_once() {
        let mut game = intel(near(system("HED-GP"), 0, 0));
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        assert_eq!(game.say(1030, "Other", "HED-GP  Bob"), None, "its pause");
        assert!(game.say(1061, "Other", "HED-GP  Ana  Bob").is_some());

        // Without a pause, only the very same message is left out.
        let mut each = rule(When::Intel(near(system("HED-GP"), 0, 0)));
        each.repeat_secs = 0;
        let mut game = self::game(vec![each]);
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        assert_eq!(game.say(1002, "Scout", "HED-GP  Ana"), None);
        assert!(game.say(1005, "Scout", "HED-GP  Bob").is_some());
        assert!(game.say(1040, "Scout", "HED-GP  Ana").is_some());
    }

    #[test]
    fn what_was_said_before_the_start_fits_and_is_quiet() {
        let mut game = intel(near(system("HED-GP"), 0, 2));
        let before = START - 600;
        assert_eq!(game.say(before, "Scout", "HED-GP  Ana"), None);
        let fits = game.engine.take_fits();
        assert_eq!(
            fits,
            ["When any pilot is reported within 2 jumps of HED-GP"]
        );
        assert_eq!(game.say(before, "Scout", "Jita  Ana"), None);
        assert!(game.engine.take_fits().is_empty(), "too far");
        assert_eq!(game.say(before, "Scout", "HED-GP clr"), None);
        assert!(game.engine.take_fits().is_empty(), "nobody's there");
        // Nor does it hold back the next.
        assert!(game.say(START + 1, "Scout", "HED-GP  Bob").is_some());
    }

    #[test]
    fn a_resting_rule_still_fits() {
        let mut game = intel(near(system("HED-GP"), 0, 2));
        let sentence = ["When any pilot is reported within 2 jumps of HED-GP"];
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        assert_eq!(game.engine.take_fits(), sentence);
        assert!(game.engine.take_fits().is_empty());
        // Too soon for another alert, but it's what it asks for.
        assert!(game.say(1005, "Scout", "HED-GP  Bob").is_none());
        assert_eq!(game.engine.take_fits(), sentence);
        // Neither a question nor something far away.
        assert!(game.say(1006, "Scout", "HED-GP status?").is_none());
        assert!(game.engine.take_fits().is_empty());
        let far = format!("{}  Cyd", away("HED-GP", 4));
        assert!(game.say(1007, "Scout", &far).is_none());
        assert!(game.engine.take_fits().is_empty());
    }

    #[test]
    fn what_is_read_again_is_no_news() {
        let mut each = rule(When::Intel(near(system("HED-GP"), 0, 0)));
        each.repeat_secs = 0;
        let mut game = game(vec![each]);
        let heard = game.hear(1001, "Scout", "HED-GP  Ana");
        assert!(game.engine.heard(&heard, 1002).is_some());
        let later = game.hear(1060, "Scout", "HED-GP  Bob");
        assert!(game.engine.heard(&later, 1061).is_some());
        assert_eq!(game.engine.heard(&heard, 1070), None);
        assert_eq!(game.engine.heard(&later, 1070), None);
    }

    #[test]
    fn intel_read_later_than_chat_alerts_once() {
        let chat = When::Chat(Chat {
            text: vec!["ana".into()],
            ..Default::default()
        });
        let rules = vec![rule(When::Intel(near(system("HED-GP"), 0, 0))), rule(chat)];
        let mut game = game(rules);
        let said = message(1001, "intel", "Scout", "HED-GP  Ana");
        assert!(game.engine.said(&said, 1001).is_some());
        // This computer's clock is behind: it's as if it was said when read.
        let heard = game.hear(1003, "Scout", "HED-GP  Ana");
        assert_eq!(game.engine.heard(&heard, 1003), None);
    }

    #[test]
    fn a_scan_read_later_alerts_once() {
        let with_scan = |mut heard: Heard| {
            let sabre = types().ship("Sabre").unwrap().id;
            let ship = Found::Ship {
                ship: sabre,
                count: 3,
            };
            heard.sense.found.push(ship);
            heard
        };
        let rules = || {
            let mut each = rule(When::Intel(Intel {
                of: vec![Reported::Pilots, Reported::Ships],
                ..near(system("HED-GP"), 0, 0)
            }));
            each.repeat_secs = 0;
            vec![each]
        };
        let link = "https://dscan.info/v/0123456789ab";
        let mut game = game(rules());
        let heard = game.hear(1001, "Scout", &format!("HED-GP  {link}"));
        assert_eq!(game.engine.heard(&heard, 1001), None, "not known yet");
        let alert = game.engine.scanned(&with_scan(heard), 1002).unwrap();
        assert_eq!(alert.note.system, Some(universe().systems[at("HED-GP")].id));
        // What it alerted on without the scan.
        let heard = game.hear(1010, "Scout", &format!("HED-GP  Ana  {link}"));
        assert!(game.engine.heard(&heard, 1010).is_some());
        assert_eq!(game.engine.scanned(&with_scan(heard), 1011), None);
        // Said twice before the scan was read.
        let text = "HED-GP  https://dscan.info/v/ab0123456789";
        let (first, again) = (
            game.hear(1050, "Scout", text),
            game.hear(1055, "Scout", text),
        );
        assert_eq!(game.engine.heard(&first, 1050), None);
        assert_eq!(game.engine.heard(&again, 1055), None);
        assert!(game.engine.scanned(&with_scan(first), 1056).is_some());
        assert_eq!(game.engine.scanned(&with_scan(again), 1056), None);
    }

    #[test]
    fn nothing_from_before() {
        let mut game = intel(near(system("HED-GP"), 0, 0));
        assert_eq!(game.say(START - 1, "Scout", "HED-GP  Ana"), None);
        let late = game.hear(1001, "Scout", "HED-GP  Bob");
        assert_eq!(game.engine.heard(&late, 1001 + FRESH + 1), None);
        let chat = When::Chat(Chat {
            channel: Some("Corp".into()),
            ..Default::default()
        });
        let mut game = self::game(vec![rule(chat)]);
        let old = message(START - 1, "Corp", "Ana", "hi");
        assert_eq!(game.engine.said(&old, START), None);
    }

    #[test]
    fn several_rules_make_one_alert() {
        let wide = rule(When::Intel(near(system("HED-GP"), 0, 5)));
        let mut close = rule(When::Intel(near(system("HED-GP"), 0, 1)));
        close.popup = false;
        close.desktop = true;
        close.sound = Some(Sound::BuiltIn(BuiltIn::Alarm));
        let mut game = game(vec![wide, close]);
        let alert = game.say(1001, "Scout", "HED-GP  Ana").unwrap();
        assert!(alert.popup && alert.desktop);
        // Both rest.
        assert_eq!(game.say(1002, "Scout", "HED-GP  Bob"), None);
    }

    #[test]
    fn the_most_urgent_desktop_notification_counts() {
        let of = |popup, desktop, urgency| Rule {
            popup,
            desktop,
            urgency,
            ..rule(When::Game(crate::alerts::rules::Game::default()))
        };
        let shown = of(true, false, Urgency::Critical);
        let low = of(false, true, Urgency::Low);
        let sent = of(true, true, Urgency::Normal);
        assert_eq!(urgency(&[&low, &shown]), Urgency::Low);
        assert_eq!(urgency(&[&low, &sent, &shown]), Urgency::Normal);
        // Where the desktop's stands in for ours.
        assert_eq!(urgency(&[&shown]), Urgency::Critical);
    }

    #[test]
    fn a_changed_rule_starts_over_and_one_off_is_quiet() {
        let mut settings = AlertSettings::default();
        let one = rule(When::Intel(near(system("HED-GP"), 0, 0)));
        settings.rules = vec![one.clone()];
        let mut game = game(settings.rules.clone());
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        settings.volume = 10;
        game.engine.set_rules(&settings);
        assert_eq!(game.say(1005, "Scout", "HED-GP  Bob"), None);
        settings.rules[0].repeat_secs = 30;
        game.engine.set_rules(&settings);
        assert!(game.say(1006, "Scout", "HED-GP  Cyd").is_some());
        settings.rules[0].enabled = false;
        game.engine.set_rules(&settings);
        assert_eq!(game.say(1100, "Scout", "HED-GP  Ana"), None);
    }

    fn kill(id: u64, time: i64, attackers: &[(&str, u64)]) -> Kill {
        let pilot = |&(name, side): &(&str, u64)| kills::Pilot {
            corporation: Some(side + 1000),
            alliance: Some(side),
            ..kills::Pilot::made_up(0, name)
        };
        Kill {
            id,
            time,
            system: at("HED-GP"),
            lost: types().ship("Loki").unwrap().id,
            victim: Some(pilot(&("Cyd", 1))),
            attackers: attackers.iter().map(pilot).collect(),
            ships: vec![(types().ship("Sabre").unwrap().id, 1)],
        }
    }

    #[test]
    fn a_notification_has_what_was_found() {
        let mut game = intel(near(system("HED-GP"), 0, 0));
        // Mia is mine.
        let alert = game
            .say(START + 5, "Scout", "HED-GP Ana Mia drake")
            .unwrap();
        let found = &alert.note.found;
        assert!(matches!(&found[0], Found::Pilot { name, .. } if name == "Ana"));
        assert!(
            matches!(found[1], Found::Ship { count: 1, .. }),
            "{found:?}"
        );
        assert_eq!(found.len(), 2);
        // Any pilot and any ship would do.
        assert_eq!(alert.note.asked, []);
    }

    #[test]
    fn a_notification_has_what_was_asked_for() {
        let mut game = intel(Intel {
            pilots: vec!["ana".into()],
            ship_classes: vec!["Interdictor".into()],
            ..near(system("HED-GP"), 0, 0)
        });
        let alert = game
            .say(START + 5, "Scout", "HED-GP  Ana  drake  sabre")
            .unwrap();
        let sabre = types().ship("Sabre").unwrap().id;
        let asked = &alert.note.asked;
        assert!(
            matches!(&asked[..], [Found::Pilot { name, .. }, Found::Ship { ship, .. }]
                if name == "Ana" && *ship == sabre),
            "{asked:?}"
        );
    }

    /// Ana and Bob are friends.
    fn with_friends(mut game: Game) -> Game {
        let mut who = ana_and();
        let ours = who.mine()[0];
        let friends = [0, 1].map(|pilot| Affiliation { pilot, ..ours });
        who.learn(friends, 0);
        game.engine.who = Rc::new(who);
        game
    }

    #[test]
    fn friends_set_nothing_off() {
        let any = || with_friends(intel(near(system("HED-GP"), 0, 0)));
        assert_eq!(any().say(1001, "Scout", "HED-GP  Ana  Bob"), None);
        // Whoever isn't a friend does, alone.
        let title = any().title(1001, "Scout", "HED-GP  Ana  Cyd");
        assert_eq!(title.as_deref(), Some("Hostile in HED-GP"));
        // So does whoever wasn't named.
        assert!(any().say(1001, "Scout", "HED-GP  Ana +3").is_some());
        // The card says who's there all the same.
        let alert = any().say(1001, "Scout", "HED-GP  Ana  Cyd").unwrap();
        assert_eq!(alert.note.found.len(), 2);
        let named = Intel {
            pilots: vec!["Ana".into()],
            ..near(system("HED-GP"), 0, 0)
        };
        let title = with_friends(intel(named)).title(1001, "Scout", "HED-GP  Ana  Bob");
        assert_eq!(title.as_deref(), Some("Ana in HED-GP"));
    }

    #[test]
    fn a_friends_ship_sets_nothing_off() {
        let sabres = || {
            with_friends(intel(Intel {
                of: Vec::new(),
                ship_classes: vec!["Interdictor".into()],
                ..near(system("HED-GP"), 0, 0)
            }))
        };
        assert_eq!(sabres().say(1001, "Scout", "HED-GP  Ana  Sabre"), None);
        // Nobody said whose the other one is.
        let title = sabres().title(1001, "Scout", "HED-GP  Sabre");
        assert_eq!(title.as_deref(), Some("Sabre in HED-GP"));
    }

    #[test]
    fn a_kill_is_intel() {
        let new = || intel(near(system("HED-GP"), 0, 0));
        let mut game = new();
        let dead = kill(7, 1001, &[("Ana", 5), ("Bob", 5)]);
        let alert = game.engine.killed(&dead, 1100).unwrap();
        assert_eq!(alert.note.title, "2 hostiles in HED-GP");
        assert_eq!(alert.note.lines(0), ["Loki of Cyd destroyed"]);
        assert_eq!((alert.note.kill, alert.note.time), (Some(7), 1001));
        // Read again, or too late.
        assert_eq!(game.engine.killed(&dead, 1200), None);
        assert_eq!(new().engine.killed(&dead, 1001 + FRESH_KILL + 1), None);
        assert_eq!(
            new().engine.killed(&kill(7, 999, &[("Ana", 5)]), 1001),
            None
        );
        // Reported before it's known: what that alert was about.
        let mut game = new();
        assert!(game.say(1010, "Scout", "HED-GP  Ana").is_some());
        assert_eq!(game.engine.killed(&dead, 1100), None);
        // Ours.
        let mut game = new();
        let who = ana_and();
        let ours = who.mine()[0].alliance.unwrap();
        game.engine.who = Rc::new(who);
        let by_ours = kill(6, 1001, &[("Bob", 5), ("Tess", ours)]);
        assert_eq!(game.engine.killed(&by_ours, 1100), None);
        assert!(game.engine.killed(&dead, 1100).is_some());
        let mine = kill(8, 1001, &[("Mia", 9)]);
        assert_eq!(new().engine.killed(&mine, 1100), None);
        // Not wanted.
        let mut off = near(system("HED-GP"), 0, 0);
        off.kills = false;
        assert_eq!(intel(off).engine.killed(&dead, 1100), None);
        // Rats only.
        let mut rats = kill(9, 1001, &[]);
        rats.ships.clear();
        assert_eq!(new().engine.killed(&rats, 1100), None);
    }

    #[test]
    fn chat() {
        let chat = |channel: Option<&str>, sender: Option<&str>, text: &[&str]| {
            When::Chat(Chat {
                channel: channel.map(str::to_string),
                sender: sender.map(str::to_string),
                text: text.iter().map(|t| t.to_string()).collect(),
            })
        };
        let ping = message(1001, "Corp", "Ana", "Form UP <b>now</b>");
        for (when, alerts) in [
            (chat(Some("corp"), None, &[]), true),
            (chat(Some("Local"), None, &[]), false),
            (chat(None, Some("ana"), &[]), true),
            (chat(None, Some("Bob"), &[]), false),
            (chat(None, None, &["dock", "form up"]), true),
            (chat(None, None, &["dock"]), false),
            (chat(Some("Corp"), Some("Ana"), &["dock"]), false),
        ] {
            let mut game = game(vec![rule(when.clone())]);
            let alert = game.engine.said(&ping, 1001);
            assert_eq!(alert.is_some(), alerts, "{when:?}");
            if let Some(alert) = alert {
                assert_eq!(alert.note.title, "Ana in Corp");
                assert_eq!(alert.note.lines(0), ["Form UP <b>now</b>"]);
            }
        }
        // What I say, and what the game does, only when chosen.
        for author in ["Mia", EVE_SYSTEM] {
            let said = message(1001, "Corp", author, "hi");
            let mut any = game(vec![rule(chat(Some("Corp"), None, &[]))]);
            assert_eq!(any.engine.said(&said, 1001), None);
            let mut chosen = game(vec![rule(chat(None, Some(author), &[]))]);
            assert!(chosen.engine.said(&said, 1001).is_some());
        }
    }

    #[test]
    fn a_message_heard_as_chat_and_as_intel_is_told_once() {
        let chat = Chat {
            channel: Some("intel".into()),
            ..Default::default()
        };
        let mut reported = rule(When::Intel(near(system("HED-GP"), 0, 0)));
        reported.sound = Some(Sound::BuiltIn(BuiltIn::Alarm));
        let mut quiet = rule(When::Chat(chat));
        quiet.sound = None;
        let mut game = game(vec![reported, quiet]);
        let said = message(1001, "intel", "Scout", "HED-GP  Ana");
        assert!(game.engine.said(&said, 1001).unwrap().popup);
        let alert = game.say(1001, "Scout", "HED-GP  Ana").unwrap();
        assert!(!alert.popup, "it was shown");
        assert!(alert.sound.is_some(), "but not heard");
        assert!(alert.repeats);
    }

    #[test]
    fn in_the_game() {
        let of = |of: &[Happening]| super::Game {
            of: of.to_vec(),
            ..Default::default()
        };
        let rat = || "Dire Guristas Infiltrator".to_string();
        let mut chosen = of(&[Happening::Attacked]);
        chosen.name = Some("dire".into());
        let mut other = chosen.clone();
        other.name = Some("Loki".into());
        let mut cloaked = of(&[Happening::Decloaked]);
        cloaked.decloaked_not_by = vec!["stargate".into()];
        use Happening::*;
        for (rule_is, event, title) in [
            (
                of(&[Attacked]),
                Event::AttackedBy(rat()),
                Some("Mia is attacked"),
            ),
            (of(&[Attacked]), Event::Attacking(rat()), None),
            (
                of(&[InCombat]),
                Event::Attacking(rat()),
                Some("Mia is in combat"),
            ),
            (
                of(&[Attacked]),
                Event::ScrambledBy(rat()),
                Some("Mia is warp scrambled"),
            ),
            (of(&[Scrambled]), Event::AttackedBy(rat()), None),
            (chosen, Event::AttackedBy(rat()), Some("Mia is attacked")),
            (other, Event::AttackedBy(rat()), None),
            (
                cloaked.clone(),
                Event::DecloakedBy("Wreck".into()),
                Some("Mia is decloaked"),
            ),
            (cloaked, Event::DecloakedBy("Stargate (Jita)".into()), None),
            (of(&[CombatOver]), Event::AttackedBy(rat()), None),
            (
                of(&[OutOfCharges]),
                Event::OutOfCharges("Burst".into()),
                Some("Mia is out of charges"),
            ),
            (
                of(&[AsteroidDepleted]),
                Event::AsteroidDepleted("Miner".into()),
                Some("Mia depleted an asteroid"),
            ),
            (
                of(&[Invited]),
                Event::InvitedBy("Ana".into()),
                Some("Mia is invited to a conversation"),
            ),
        ] {
            let mut game = game(vec![rule(When::Game(rule_is))]);
            let happened = happened("Mia", event.clone(), 1001);
            let alert = game.engine.happened(&happened, 1001);
            assert_eq!(alert.map(|a| a.note.title).as_deref(), title, "{event:?}");
        }

        // A hit every few seconds is one alert, but each character's own.
        let mut game = game(vec![rule(When::Game(of(&[Attacked])))]);
        let mut hit = |character: &str, time: i64| {
            let happened = happened(character, Event::AttackedBy(rat()), time);
            game.engine.happened(&happened, time).is_some()
        };
        assert!(hit("Mia", 1001));
        assert!(!hit("Mia", 1010));
        assert!(hit("Max", 1010));
        assert!(hit("Mia", 1061));
    }

    fn happened(character: &str, event: Event, time: i64) -> Happened {
        Happened {
            time,
            character: character.into(),
            event,
            shows_more: true,
        }
    }

    fn mines(of: &[MiningEvent]) -> Rule {
        rule(When::Mining(crate::alerts::rules::Mining {
            of: of.to_vec(),
            ..Default::default()
        }))
    }

    #[test]
    fn each_crystal_is_told_with_one_sound() {
        let mut game = game(vec![mines(&[MiningEvent::CrystalDestroyed])]);
        let mut breaks = |character: &str, event: Event, time: i64| {
            let happened = happened(character, event, time);
            game.engine.happened(&happened, time)
        };
        let crystal = || Event::CrystalDestroyed {
            crystal: "Simple Asteroid Mining Crystal Type A II".into(),
            module: "Modulated Strip Miner II".into(),
        };
        let first = breaks("Mia", crystal(), 1001).unwrap();
        assert_eq!(first.note.title, "Mia's mining crystal is destroyed");
        assert!(first.popup && first.sound.is_some());
        let second = breaks("Max", crystal(), 1002).unwrap();
        assert!(second.popup && second.sound.is_none());
        assert!(breaks("Mia", crystal(), 1010).unwrap().sound.is_some());
        let depleted = Event::AsteroidDepleted("Miner II".into());
        assert!(breaks("Mia", depleted, 1020).is_none(), "not ticked");
    }

    #[test]
    fn a_burst_of_mining_leaves_room_for_the_rest() {
        let mut shot = rule(When::Game(super::Game {
            of: vec![Happening::Attacked],
            ..Default::default()
        }));
        shot.repeat_secs = 0;
        let crystal = || Event::CrystalDestroyed {
            crystal: "Simple Asteroid Mining Crystal Type A II".into(),
            module: "Modulated Strip Miner II".into(),
        };
        let digs = [MiningEvent::AsteroidDepleted, MiningEvent::CrystalDestroyed];
        let mut game = game(vec![mines(&digs), shot]);
        let mut tells = |event: Event| {
            let happened = happened("Mia", event, 1001);
            game.engine.happened(&happened, 1001).is_some()
        };
        for _ in 0..BURST * 2 {
            assert!(tells(crystal()));
        }
        let who = || Event::AttackedBy("Sabre [CORP] [Rook Dane]".into());
        assert!(tells(who()));
        // The others still have their limit, and mining goes on past it.
        let others = (0..BURST * 2).filter(|_| tells(who())).count();
        assert_eq!(others, BURST as usize - 1);
        assert!(tells(Event::AsteroidDepleted("Miner II".into())));
    }

    #[test]
    fn each_thing_that_happens_has_its_sound() {
        use Happening::*;
        let of = [Attacked, InCombat, OutOfCharges];
        let mut fight = rule(When::Game(super::Game {
            of: of.to_vec(),
            ..Default::default()
        }));
        let (bell, ping) = (BuiltIn::Bell, BuiltIn::Ping);
        fight.set_cues(&[
            (Cause::Game(Attacked), Some(Sound::BuiltIn(bell)), Some(90)),
            (Cause::Game(InCombat), Some(Sound::BuiltIn(ping)), None),
            (Cause::Game(OutOfCharges), None, None),
        ]);
        let sound = |event: Event| {
            let mut game = game(vec![fight.clone()]);
            let alert = game.engine.happened(&happened("Mia", event, 1001), 1001);
            alert.unwrap().sound.map(|cue| (cue.sound, cue.volume))
        };
        let who = || "Sabre [CORP] [Rook Dane]".to_string();
        let attacked = Some((Sound::BuiltIn(bell), Some(90)));
        assert_eq!(sound(Event::AttackedBy(who())), attacked);
        assert_eq!(sound(Event::ScrambledBy(who())), attacked);
        let shoots = Some((Sound::BuiltIn(ping), None));
        assert_eq!(sound(Event::Attacking(who())), shoots);
        assert_eq!(sound(Event::OutOfCharges("Burst".into())), None);
    }

    #[test]
    fn of_two_rules_the_one_that_is_heard_sounds() {
        let game = |sound, volume| {
            let mut rule = rule(When::Game(super::Game {
                of: vec![Happening::Attacked],
                ..Default::default()
            }));
            (rule.sound, rule.volume) = (Some(Sound::BuiltIn(sound)), volume);
            rule
        };
        let (bell, alarm) = (game(BuiltIn::Bell, None), game(BuiltIn::Alarm, Some(80)));
        for (shared, sounds) in [(0, BuiltIn::Alarm), (60, BuiltIn::Bell)] {
            let mut engine = Engine::new(START);
            engine.set_rules(&AlertSettings {
                rules: vec![bell.clone(), alarm.clone()],
                volume: shared,
                ..Default::default()
            });
            engine.mine = ["Mia".to_string()].into();
            let shot = Event::AttackedBy("Sabre [CORP] [Rook Dane]".into());
            let alert = engine.happened(&happened("Mia", shot, 1001), 1001);
            let sound = alert.unwrap().sound.map(|cue| cue.sound);
            assert_eq!(sound, Some(Sound::BuiltIn(sounds)));
        }
    }

    #[test]
    fn an_asteroid_is_one_alert_for_old_and_new_rules() {
        let old = rule(When::Game(super::Game {
            of: vec![Happening::AsteroidDepleted],
            ..Default::default()
        }));
        let mut game = game(vec![old, mines(&[MiningEvent::AsteroidDepleted])]);
        let depleted = Event::AsteroidDepleted("Miner II".into());
        let alert = game.engine.happened(&happened("Mia", depleted, 1001), 1001);
        assert_eq!(alert.unwrap().note.because.len(), 2);
    }

    /// The seconds after the start at which there was an alert, each with
    /// whether it sounds. `lines`: when it's read, the time in it and who.
    fn depletes(rules: Vec<Rule>, lines: &[(i64, i64, &str)]) -> Vec<(i64, bool)> {
        let mut game = game(rules);
        let mut told = Vec::new();
        for (read, time, who) in lines {
            let depleted = Event::AsteroidDepleted("Miner II".into());
            let happened = happened(who, depleted, START + time);
            let alert = game.engine.happened(&happened, START + read);
            assert!(game.engine.take_asteroid().is_some());
            // Nor does the history have it twice.
            assert_eq!(game.engine.take_asked().is_some(), alert.is_some());
            told.extend(alert.map(|a| (*read, a.sound.is_some())));
        }
        told
    }

    #[test]
    fn an_asteroid_is_told_once_however_many_mine_it() {
        let new = || mines(&[MiningEvent::AsteroidDepleted]);
        let old = || {
            rule(When::Game(super::Game {
                of: vec![Happening::AsteroidDepleted],
                ..Default::default()
            }))
        };
        for rules in [vec![new()], vec![old()], vec![old(), new()]] {
            let at = |lines: &[(i64, &'static str)]| {
                let lines: Vec<_> = lines.iter().map(|&(t, who)| (t, t, who)).collect();
                depletes(rules.clone(), &lines)
            };
            // Two characters with two modules each, and the same module twice.
            let group = [(1, "Mia"), (9, "Max"), (20, "Mia"), (45, "Max")];
            assert_eq!(at(&group), [(1, true)]);
            assert_eq!(at(&[(1, "Mia"), (1, "Mia")]), [(1, true)]);
            // Each within 30 s of the one before.
            assert_eq!(at(&[(1, "Mia"), (31, "Max"), (61, "Mia")]), [(1, true)]);
            // Two asteroids.
            assert_eq!(at(&[(1, "Mia"), (61, "Mia")]), [(1, true), (61, true)]);
            assert_eq!(at(&[(1, "Mia"), (32, "Max")]), [(1, true), (32, true)]);
        }
    }

    #[test]
    fn asteroids_go_by_the_times_in_the_logs() {
        let told = |lines: &[_]| depletes(vec![mines(&[MiningEvent::AsteroidDepleted])], lines);
        // Read a minute late, and after the next one.
        let late = [
            (1, 1, "Mia"),
            (62, 62, "Mia"),
            (63, 10, "Max"),
            (64, 70, "Max"),
        ];
        assert_eq!(told(&late), [(1, true), (62, true)]);
        // Read together, but a minute apart.
        assert_eq!(told(&[(70, 5, "Mia"), (70, 65, "Mia")]).len(), 2);
    }

    #[test]
    fn no_hold_is_dropped_and_they_share_a_sound() {
        let hold = mines(&[MiningEvent::NearlyFull]);
        let mut game = game(vec![hold.clone()]);
        let mut fills = |who: &str, time: i64| {
            let rules = std::slice::from_ref(&hold);
            let who = who.to_string();
            let says = ("Full".into(), "80%".into());
            game.engine
                .reminded(rules, MiningEvent::NearlyFull, Some(&who), says, time)
        };
        assert!(fills("0", 1001).unwrap().sound.is_some());
        for i in 1..10 {
            let alert = fills(&i.to_string(), 1001 + i).unwrap();
            assert!(alert.popup && alert.sound.is_none());
        }
        assert!(fills("0", 1100).unwrap().sound.is_some());
        // One that was switched off meanwhile.
        game.engine.set_rules(&AlertSettings::default());
        let rules = std::slice::from_ref(&hold);
        let says = ("Time to compress".into(), String::new());
        assert!(game
            .engine
            .reminded(rules, MiningEvent::Every, None, says, 2000)
            .is_none());
    }

    #[test]
    fn an_alert_beside_the_tackled_one_has_no_card_alone() {
        let scrambled = super::Game {
            of: vec![Happening::Scrambled],
            ..Default::default()
        };
        let mut own = rule(When::Game(scrambled));
        own.desktop = true;
        let mut game = game(vec![own]);
        let mut held = |time: i64| {
            let happened = Happened {
                time,
                character: "Mia".into(),
                event: Event::ScrambledBy("Dire Guristas Infiltrator".into()),
                shows_more: true,
            };
            game.engine.happened(&happened, time)
        };
        let alert = held(1001).unwrap();
        assert!(alert.popup);
        let beside = alert.beside_tackled(true, false).unwrap();
        assert!(!beside.popup && beside.desktop && beside.sound.is_some());
        // With its own pause.
        assert_eq!(held(1010), None);
        let mut card_only = held(1100).unwrap();
        (card_only.desktop, card_only.sound) = (false, None);
        assert_eq!(card_only.clone().beside_tackled(true, false), None);
        // Nor a sound of its own, where Tackled plays one.
        let sounds = held(1200).unwrap();
        assert!(sounds.sound.is_some() && sounds.popup);
        let beside = sounds.beside_tackled(false, true).unwrap();
        assert!(beside.sound.is_none() && beside.popup);
    }

    #[test]
    fn only_an_alert_for_just_that_has_the_sound_of_a_tackle() {
        let of = |of: &[Happening], sound: BuiltIn| {
            let mut rule = rule(When::Game(super::Game {
                of: of.to_vec(),
                ..Default::default()
            }));
            rule.sound = Some(Sound::BuiltIn(sound));
            rule
        };
        use Happening::*;
        let (bell, ping) = (BuiltIn::Bell, BuiltIn::Ping);
        let sound = |rules: Vec<Rule>, event: fn(String) -> Event| {
            let mut game = game(rules);
            let event = event("Sabre [CORP] [Rook Dane]".into());
            let happened = Happened {
                time: 1001,
                character: "Mia".into(),
                event,
                shows_more: true,
            };
            game.engine.happened(&happened, 1001);
            game.engine.take_sound_of_tackle()
        };
        let attacked = || of(&[Attacked, InCombat], ping);
        let scrambled = || of(&[Scrambled], bell);
        assert_eq!(sound(vec![attacked()], Event::ScrambledBy), None);
        let both = sound(vec![attacked(), scrambled()], Event::ScrambledBy);
        assert_eq!(both, Some(bell.into()));
        assert_eq!(
            sound(vec![attacked(), scrambled()], Event::AttackedBy),
            None
        );
    }

    #[test]
    fn a_kill_from_before_a_clear_is_part_of_it() {
        let mut game = intel(near(system("HED-GP"), 0, 0));
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        game.say(1100, "Scout", "HED-GP  clear");
        // Killmails come late.
        let old = kill(7, 1090, &[("Ana", 5)]);
        assert_eq!(game.engine.killed(&old, 1110), None);
        let new = kill(8, 1105, &[("Ana", 5)]);
        assert!(game.engine.killed(&new, 1120).is_some());
    }

    #[test]
    fn threats_that_happen_to_a_character() {
        let threat = |only_players| {
            When::Threat(crate::alerts::rules::Threat {
                of: vec![crate::local_scan::Watch::Local],
                happens: super::Game {
                    of: Happening::THREATS.to_vec(),
                    only_players,
                    ..Default::default()
                },
                ..Default::default()
            })
        };
        let rat = "Dire Guristas Infiltrator";
        let mut game = game(vec![rule(threat(true))]);
        let mut came = |event: Event, time: i64| {
            let happened = Happened {
                time,
                character: "Mia".into(),
                event,
                shows_more: true,
            };
            game.engine.happened(&happened, time).map(|a| a.note.title)
        };
        let by = |who: &str| Event::AttackedBy(who.into());
        assert_eq!(came(by(rat), 1001), None);
        let player = "Rook Dane[WOLF](Sabre)";
        assert_eq!(came(by(player), 1002).as_deref(), Some("Mia is attacked"));
        // The same fight.
        assert_eq!(came(Event::Attacking(player.into()), 1003), None);
        // Something else: the pause is that of each sort.
        let decloaked = came(Event::DecloakedBy("Wreck".into()), 1004);
        assert_eq!(decloaked.as_deref(), Some("Mia is decloaked"));
        assert_eq!(came(by(player), 1061), None);
        assert!(came(by(player), 1062).is_some());
    }

    #[test]
    fn what_is_held_back_was_asked_for() {
        let mut game = game(vec![rule(When::Chat(Chat {
            text: vec!["logi".into()],
            ..Default::default()
        }))]);
        let mut say = |time: i64, text: &str| {
            let said = message(time, "Fleet", "Ana", text);
            let alerts = game.engine.said(&said, time).is_some();
            (alerts, game.engine.take_asked().map(|note| note.text))
        };
        assert_eq!(say(1001, "Need logi"), (true, Some("Need logi".into())));
        assert_eq!(say(1005, "More logi"), (false, Some("More logi".into())));
        assert_eq!(say(1006, "Hello"), (false, None));
    }

    #[test]
    fn combat_is_over_once_it_is_quiet() {
        let over = super::Game {
            of: vec![Happening::CombatOver],
            over_secs: 10,
            ..Default::default()
        };
        let mut game = game(vec![rule(When::Game(over))]);
        for time in [1001, 1009] {
            let hit = Happened {
                time,
                character: "Mia".into(),
                event: Event::AttackedBy("Guristas Arrogator".into()),
                shows_more: true,
            };
            assert_eq!(game.engine.happened(&hit, time), None);
        }
        assert!(game.engine.is_waiting());
        assert!(game.engine.tick(1012).is_empty());
        let alerts = game.engine.tick(1019);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].note.title, "Mia is out of combat");
        assert!(alerts[0].note.good);
        assert_eq!(alerts[0].note.lines(0), ["Last with Guristas Arrogator"]);
        assert!(!game.engine.is_waiting());
        assert!(game.engine.tick(1030).is_empty());
    }

    /// An hour of busy channels, read at the start: prints how long it takes.
    #[test]
    #[ignore = "only prints"]
    fn a_busy_hour_before_the_start() {
        let mut rules = Vec::new();
        for (n, name) in ["HED-GP", "Jita", "Amarr", "GE-8JV"].iter().enumerate() {
            rules.push(rule(When::Intel(near(system(name), 0, 5 + n as u32))));
            rules.push(rule(When::Intel(near(Near::AnyCharacter, 0, 5 + n as u32))));
        }
        let mut game = game(rules);
        game.engine.positions = vec![("Mia".into(), at("HED-GP")), ("Max".into(), at("Jita"))];
        let all: Vec<Heard> = (0..2000)
            .map(|n| {
                let system = away("HED-GP", n % 8);
                game.reports.clear();
                game.hear(i64::from(n) / 4, "Scout", &format!("{system}  Ana  Loki"))
            })
            .collect();
        let start = std::time::Instant::now();
        let mut fits = 0;
        for heard in &all {
            game.engine.heard(heard, START);
            fits += game.engine.take_fits().len();
        }
        println!("{} messages, {fits} fit, {:?}", all.len(), start.elapsed());
    }

    #[test]
    fn no_storm_on_a_busy_channel() {
        let mut each = rule(When::Chat(Chat {
            channel: Some("Local".into()),
            ..Default::default()
        }));
        each.repeat_secs = 0;
        let mut game = game(vec![each]);
        let mut say = |i: i64, time: i64| {
            let said = message(time, "Local", "Ana", &format!("{i}"));
            game.engine.said(&said, time)
        };
        let alerts: Vec<Alert> = (0..50).filter_map(|i| say(i, 1001)).collect();
        assert_eq!(alerts.len(), BURST as usize);
        let sounds = alerts.iter().filter(|a| a.sound.is_some()).count();
        assert_eq!(sounds, 1, "the same one at the same time");
        assert_eq!((0..9).filter_map(|i| say(i, 1001 + REFILL)).count(), 1);
        assert!(say(0, 1100).is_some());
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: PILOTS[id as usize].into(),
            ship: None,
        }
    }

    /// Local in `system`: so many were there, `there` now and so many
    /// others, of whom `came` came.
    fn local(system: &str, was: u32, there: &[u64], others: u32, came: &[u64]) -> Watch {
        let mut found: Vec<Found> = there.iter().map(|&id| pilot(id)).collect();
        if others > 0 {
            found.push(Found::Others(others));
        }
        // So many were there before, nobody named.
        let before = match was {
            0 => Vec::new(),
            n => vec![Found::Others(n)],
        };
        Watch::Local {
            system: at(system),
            read: 1001,
            before,
            there: found,
            came: came.iter().map(|&id| pilot(id)).collect(),
            said: Sides::new(),
        }
    }

    fn watchers(of: &[Sees]) -> Watchers {
        Watchers {
            of: of.to_vec(),
            near: system("HED-GP"),
            from: 0,
            to: 2,
            ..Default::default()
        }
    }

    fn watching(rules: Watchers) -> Game {
        game(vec![rule(When::Watchers(rules))])
    }

    fn saw(game: &mut Game, watch: &Watch) -> Option<String> {
        game.engine
            .watched("Tower", watch, 1002)
            .map(|a| a.note.title)
    }

    #[test]
    fn what_a_watcher_sees() {
        let all = || watching(watchers(&Watchers::default().of));
        let seen = |watch: &Watch| saw(&mut all(), watch);
        let alert = all()
            .engine
            .watched("Tower", &local("HED-GP", 0, &[0], 1, &[0]), 1002);
        let alert = alert.unwrap();
        assert_eq!(alert.note.title, "2 hostiles in HED-GP");
        assert_eq!(alert.note.channel.as_deref(), Some("Tower"));
        assert!(matches!(alert.note.origin, Origin::Website));
        assert_eq!(alert.note.found, [pilot(0), Found::Others(1)]);
        let there = &universe().systems[at("HED-GP")];
        assert_eq!((alert.note.system, alert.note.time), (Some(there.id), 1001));
        assert_eq!(
            alert.note.because,
            [
                "When an intel watcher sees hostiles appear, another hostile join or a system \
              clear again within 2 jumps of HED-GP"
            ]
        );
        // One pilot joins, by name, or several.
        let joins = local("HED-GP", 1, &[0, 1], 0, &[1]);
        assert_eq!(seen(&joins).as_deref(), Some("Bob joined Local in HED-GP"));
        let alert = all().engine.watched("Tower", &joins, 1002).unwrap();
        assert_eq!(alert.note.asked, [pilot(1)], "who joined comes first");
        assert!(!alert.note.good);
        let joins = local("HED-GP", 1, &[0, 1, 2], 0, &[1, 2]);
        assert_eq!(
            seen(&joins).as_deref(),
            Some("2 hostiles joined Local in HED-GP")
        );
        let clear = local("HED-GP", 2, &[], 0, &[]);
        assert_eq!(seen(&clear), None, "nothing was told of it");
        // Fewer of them isn't news, nor is blind unless asked.
        assert_eq!(seen(&local("HED-GP", 3, &[0], 1, &[])), None);
        let blind = Watch::Blind {
            systems: vec![at("HED-GP")],
            since: 1001,
        };
        assert_eq!(seen(&blind), None);
        let mut game = watching(watchers(&[Sees::Blind]));
        assert_eq!(
            saw(&mut game, &blind).as_deref(),
            Some("Tower can't see Local in HED-GP")
        );
        // Clear with nobody to clear, or anything nothing in the rule asks.
        let mut game = watching(watchers(&[Sees::Clear]));
        assert_eq!(saw(&mut game, &local("HED-GP", 0, &[0], 0, &[0])), None);
        assert_eq!(saw(&mut game, &blind), None);
    }

    /// Whether a watcher says it's clear, and what's done then.
    fn clears(game: &mut Game, watch: &Watch, now: i64) -> Vec<Option<Alert>> {
        assert_eq!(game.engine.watched("Tower", watch, now), None);
        let cleared = game.engine.take_cleared().into_iter();
        cleared.map(|c| c.alert).collect()
    }

    #[test]
    fn clear_is_good_news() {
        let mut game = watching(watchers(&Watchers::default().of));
        let red = local("HED-GP", 0, &[0], 0, &[0]);
        let clear = local("HED-GP", 1, &[], 0, &[]);
        assert_eq!(clears(&mut game, &clear, 1002), [], "nothing was told");
        assert!(game.engine.watched("Tower", &red, 1002).is_some());
        assert_eq!(game.engine.take_cleared(), []);
        let told = clears(&mut game, &clear, 1003);
        let [Some(alert)] = &told[..] else {
            panic!("{told:?}")
        };
        assert_eq!(alert.note.title, "HED-GP is clear again");
        assert_eq!(alert.note.text, "No hostiles in Local");
        assert!(alert.note.good && alert.note.is_clear());
        assert!(alert.popup && !alert.desktop);
        assert_eq!(alert.sound, Some(BuiltIn::TwoNotes.into()));
        assert_eq!(alert.urgency, Urgency::Normal);
        assert_eq!(clears(&mut game, &clear, 1004), [], "once");
    }

    #[test]
    fn a_channel_says_clear() {
        let mut game = intel(near(system("HED-GP"), 0, 2));
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        // Elsewhere, or only asked.
        let there = away("HED-GP", 1);
        assert_eq!(game.say(1002, "Scout", &format!("{there}  clear")), None);
        assert_eq!(game.say(1003, "Bob", "HED-GP  clear?"), None);
        assert_eq!(game.engine.take_cleared(), []);
        assert_eq!(game.say(1010, "Scout", "HED-GP  clear"), None);
        let cleared = game.engine.take_cleared();
        let [Cleared {
            alert: Some(alert), ..
        }] = &cleared[..]
        else {
            panic!("{cleared:?}")
        };
        let said = alert.note.lines(0).pop();
        assert_eq!(said.as_deref(), Some("Scout: HED-GP clear"));
        assert!(alert.note.is_clear());
        // At most once, until it's told of again.
        assert_eq!(game.say(1050, "Bob", "HED-GP  clear"), None);
        assert_eq!(game.engine.take_cleared(), []);
        assert!(game.say(1100, "Scout", "HED-GP  Cyd").is_some());
        assert_eq!(game.say(1101, "Bob", "HED-GP  clr"), None);
        assert_eq!(game.engine.take_cleared().len(), 1);
    }

    #[test]
    fn a_clear_mutes_nothing_after_it() {
        let hed = universe().systems[at("HED-GP")].id;
        let mut game = intel(near(system("HED-GP"), 0, 2));
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        // The same alert, which rests.
        assert_eq!(game.say(1010, "Bob", "HED-GP  Cyd"), None);
        game.say(1020, "Scout", "HED-GP  clear");
        assert_eq!(game.engine.take_cleared().len(), 1);
        game.engine.take_hostile();
        assert!(game.say(1025, "Bob", "HED-GP  Cyd  nv").is_some());
        assert_eq!(game.engine.take_hostile(), [hed]);
        // One a pause holds back takes the green card away, too.
        assert_eq!(game.say(1030, "Bob", "HED-GP  Ana"), None);
        assert_eq!(game.engine.take_hostile(), [hed]);
        // The same of a watcher.
        let mut game = watching(watchers(&Watchers::default().of));
        let red = local("HED-GP", 0, &[0], 0, &[0]);
        assert!(game.engine.watched("Tower", &red, 1002).is_some());
        let clear = local("HED-GP", 1, &[], 0, &[]);
        assert_eq!(clears(&mut game, &clear, 1003).len(), 1);
        game.engine.take_hostile();
        assert!(game.engine.watched("Tower", &red, 1004).is_some());
        assert_eq!(game.engine.take_hostile(), [hed]);
    }

    #[test]
    fn a_clear_ends_a_pause_once() {
        let mut game = intel(near(system("HED-GP"), 0, 2));
        let pause = i64::from(game.engine.rules[0].repeat_secs);
        assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
        game.say(1010, "Scout", "HED-GP  clear");
        assert!(game.say(1020, "Scout", "HED-GP  Ana  Cyd").is_some());
        // The next ones don't make an alert of each message.
        game.say(1030, "Bob", "HED-GP  clear");
        // Not for want of room.
        game.engine.tokens = BURST;
        assert_eq!(game.say(1040, "Scout", "HED-GP  Cyd"), None);
        let later = 1041 + pause;
        assert!(game.say(later, "Scout", "HED-GP  Cyd").is_some());
        game.say(later + 10, "Scout", "HED-GP  clear");
        assert!(game.say(later + 20, "Scout", "HED-GP  Ana").is_some());
    }

    #[test]
    fn a_clear_long_after_is_no_news() {
        let cleared = |last: i64, clear: i64| {
            let mut game = intel(near(system("HED-GP"), 0, 2));
            assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
            // Held back by its pause, but news all the same.
            assert_eq!(game.say(last, "Scout", "HED-GP  Ana  Cyd"), None);
            game.say(clear, "Scout", "HED-GP  clear");
            game.engine.take_cleared().len()
        };
        assert_eq!(cleared(1050, 1050 + FORGOTTEN), 1);
        assert_eq!(cleared(1050, 1051 + FORGOTTEN), 0);
    }

    #[test]
    fn only_the_one_system_a_clear_is_of() {
        let there = away("HED-GP", 1);
        for says in [
            format!("HED-GP  {there}  clear"),
            "HED-GP  not clear".into(),
            "HED-GP  no longer clear".into(),
            "is HED-GP clear now?".into(),
        ] {
            let mut game = intel(near(system("HED-GP"), 0, 2));
            assert!(game.say(1001, "Scout", "HED-GP  Ana").is_some());
            game.say(1010, "Bob", &says);
            assert_eq!(game.engine.take_cleared(), [], "{says}");
        }
    }

    #[test]
    fn good_news_does_no_more_than_its_alert() {
        let told = |rule: Rule, good_news: GoodNews| {
            let mut game = game(vec![]);
            game.engine.set_rules(&AlertSettings {
                rules: vec![rule],
                good_news,
                ..Default::default()
            });
            game.say(1001, "Scout", "HED-GP  Ana").unwrap();
            game.say(1002, "Scout", "HED-GP  clear");
            let cleared = game.engine.take_cleared();
            assert_eq!(cleared.len(), 1, "a card that's there has to go");
            let alert = cleared.into_iter().next()?.alert?;
            Some((alert.popup, alert.desktop, alert.sound.is_some()))
        };
        let all = rule(When::Intel(near(system("HED-GP"), 0, 2)));
        let on = GoodNews::default;
        assert_eq!(told(all.clone(), on()), Some((true, false, true)));
        let silent = Rule {
            sound: None,
            desktop: true,
            ..all.clone()
        };
        assert_eq!(told(silent, on()), Some((true, true, false)));
        let only_sound = Rule {
            popup: false,
            ..all.clone()
        };
        assert_eq!(told(only_sound, on()), Some((false, false, true)));
        let hidden = GoodNews {
            show: false,
            ..on()
        };
        assert_eq!(
            told(all.clone(), hidden.clone()),
            Some((false, false, true))
        );
        let off = GoodNews {
            sound: None,
            ..hidden
        };
        assert_eq!(told(all, off), None);
    }

    #[test]
    fn an_alert_may_not_want_to_know_its_clear() {
        let red = local("HED-GP", 0, &[0], 0, &[0]);
        let clear = local("HED-GP", 1, &[], 0, &[]);
        let mut game = watching(watchers(&[Sees::Hostiles]));
        assert!(game.engine.watched("Tower", &red, 1002).is_some());
        // Its card goes all the same.
        assert_eq!(clears(&mut game, &clear, 1003), [None]);
        // One that's for that alone is told of any.
        let mut game = watching(watchers(&[Sees::Clear]));
        assert!(matches!(clears(&mut game, &clear, 1003)[..], [Some(_)]));
        assert_eq!(clears(&mut game, &clear, 1004), [], "it rests");
    }

    #[test]
    fn what_was_told_since_isnt_over() {
        let mut game = game(vec![
            rule(When::Watchers(watchers(&Watchers::default().of))),
            rule(When::Intel(near(system("HED-GP"), 0, 2))),
        ]);
        assert!(game.say(1003, "Scout", "HED-GP  Ana").is_some());
        // Read before that.
        let clear = local("HED-GP", 1, &[], 0, &[]);
        assert_eq!(clears(&mut game, &clear, 1004), []);
    }

    #[test]
    fn at_least_so_many() {
        let at_least = |was, others| {
            let rule = Watchers {
                hostiles: 5,
                ..watchers(&[Sees::AtLeast])
            };
            saw(
                &mut watching(rule),
                &local("HED-GP", was, &[0], others, &[]),
            )
        };
        assert_eq!(at_least(2, 3), None);
        assert_eq!(at_least(2, 4).as_deref(), Some("5 hostiles in HED-GP"));
        assert_eq!(at_least(4, 6).as_deref(), Some("7 hostiles in HED-GP"));
        // Not again while there are as many.
        assert_eq!(at_least(5, 6), None);
    }

    #[test]
    fn which_watchers() {
        let red = local("HED-GP", 0, &[0], 0, &[0]);
        let rule = |names: &[&str]| Watchers {
            watchers: names.iter().map(|n| n.to_string()).collect(),
            ..watchers(&[Sees::Hostiles])
        };
        assert!(saw(&mut watching(rule(&[])), &red).is_some());
        assert!(saw(&mut watching(rule(&["tower", "Eye"])), &red).is_some());
        assert!(saw(&mut watching(rule(&["Eye"])), &red).is_none());
    }

    #[test]
    fn where_a_watcher_sees() {
        let red = |system: &str| local(system, 0, &[0], 0, &[0]);
        let mut game = watching(watchers(&[Sees::Hostiles]));
        assert!(saw(&mut game, &red(&away("HED-GP", 3))).is_none());
        assert!(saw(&mut game, &red(&away("HED-GP", 2))).is_some());
        // Near my characters.
        let rule = Watchers {
            near: Near::AnyCharacter,
            ..watchers(&[Sees::Hostiles, Sees::Blind])
        };
        let mut game = watching(rule);
        let far = away("HED-GP", 4);
        game.engine.positions = vec![("Mia".into(), at(&far))];
        assert!(saw(&mut game, &red("HED-GP")).is_none());
        let title = saw(&mut game, &red(&away(&far, 1)));
        assert_eq!(title, Some(format!("Hostile in {}", away(&far, 1))));
        // Of the systems gone blind, the nearest.
        let blind = Watch::Blind {
            systems: vec![at("HED-GP"), at(&away(&far, 2)), at(&far)],
            since: 1001,
        };
        let mut game = watching(Watchers {
            near: Near::AnyCharacter,
            ..watchers(&[Sees::Blind])
        });
        game.engine.positions = vec![("Mia".into(), at(&far))];
        assert_eq!(
            saw(&mut game, &blind),
            Some(format!("Tower can't see Local in {far} and 1 more"))
        );
    }

    #[test]
    fn who_a_watcher_sees() {
        let named = Watchers {
            any_pilot: false,
            pilots: vec!["cyd".into()],
            ..watchers(&[Sees::Hostiles, Sees::Joins, Sees::Clear])
        };
        let mut game = watching(named.clone());
        assert!(saw(&mut game, &local("HED-GP", 0, &[0], 3, &[0])).is_none());
        let joins = local("HED-GP", 1, &[0, 2], 0, &[2]);
        let alert = game.engine.watched("Tower", &joins, 1002).unwrap();
        assert_eq!(alert.note.title, "Cyd joined Local in HED-GP");
        assert_eq!(alert.note.asked, [pilot(2)]);
        // Clear again counts whoever left.
        let clear = local("HED-GP", 1, &[], 0, &[]);
        assert!(matches!(clears(&mut game, &clear, 1003)[..], [Some(_)]));
    }

    #[test]
    fn a_watcher_says_what_they_fly() {
        let classes = Watchers {
            any_pilot: false,
            ship_classes: vec!["Interdictor".into()],
            ..watchers(&[Sees::Hostiles])
        };
        let sabre = types().ship("Sabre").unwrap().id;
        let in_sabre = |watch: Watch| match watch {
            Watch::Local {
                system,
                read,
                before,
                mut there,
                came,
                said,
            } => {
                if let Some(Found::Pilot { ship, .. }) = there.first_mut() {
                    *ship = Some(sabre);
                }
                crate::intel::state::with_ships(&mut there);
                Watch::Local {
                    system,
                    read,
                    before,
                    there,
                    came,
                    said,
                }
            }
            blind => blind,
        };
        let walking = local("HED-GP", 0, &[0], 0, &[0]);
        assert!(saw(&mut watching(classes.clone()), &walking).is_none());
        let flying = in_sabre(walking);
        let title = saw(&mut watching(classes), &flying);
        assert_eq!(title.as_deref(), Some("Sabre in HED-GP"));
    }

    #[test]
    fn friends_never_count_for_watchers() {
        let mut game = with_friends(watching(watchers(&[Sees::Hostiles, Sees::Joins])));
        assert!(saw(&mut game, &local("HED-GP", 0, &[0, 1], 0, &[0, 1])).is_none());
        assert!(saw(&mut game, &local("HED-GP", 2, &[0, 1], 0, &[1])).is_none());
        let joins = local("HED-GP", 2, &[0, 1, 2], 0, &[1, 2]);
        assert_eq!(
            saw(&mut game, &joins).as_deref(),
            Some("Cyd joined Local in HED-GP")
        );
        // A system with only friends in it is clear.
        let watch = |before: &[u64], there: &[u64]| Watch::Local {
            system: at("HED-GP"),
            read: 1001,
            before: before.iter().map(|&id| pilot(id)).collect(),
            there: there.iter().map(|&id| pilot(id)).collect(),
            came: there
                .iter()
                .filter(|id| !before.contains(id))
                .map(|&id| pilot(id))
                .collect(),
            said: Sides::new(),
        };
        let all = || {
            with_friends(watching(watchers(&[
                Sees::Hostiles,
                Sees::Joins,
                Sees::Clear,
            ])))
        };
        let red = saw(&mut all(), &watch(&[0], &[0, 2]));
        assert_eq!(red.as_deref(), Some("Hostile in HED-GP"));
        let mut game = all();
        assert!(saw(&mut game, &watch(&[0], &[0, 2])).is_some());
        let clear = clears(&mut game, &watch(&[0, 2], &[0]), 1003);
        assert!(matches!(clear[..], [Some(_)]));
        assert_eq!(saw(&mut all(), &watch(&[0], &[])), None);
        // Nor are they counted.
        let rule = Watchers {
            hostiles: 3,
            ..watchers(&[Sees::AtLeast])
        };
        let mut game = with_friends(watching(rule));
        assert!(saw(&mut game, &local("HED-GP", 0, &[0, 1, 2], 0, &[])).is_none());
        let three = local("HED-GP", 0, &[0, 1, 2], 2, &[]);
        assert_eq!(
            saw(&mut game, &three).as_deref(),
            Some("3 hostiles in HED-GP")
        );
    }

    #[test]
    fn a_watcher_tells_reds_from_neutrals() {
        use crate::intel::website::Side;
        let said = Sides::from([(0, Side::Red), (1, Side::Neutral)]);
        let told = |watch: Watch| match watch {
            Watch::Local {
                system,
                read,
                before,
                there,
                came,
                ..
            } => Watch::Local {
                system,
                read,
                before,
                there,
                came,
                said: said.clone(),
            },
            blind => blind,
        };
        let three = told(local("HED-GP", 0, &[0, 1, 2], 0, &[0, 1, 2]));
        let mut game = watching(watchers(&[Sees::Hostiles]));
        let alert = game.engine.watched("Tower", &three, 1002).unwrap();
        assert_eq!(alert.note.title, "1 red, 1 neutral, 1 other in HED-GP");
        assert_eq!(alert.note.text, "1 red, 1 neutral, 1 other in Local");
        // Unknown to the website: hostiles, as before.
        let unsaid = local("HED-GP", 0, &[0, 1, 2], 0, &[0, 1, 2]);
        let title = saw(&mut watching(watchers(&[Sees::Hostiles])), &unsaid);
        assert_eq!(title.as_deref(), Some("3 hostiles in HED-GP"));
        // EVE's flags go first: Ana and Bob are friends, whatever it says.
        let mut game = with_friends(watching(watchers(&[Sees::Hostiles])));
        assert_eq!(saw(&mut game, &three).as_deref(), Some("Hostile in HED-GP"));
        let two = told(local("HED-GP", 0, &[0, 1], 0, &[]));
        let rule = Watchers {
            hostiles: 2,
            ..watchers(&[Sees::AtLeast])
        };
        let title = saw(&mut watching(rule), &two);
        assert_eq!(title.as_deref(), Some("1 red, 1 neutral in HED-GP"));
        let joins = told(local("HED-GP", 1, &[0, 1, 3], 0, &[0, 1]));
        let title = saw(&mut watching(watchers(&[Sees::Joins])), &joins);
        assert_eq!(
            title.as_deref(),
            Some("1 red, 1 neutral joined Local in HED-GP")
        );
    }

    #[test]
    fn a_watcher_rule_rests() {
        let mut game = watching(watchers(&[Sees::Hostiles, Sees::Clear]));
        let red = local("HED-GP", 0, &[0], 0, &[0]);
        let clear = local("HED-GP", 1, &[], 0, &[]);
        let elsewhere = local(&away("HED-GP", 1), 0, &[0], 0, &[0]);
        assert!(game.engine.watched("Tower", &red, 1002).is_some());
        // Not the same again for a while, there.
        assert!(game.engine.watched("Tower", &red, 1003).is_none());
        assert!(game.engine.watched("Tower", &elsewhere, 1003).is_some());
        // Clear again, and hostiles at once: nothing hides them.
        assert!(matches!(clears(&mut game, &clear, 1004)[..], [Some(_)]));
        assert!(game.engine.watched("Tower", &red, 1002 + 60).is_some());
        // Nothing read before Dopamisk started, or long ago.
        let mut game = watching(watchers(&[Sees::Hostiles]));
        let old = |at: i64| {
            let mut old = red.clone();
            if let Watch::Local { read, .. } = &mut old {
                *read = at;
            }
            old
        };
        assert!(game
            .engine
            .watched("Tower", &old(START - 1), START + 1)
            .is_none());
        assert!(game
            .engine
            .watched("Tower", &old(1001), 1001 + FRESH + 1)
            .is_none());
    }
}
