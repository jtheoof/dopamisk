//! One timer, as EVE tells it, and what its score means.
//!
//! Each command node that a side captures moves the score by 7 percent
//! points. The defender starts with 60%, keeps the hub at 100%, and loses it
//! at 0%.

use crate::clock::{day, LocalTime};
use crate::eve_data::universe::Universe;
use crate::eve_notifications::message::unix_time;
use serde::{Deserialize, Serialize};

/// Where they're asked for.
pub const PATH: &str = "sovereignty/campaigns";

/// By how many percent points a command node moves the score.
const NODE: u32 = 7;
/// One side needs at most so many nodes: it's nearly decided.
const FEW: u32 = 2;

/// What can be told of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimerEvent {
    New,
    /// So many minutes before the fight.
    BeforeStart,
    /// One side needs only a few command nodes.
    NearlyDecided,
    Over,
}

impl TimerEvent {
    pub const ALL: [TimerEvent; 4] = [
        TimerEvent::New,
        TimerEvent::BeforeStart,
        TimerEvent::NearlyDecided,
        TimerEvent::Over,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TimerEvent::New => "New Timer",
            TimerEvent::BeforeStart => "Before the Start",
            TimerEvent::NearlyDecided => "Nearly Decided",
            TimerEvent::Over => "Fight Over",
        }
    }
}

/// What was told of some.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub event: TimerEvent,
    /// As they were then.
    pub timers: Vec<Timer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timer {
    pub id: u64,
    /// By its index in the universe.
    #[serde(with = "crate::eve_data::by_id")]
    pub system: usize,
    /// In Unix time.
    pub start: i64,
    /// The alliance whose hub it is.
    pub defender: Option<u64>,
    /// The defender's, in percent. None: EVE didn't say.
    pub score: Option<u32>,
}

/// How many command nodes each side still needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Needs {
    pub defender: u32,
    pub attackers: u32,
}

/// All that's needed of EVE's answer. The rest may change as it likes.
#[derive(Deserialize)]
struct Campaign {
    campaign_id: u64,
    solar_system_id: u32,
    event_type: String,
    start_time: String,
    #[serde(default)]
    defender_id: Option<u64>,
    #[serde(default)]
    defender_score: Option<f64>,
}

impl Timer {
    /// Those in EVE's answer. One that can't be read is left out, and so is
    /// one that isn't about a Sovereignty Hub: EVE has names for some of
    /// structures that are gone, whose scores mean something else.
    pub fn all(data: &Universe, answer: Vec<serde_json::Value>) -> Vec<Timer> {
        let timer = |value| {
            let campaign: Campaign = serde_json::from_value(value).ok()?;
            if campaign.event_type != "ihub_defense" {
                return None;
            }
            let score = campaign.defender_score;
            let score = score.filter(|s| (0.0..=1.0).contains(s));
            Some(Timer {
                id: campaign.campaign_id,
                system: data.with_id(campaign.solar_system_id)?,
                start: unix_time(&campaign.start_time)?,
                defender: campaign.defender_id,
                score: score.map(|s| (s * 100.0).round() as u32),
            })
        };
        let mut timers: Vec<Timer> = answer.into_iter().filter_map(timer).collect();
        timers.sort_by_key(|t| (t.start, t.id));
        timers.dedup_by_key(|t| t.id);
        timers
    }

    /// The same. None if there's something in the answer and nothing of it
    /// can be read: that doesn't say that the timers are over.
    pub fn read(data: &Universe, answer: Vec<serde_json::Value>) -> Option<Vec<Timer>> {
        let is_empty = answer.is_empty();
        let timers = Timer::all(data, answer);
        (is_empty || !timers.is_empty()).then_some(timers)
    }

    pub fn is_running(&self, now: i64) -> bool {
        self.start <= now
    }

    /// The score of a fight that runs: before, it says nothing.
    pub fn score_at(&self, now: i64) -> Option<u32> {
        self.score.filter(|_| self.is_running(now))
    }

    /// The same, as what each side needs.
    pub fn needs(&self, now: i64) -> Option<Needs> {
        let score = self.score_at(now)?;
        Some(Needs {
            defender: (100 - score).div_ceil(NODE),
            attackers: score.div_ceil(NODE),
        })
    }

    pub fn is_nearly_decided(&self, now: i64) -> bool {
        let needs = self.needs(now);
        needs.is_some_and(|n| n.defender.min(n.attackers) <= FEW)
    }
}

/// How long until something, as on the map: "40m", "5h 10m", "1d 7h". Less
/// than a minute is a minute.
pub fn left(secs: i64) -> String {
    let minutes = (secs.max(1) + 59) / 60;
    let (days, hours, rest) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours, rest) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// "20:10" in EVE's time, with its date if that's another day.
pub fn clock(secs: i64, now: i64) -> String {
    let at = LocalTime::from_secs(secs);
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    match day(secs) == day(now) {
        true => clock,
        false => format!("{} {clock}", day(secs)),
    }
}

pub fn nodes(count: u32) -> String {
    match count {
        1 => "1 command node".into(),
        n => format!("{n} command nodes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data;

    fn at(score: u32) -> Timer {
        Timer {
            id: 1,
            system: 0,
            start: 100,
            defender: None,
            score: Some(score),
        }
    }

    #[test]
    fn what_each_side_needs() {
        let needs = |score| {
            let needs = at(score).needs(100).unwrap();
            (needs.defender, needs.attackers)
        };
        assert_eq!(needs(60), (6, 9));
        assert_eq!(needs(81), (3, 12));
        assert_eq!(needs(18), (12, 3));
        assert_eq!(needs(11), (13, 2));
        assert_eq!(needs(4), (14, 1));
        assert_eq!(needs(100), (0, 15));
        assert!(at(88).is_nearly_decided(100) && at(11).is_nearly_decided(100));
        assert!(!at(81).is_nearly_decided(100) && !at(18).is_nearly_decided(100));
        // It hasn't started, or EVE doesn't say.
        assert_eq!(
            (at(88).needs(99), at(88).is_nearly_decided(99)),
            (None, false)
        );
        let silent = Timer {
            score: None,
            ..at(0)
        };
        assert!(silent.is_running(100) && !silent.is_nearly_decided(100));
    }

    #[test]
    fn reads_what_it_can() {
        let data = eve_data::universe();
        let hed = data.find("HED-GP").unwrap();
        let id = data.systems[hed].id;
        let answer = format!(
            r#"[
            {{"campaign_id":2,"solar_system_id":{id},"event_type":"ihub_defense",
              "start_time":"2027-01-02T20:00:00Z","defender_id":99000001,
              "defender_score":0.6,"attackers_score":0.4,"new_field":{{"a":1}}}},
            {{"campaign_id":1,"solar_system_id":{id},"event_type":"ihub_defense",
              "start_time":"2027-01-01T17:12:00Z"}},
            {{"campaign_id":3,"solar_system_id":{id},"event_type":"station_freeport",
              "start_time":"2027-01-01T17:12:00Z"}},
            {{"campaign_id":4,"solar_system_id":{id},"event_type":"moon_party",
              "start_time":"2027-01-01T17:12:00Z"}},
            {{"campaign_id":5,"solar_system_id":1,"event_type":"ihub_defense",
              "start_time":"2027-01-01T17:12:00Z"}},
            {{"campaign_id":6,"solar_system_id":{id},"event_type":"ihub_defense",
              "start_time":"soon"}},
            {{"campaign_id":7,"event_type":"ihub_defense"}},
            {{"campaign_id":8,"solar_system_id":{id},"event_type":"ihub_defense",
              "start_time":"2027-01-03T00:00:00Z","defender_score":7.5}},
            "what"]"#
        );
        let timers = Timer::all(data, serde_json::from_str(&answer).unwrap());
        let ids: Vec<u64> = timers.iter().map(|t| t.id).collect();
        assert_eq!(ids, [1, 2, 8]);
        assert_eq!((timers[0].defender, timers[0].score), (None, None));
        let second = (timers[1].defender, timers[1].score, timers[1].system);
        assert_eq!(second, (Some(99_000_001), Some(60), hed));
        assert_eq!(timers[2].score, None);
        // Nothing at all isn't the same as nothing that can be read.
        let read = |answer: &str| Timer::read(data, serde_json::from_str(answer).unwrap());
        assert_eq!(read("[]"), Some(Vec::new()));
        assert_eq!(read(r#"[{"id":1},{"id":2}]"#), None);
        assert_eq!(read(&answer), Some(timers));
    }

    #[test]
    fn says_how_long() {
        let says = |minutes: i64| left(minutes * 60);
        assert_eq!(
            (says(40), says(60), says(310)),
            ("40m".into(), "1h".into(), "5h 10m".into())
        );
        assert_eq!((says(1860), says(1440)), ("1d 7h".into(), "1d".into()));
        // So that it's 30m for who's told 20 s late.
        assert_eq!((left(1780), left(0)), ("30m".into(), "1m".into()));
    }
}
