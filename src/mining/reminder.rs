//! The reminder that it's time to compress: before a hold is full, or every
//! so many minutes of mining. How full they are is in `crate::mining::holds`,
//! and when the minutes are over here: one timer for all of my characters, as
//! one ship compresses for the fleet.

use serde::{Deserialize, Serialize};

use crate::alerts::rules::{self, BuiltIn, Mining, MiningEvent, Rule, Sound};
use crate::mining::log::{Line, Mined};

/// So long after the last ore they're still mining: a strip miner tells what
/// it got every few minutes.
const MINES: i64 = 300;
/// After such a break the holds are another matter, as for the tally.
const BREAK: i64 = 3600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum When {
    #[default]
    Off,
    NearlyFull,
    Every,
}

/// `[mining.hold_reminder]`, up to 1.x: an alert since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OldReminder {
    when: When,
    percent: u32,
    every: u32,
    sound: Sound,
    volume: u8,
    card: bool,
}

impl Default for OldReminder {
    fn default() -> Self {
        OldReminder {
            when: When::Off,
            percent: 75,
            every: 10,
            sound: Sound::BuiltIn(BuiltIn::Rise),
            volume: 70,
            card: true,
        }
    }
}

impl OldReminder {
    /// The alert that does the same, if it was on, for all of my characters.
    /// `volume`: how loud all alerts are.
    pub fn alert(self, volume: u8) -> Option<Rule> {
        let of = match self.when {
            When::Off => return None,
            When::NearlyFull => MiningEvent::NearlyFull,
            When::Every => MiningEvent::Every,
        };
        let when = rules::When::Mining(Mining {
            of: vec![of],
            percent: self.percent,
            every: self.every,
        });
        Some(Rule {
            popup: self.card,
            sound: Some(self.sound),
            volume: Some(self.volume.min(100)).filter(|own| *own != volume),
            ..Rule::new(when, BuiltIn::Rise)
        })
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
    pub fn earlier(&mut self, lines: &[Mined], every: u32, now: i64) {
        *self = Timer::default();
        for line in lines {
            self.add(line);
        }
        self.count(now);
        self.mined %= i64::from(every) * 60;
    }

    /// Whether `every` so many minutes are over now: once.
    pub fn tick(&mut self, every: u32, now: i64) -> bool {
        self.count(now);
        let reminds = self.has_ore && self.mined >= i64::from(every) * 60;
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
    fn reminds(every: u32, lines: &[(i64, Line)], until: i64) -> Vec<i64> {
        let mut timer = Timer::default();
        let one = |s: i64| {
            for (_, line) in lines.iter().filter(|(at, _)| *at == s) {
                timer.add(&at(s, line.clone()));
            }
            timer.tick(every, START + s).then_some(s)
        };
        (0..=until).filter_map(one).collect()
    }

    fn mines(from: i64, until: i64) -> Vec<(i64, Line)> {
        let every = (from..=until).step_by(150);
        every.map(|s| (s, ore())).collect()
    }

    #[test]
    fn every_ten_minutes_of_mining() {
        assert!(reminds(10, &[], 5_000).is_empty());
        let all = mines(0, 1_800);
        assert_eq!(reminds(10, &all, 1_900), [600, 1_200, 1_800]);
    }

    #[test]
    fn not_again_while_nothing_is_mined() {
        assert_eq!(reminds(1, &[(0, ore())], 5_000), [60]);
        // A pause isn't counted, but what was mined before it is.
        let mut all = mines(0, 300);
        all.extend(mines(1_500, 1_800));
        assert_eq!(reminds(10, &all, 3_000), [600, 2_100]);
        let mut all = mines(0, 150);
        all.extend(mines(1_500, 1_800));
        assert_eq!(reminds(10, &all, 3_000), [1_650]);
        // After an hour it is another matter.
        let mut all = mines(0, 150);
        all.extend(mines(5_000, 5_600));
        assert_eq!(reminds(10, &all, 5_700), [5_600]);
    }

    #[test]
    fn a_compression_starts_it_over() {
        let mut all = mines(0, 1_500);
        all.push((590, compressed()));
        assert_eq!(reminds(10, &all, 1_600), [1_190]);
        // With nothing mined since.
        let mut all = mines(0, 450);
        all.push((590, compressed()));
        assert!(reminds(10, &all, 5_000).is_empty());
    }

    #[test]
    fn goes_on_from_the_logs() {
        let all: Vec<Mined> = mines(0, 900).into_iter().map(|(s, l)| at(s, l)).collect();
        let mut r = Timer::default();
        r.earlier(&all, 10, START + 900);
        assert!(!r.tick(10, START + 901));
        r.add(&at(1_050, ore()));
        assert!(!r.tick(10, START + 1_199));
        assert!(r.tick(10, START + 1_200));
    }

    #[test]
    fn becomes_an_alert() {
        let of = |text: &str| toml::from_str::<OldReminder>(text).unwrap().alert(70);
        assert_eq!(of("percent = 60\ncard = false"), None, "it was off");
        let text = "when = \"nearly-full\"\npercent = 80\nsound = \"bell\"\nvolume = 30\n\
                    left_out = [\"Ana Prime\"]";
        let rule = of(text).unwrap();
        assert_eq!(rule.when.sentence(), "When a hold is 80% full");
        assert_eq!(rule.then(), "Show a notification and play Bell, each time");
        assert_eq!(rule.volume, Some(30));
        let rule = of("when = \"every\"\nevery = 5\ncard = false").unwrap();
        assert_eq!(rule.when.sentence(), "When 5 minutes of mining are over");
        assert_eq!(
            (rule.then().as_str(), rule.volume),
            ("Play Rise, each time", None)
        );
    }
}
