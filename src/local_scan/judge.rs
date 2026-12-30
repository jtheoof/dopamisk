//! Which rules a threat sets off, and what they do about it. It's for the
//! scanner's own thread: the alert waits for nobody, and goes out without
//! a panel, too.

use std::time::{Duration, Instant};

use super::Watch;
use crate::alerts::engine;
use crate::alerts::rules::{AlertSettings, Cause, Cue, Rule};
use crate::notify::Urgency;

/// The same sound isn't played twice within this.
const SOUND_GAP: Duration = Duration::from_secs(2);

/// What to do about a threat: all that the rules it sets off say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Does {
    pub popup: bool,
    /// Look up who they are, for that one.
    pub names: bool,
    pub desktop: bool,
    pub urgency: Urgency,
    pub sound: Option<Cue>,
    /// The rules, a sentence each.
    pub because: Vec<String>,
}

/// The rules such a threat is for, a sentence each, whether they rest or
/// not.
pub fn reasons(settings: &AlertSettings, watch: Watch) -> Vec<String> {
    sentences(settings.threats(watch))
}

fn sentences<'a>(rules: impl Iterator<Item = &'a Rule>) -> Vec<String> {
    let mut because: Vec<String> = rules.map(|r| r.when.sentence()).collect();
    because.dedup();
    because
}

#[derive(Default)]
pub struct Judge {
    /// When a rule last alerted, for each watcher and place.
    rests: Vec<(Rule, Watch, String, Instant)>,
    sounded: Option<(Instant, Cue)>,
}

impl Judge {
    /// A threat was seen by `watch` at these places: one it isn't news for
    /// is enough to tell of it.
    pub fn judge(
        &mut self,
        settings: &AlertSettings,
        watch: Watch,
        places: &[String],
        now: Instant,
    ) -> Option<Does> {
        self.rests.retain(|(rule, _, _, at)| {
            let pause = Duration::from_secs(rule.repeat_secs.into());
            now.duration_since(*at) < pause && settings.rules.contains(rule)
        });
        let rests = |rule: &Rule| {
            let at = |place| {
                let mut rests = self.rests.iter();
                rests.any(|(r, w, at, _)| r == rule && *w == watch && at == place)
            };
            places.iter().all(at)
        };
        let rules: Vec<&Rule> = settings.threats(watch).filter(|r| !rests(r)).collect();
        if rules.is_empty() {
            return None;
        }
        let because = sentences(rules.iter().copied());
        // One at volume 0 doesn't stand in for one that's heard.
        let mut sounds = rules.iter().filter_map(|r| r.cue(&[Cause::Threat(watch)]));
        let mut sound = sounds.find(|cue| cue.is_heard(settings.volume));
        let played = |(at, last): &(Instant, Cue)| {
            now.duration_since(*at) < SOUND_GAP && sound.as_ref() == Some(last)
        };
        if self.sounded.as_ref().is_some_and(played) {
            sound = None;
        } else if let Some(sound) = &sound {
            self.sounded = Some((now, sound.clone()));
        }
        let does = Does {
            popup: rules.iter().any(|r| r.popup),
            names: rules.iter().any(|r| r.looks_up()),
            desktop: rules.iter().any(|r| r.desktop),
            urgency: engine::urgency(&rules),
            sound,
            because,
        };
        let resting = rules.into_iter().filter(|r| r.repeat_secs > 0);
        let resting = resting.flat_map(|r| {
            places
                .iter()
                .map(move |p| (r.clone(), watch, p.clone(), now))
        });
        self.rests.extend(resting);
        Some(does)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{BuiltIn, Threat, When};

    fn rule(of: &[Watch], sound: BuiltIn) -> Rule {
        let of = of.to_vec();
        Rule::new(
            When::Threat(Threat {
                of,
                ..Default::default()
            }),
            sound,
        )
    }

    fn settings(rules: Vec<Rule>) -> AlertSettings {
        AlertSettings {
            rules,
            ..Default::default()
        }
    }

    #[test]
    fn all_that_the_rules_say_as_one() {
        use Watch::*;
        let mut desktop = rule(&[Local], BuiltIn::Bell);
        (desktop.popup, desktop.desktop, desktop.sound) = (false, true, None);
        let off = Rule {
            enabled: false,
            ..rule(&[Local], BuiltIn::Alarm)
        };
        let settings = settings(vec![
            off,
            desktop,
            rule(&[Local, Grid], BuiltIn::Chime),
            rule(&[Grid], BuiltIn::Ping),
        ]);
        let now = Instant::now();
        let does = Judge::default().judge(&settings, Local, &["Jita".into()], now);
        let does = does.unwrap();
        assert!(does.popup && does.desktop);
        assert_eq!(does.urgency, Urgency::Critical);
        assert_eq!(does.sound, Some(BuiltIn::Chime.into()));
        assert_eq!(does.because.len(), 2);
        let none = AlertSettings::default();
        assert_eq!(
            Judge::default().judge(&none, Local, &["Jita".into()], now),
            None
        );
    }

    #[test]
    fn names_are_looked_up_only_for_the_alert_that_asks() {
        let local = |names| {
            When::Threat(Threat {
                of: vec![Watch::Local],
                names,
                ..Default::default()
            })
        };
        let mut settings = settings(vec![
            Rule::new(local(true), BuiltIn::Bell),
            Rule::new(local(false), BuiltIn::Bell),
        ]);
        let (now, jita) = (Instant::now(), ["Jita".to_string()]);
        let names = |settings: &AlertSettings, watch| {
            let does = Judge::default().judge(settings, watch, &jita, now);
            does.map(|d| d.names)
        };
        assert_eq!(names(&settings, Watch::Local), Some(true));
        assert_eq!(names(&settings, Watch::Grid), None);
        // While it's off, the other one goes off without.
        settings.rules[0].enabled = false;
        assert_eq!(names(&settings, Watch::Local), Some(false));
        // The same while it rests.
        settings.rules[0].enabled = true;
        settings.rules[0].repeat_secs = 60;
        let mut judge = Judge::default();
        let mut names = || Some(judge.judge(&settings, Watch::Local, &jita, now)?.names);
        assert_eq!((names(), names()), (Some(true), Some(false)));
    }

    #[test]
    fn one_at_volume_0_leaves_it_to_the_next() {
        let mut quiet = rule(&[Watch::Local], BuiltIn::Bell);
        quiet.volume = Some(0);
        let settings = settings(vec![quiet, rule(&[Watch::Local], BuiltIn::Alarm)]);
        let (now, jita) = (Instant::now(), ["Jita".to_string()]);
        let does = Judge::default().judge(&settings, Watch::Local, &jita, now);
        assert_eq!(does.unwrap().sound, Some(BuiltIn::Alarm.into()));
    }

    #[test]
    fn a_pause_is_for_each_watcher() {
        let mut both = rule(&Watch::ALL, BuiltIn::Chime);
        both.repeat_secs = 60;
        let (settings, now) = (settings(vec![both]), Instant::now());
        let mut judge = Judge::default();
        // Named the same, when the system isn't known.
        let mia = ["Mia".to_string()];
        assert!(judge.judge(&settings, Watch::Local, &mia, now).is_some());
        assert!(judge.judge(&settings, Watch::Grid, &mia, now).is_some());
        assert!(judge.judge(&settings, Watch::Local, &mia, now).is_none());
        // It's still what it's for.
        assert_eq!(reasons(&settings, Watch::Local).len(), 1);
        assert!(reasons(&AlertSettings::default(), Watch::Local).is_empty());
    }

    #[test]
    fn each_time_unless_a_pause_was_chosen() {
        let mut settings = settings(vec![rule(&[Watch::Local], BuiltIn::Chime)]);
        let (mut judge, start) = (Judge::default(), Instant::now());
        let mut at = |settings: &AlertSettings, secs, place: &str| {
            let now = start + Duration::from_secs(secs);
            let does = judge.judge(settings, Watch::Local, &[place.into()], now)?;
            Some(does.sound.is_some())
        };
        // Those who come right after the first are told of, without playing
        // the same sound over it.
        assert_eq!(at(&settings, 0, "Jita"), Some(true));
        assert_eq!(at(&settings, 1, "Jita"), Some(false));
        assert_eq!(at(&settings, 20, "Jita"), Some(true));
        settings.rules[0].repeat_secs = 60;
        assert_eq!(at(&settings, 30, "Jita"), Some(true));
        assert_eq!(at(&settings, 80, "Jita"), None);
        assert_eq!(at(&settings, 81, "Amarr"), Some(true));
        assert_eq!(at(&settings, 91, "Jita"), Some(true));
        // One of several rests, and another doesn't.
        let places = ["Jita".into(), "Dodixie".into()];
        let now = start + Duration::from_secs(95);
        assert!(judge.judge(&settings, Watch::Local, &places, now).is_some());
        assert!(judge.judge(&settings, Watch::Local, &places, now).is_none());
    }
}
