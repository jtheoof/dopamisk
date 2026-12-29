//! The reminder that it's time to compress: before a hold is full, or every
//! so many minutes of mining. How full they are is in `crate::mining::holds`,
//! and when the minutes are over here: one timer for all of my characters, as
//! one ship compresses for the fleet.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::alerts::rules::{BuiltIn, Sound};
use crate::mining::log::{Line, Mined};

/// Every how many minutes it can come, and at how many percent of a hold.
pub const EVERY: RangeInclusive<u32> = 1..=60;
pub const PERCENT: RangeInclusive<u32> = 50..=95;

/// So long after the last ore they're still mining: a strip miner tells what
/// it got every few minutes.
const MINES: i64 = 300;
/// After such a break the holds are another matter, as for the tally.
const BREAK: i64 = 3600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    #[default]
    Off,
    NearlyFull,
    Every,
}

/// `[mining.hold_reminder]` in config.toml.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reminder {
    pub when: When,
    /// How full a hold is then.
    pub percent: u32,
    /// In minutes of mining.
    pub every: u32,
    pub sound: Sound,
    /// In percent.
    pub volume: u8,
    /// A small notification says whose it is.
    pub card: bool,
    /// Whose holds it isn't for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
}

impl Default for Reminder {
    fn default() -> Self {
        Reminder {
            when: When::Off,
            percent: 75,
            every: 10,
            sound: Sound::BuiltIn(BuiltIn::Rise),
            volume: 70,
            card: true,
            left_out: Vec::new(),
        }
    }
}

// The file may say anything.
impl Reminder {
    pub fn is_default(&self) -> bool {
        *self == Reminder::default()
    }

    fn secs(&self) -> i64 {
        i64::from(self.every.clamp(*EVERY.start(), *EVERY.end())) * 60
    }

    /// 0 to 1.
    pub fn share(&self) -> f64 {
        f64::from(self.percent.clamp(*PERCENT.start(), *PERCENT.end())) / 100.
    }

    pub fn is_for(&self, who: &str) -> bool {
        !self.left_out.iter().any(|left| left == who)
    }
}

/// All times are Unix times.
#[derive(Debug, Default)]
pub struct Timer {
    /// How long they mined since the last compression or reminder, up to when
    /// that's counted, and when the last ore came.
    mined: i64,
    counted: i64,
    last: i64,
    /// Ore came since then: there's something to compress.
    has_ore: bool,
}

impl Timer {
    fn count(&mut self, now: i64) {
        // What it's counted from stays until there's ore again.
        let until = now.min(self.last + MINES);
        if self.has_ore && until > self.counted {
            self.mined += until - self.counted;
            self.counted = until;
        }
    }

    fn remind(&mut self, now: i64) {
        (self.mined, self.counted, self.has_ore) = (0, now, false);
    }

    pub fn add(&mut self, mined: &Mined) {
        let time = mined.time;
        match &mined.line {
            Line::Yield { .. } | Line::Crit { .. } | Line::Residue { .. } => {
                if time - self.last > BREAK {
                    *self = Timer::default();
                }
                self.count(time);
                if !self.has_ore {
                    // What it's counted from: a reminder, a compression, or
                    // this one, if that was long ago.
                    if time - self.counted > MINES {
                        self.counted = time;
                    }
                    self.has_ore = true;
                } else if time - self.last > MINES {
                    self.counted = time;
                }
                self.last = self.last.max(time);
            }
            Line::Compressed { .. } => {
                *self = Timer {
                    counted: time,
                    last: self.last,
                    ..Timer::default()
                };
            }
            Line::HoldFull | Line::Unloaded { .. } | Line::Jumped { .. } | Line::Warped => {}
        }
    }

    /// What was mined before Dopamisk started, by time: it goes on from there,
    /// without a reminder for then.
    pub fn earlier(&mut self, lines: &[Mined], settings: &Reminder, now: i64) {
        *self = Timer::default();
        for line in lines {
            self.add(line);
        }
        self.count(now);
        self.mined %= settings.secs();
    }

    /// Whether it's due now: once, for the sound.
    pub fn tick(&mut self, settings: &Reminder, now: i64) -> bool {
        self.count(now);
        let reminds = self.has_ore && self.mined >= settings.secs();
        if reminds {
            self.remind(now);
        }
        reminds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000;

    fn ore() -> Line {
        Line::Yield {
            ore: "Veldspar".into(),
            units: 100,
        }
    }

    fn compressed() -> Line {
        Line::Compressed {
            by: Some("Mia".into()),
            ore: "Veldspar".into(),
            units: 100,
        }
    }

    fn at(secs: i64, line: Line) -> Mined {
        Mined {
            time: START + secs,
            character: "Ana".into(),
            line,
        }
    }

    /// When it reminded, second by second, with `lines` as they came.
    fn reminds(settings: &Reminder, lines: &[(i64, Line)], until: i64) -> Vec<i64> {
        let mut timer = Timer::default();
        let one = |s: i64| {
            for (_, line) in lines.iter().filter(|(at, _)| *at == s) {
                timer.add(&at(s, line.clone()));
            }
            timer.tick(settings, START + s).then_some(s)
        };
        (0..=until).filter_map(one).collect()
    }

    fn mines(from: i64, until: i64) -> Vec<(i64, Line)> {
        let every = (from..=until).step_by(150);
        every.map(|s| (s, ore())).collect()
    }

    #[test]
    fn every_ten_minutes_of_mining() {
        let settings = Reminder::default();
        assert!(settings.when == When::Off && reminds(&settings, &[], 5_000).is_empty());
        let all = mines(0, 1_800);
        assert_eq!(reminds(&settings, &all, 1_900), [600, 1_200, 1_800]);
    }

    #[test]
    fn not_again_while_nothing_is_mined() {
        let settings = Reminder {
            every: 1,
            ..Reminder::default()
        };
        assert_eq!(reminds(&settings, &[(0, ore())], 5_000), [60]);
        // A pause isn't counted, but what was mined before it is.
        let settings = Reminder::default();
        let mut all = mines(0, 300);
        all.extend(mines(1_500, 1_800));
        assert_eq!(reminds(&settings, &all, 3_000), [600, 2_100]);
        let mut all = mines(0, 150);
        all.extend(mines(1_500, 1_800));
        assert_eq!(reminds(&settings, &all, 3_000), [1_650]);
        // After an hour it is another matter.
        let mut all = mines(0, 150);
        all.extend(mines(5_000, 5_600));
        assert_eq!(reminds(&settings, &all, 5_700), [5_600]);
    }

    #[test]
    fn a_compression_starts_it_over() {
        let settings = Reminder::default();
        let mut all = mines(0, 1_500);
        all.push((590, compressed()));
        assert_eq!(reminds(&settings, &all, 1_600), [1_190]);
        // With nothing mined since.
        let mut all = mines(0, 450);
        all.push((590, compressed()));
        assert!(reminds(&settings, &all, 5_000).is_empty());
    }

    #[test]
    fn goes_on_from_the_logs() {
        let settings = Reminder::default();
        let all: Vec<Mined> = mines(0, 900).into_iter().map(|(s, l)| at(s, l)).collect();
        let mut r = Timer::default();
        r.earlier(&all, &settings, START + 900);
        assert!(!r.tick(&settings, START + 901));
        r.add(&at(1_050, ore()));
        assert!(!r.tick(&settings, START + 1_199));
        assert!(r.tick(&settings, START + 1_200));
    }

    #[test]
    fn settings_are_kept() {
        let some: Reminder = toml::from_str("when = \"nearly-full\"\npercent = 10").unwrap();
        assert!(some.when == When::NearlyFull && some.card && !some.is_default());
        assert_eq!(some.share(), 0.5, "the least there is");
        assert!(some.is_for("Ana"));
        let text = toml::to_string(&Reminder::default()).unwrap();
        assert!(text.contains("sound = \"rise\""), "{text}");
        assert!(toml::from_str::<Reminder>(&text).unwrap().is_default());
    }
}
