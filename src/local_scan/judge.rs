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
pub fn reasons(settings: &AlertSettings, watch: Watch, no_rats: bool) -> Vec<String> {
    sentences(rules(settings, watch, no_rats))
}

/// Those for what `watch` sees: the ones that leave out rats, or the others.
fn rules(settings: &AlertSettings, watch: Watch, no_rats: bool) -> impl Iterator<Item = &Rule> {
    let all = settings.threats(watch);
    all.filter(move |r| r.leaves_out_rats(watch) == no_rats)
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
    /// The last sound, and whether it was for those that leave out rats.
    sounded: Option<(Instant, Cue, Watch, bool)>,
}

impl Judge {
    /// An alert that's off has no pause any more: on again, it tells at once.
    pub fn forget_what_is_off(&mut self, settings: &AlertSettings) {
        let is_on = |rule: &Rule, watch| settings.threats(watch).any(|r| r == rule);
        self.rests.retain(|(rule, watch, ..)| is_on(rule, *watch));
        let sounds = |watch| settings.threats(watch).next().is_some();
        self.sounded = self.sounded.take().filter(|(_, _, of, _)| sounds(*of));
    }

    /// A threat was seen by `watch` at these places: one it isn't news for
    /// is enough to tell of it. `no_rats`: it's for the rules that leave them
    /// out, and not for the others.
    pub fn judge(
        &mut self,
        settings: &AlertSettings,
        watch: Watch,
        no_rats: bool,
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
        let rules: Vec<&Rule> = (self::rules(settings, watch, no_rats))
            .filter(|r| !rests(r))
            .collect();
        if rules.is_empty() {
            return None;
        }
        let because = sentences(rules.iter().copied());
        // One at volume 0 doesn't stand in for one that's heard.
        let mut sounds = rules.iter().filter_map(|r| r.cue(&[Cause::Threat(watch)]));
        let mut sound = sounds.find(|cue| cue.is_heard(settings.volume));
        // The same pilot, told of by both kinds of alert: the second sound says
        // that it isn't only rats.
        let is_told_apart =
            |of, no: bool| (of, watch) == (Watch::Grid, Watch::Grid) && no != no_rats;
        let played = |(at, last, of, no): &(Instant, Cue, Watch, bool)| {
            now.duration_since(*at) < SOUND_GAP
                && sound.as_ref() == Some(last)
                && !is_told_apart(*of, *no)
        };
        if self.sounded.as_ref().is_some_and(played) {
            sound = None;
        } else if let Some(sound) = &sound {
            self.sounded = Some((now, sound.clone(), watch, no_rats));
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
        let does = Judge::default().judge(&settings, Local, false, &["Jita".into()], now);
        let does = does.unwrap();
        assert!(does.popup && does.desktop);
        assert_eq!(does.urgency, Urgency::Critical);
        assert_eq!(does.sound, Some(BuiltIn::Chime.into()));
        assert_eq!(does.because.len(), 2);
        let none = AlertSettings::default();
        assert_eq!(
            Judge::default().judge(&none, Local, false, &["Jita".into()], now),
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
            let does = Judge::default().judge(settings, watch, false, &jita, now);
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
        let mut names = || {
            Some(
                judge
                    .judge(&settings, Watch::Local, false, &jita, now)?
                    .names,
            )
        };
        assert_eq!((names(), names()), (Some(true), Some(false)));
    }

    #[test]
    fn one_at_volume_0_leaves_it_to_the_next() {
        let mut quiet = rule(&[Watch::Local], BuiltIn::Bell);
        quiet.volume = Some(0);
        let settings = settings(vec![quiet, rule(&[Watch::Local], BuiltIn::Alarm)]);
        let (now, jita) = (Instant::now(), ["Jita".to_string()]);
        let does = Judge::default().judge(&settings, Watch::Local, false, &jita, now);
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
        assert!(judge
            .judge(&settings, Watch::Local, false, &mia, now)
            .is_some());
        assert!(judge
            .judge(&settings, Watch::Grid, false, &mia, now)
            .is_some());
        assert!(judge
            .judge(&settings, Watch::Local, false, &mia, now)
            .is_none());
        // It's still what it's for.
        assert_eq!(reasons(&settings, Watch::Local, false).len(), 1);
        assert!(reasons(&AlertSettings::default(), Watch::Local, false).is_empty());
    }

    #[test]
    fn each_time_unless_a_pause_was_chosen() {
        let mut settings = settings(vec![rule(&[Watch::Local], BuiltIn::Chime)]);
        let (mut judge, start) = (Judge::default(), Instant::now());
        let mut at = |settings: &AlertSettings, secs, place: &str| {
            let now = start + Duration::from_secs(secs);
            let does = judge.judge(settings, Watch::Local, false, &[place.into()], now)?;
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
        assert!(judge
            .judge(&settings, Watch::Local, false, &places, now)
            .is_some());
        assert!(judge
            .judge(&settings, Watch::Local, false, &places, now)
            .is_none());
    }

    /// One that leaves out rats and one that doesn't, both with a pause and the
    /// same sound.
    fn both_kinds() -> AlertSettings {
        let of = |no_rats| {
            let mut rule = rule(&Watch::ALL, BuiltIn::Alarm);
            rule.repeat_secs = 60;
            if let When::Threat(threat) = &mut rule.when {
                threat.no_rats = no_rats;
            }
            rule
        };
        settings(vec![of(true), of(false)])
    }

    #[test]
    fn quiet_rats_do_not_start_the_pause() {
        let (settings, mut judge) = (both_kinds(), Judge::default());
        let (now, mia) = (Instant::now(), ["Mia".to_string()]);
        // Only rats come, and the other alert isn't asked. Then a pilot.
        let rats = judge.judge(&settings, Watch::Grid, false, &mia, now);
        assert_eq!(rats.unwrap().because.len(), 1);
        let later = now + Duration::from_secs(20);
        let pilot = judge.judge(&settings, Watch::Grid, true, &mia, later);
        assert!(pilot.unwrap().sound.is_some());
        assert!(judge
            .judge(&settings, Watch::Grid, true, &mia, later)
            .is_none());
    }

    #[test]
    fn a_pilot_with_rats_sounds_for_both_kinds() {
        let (settings, mut judge) = (both_kinds(), Judge::default());
        let (now, mia) = (Instant::now(), ["Mia".to_string()]);
        let mut sound = |watch, no_rats, ms| {
            let at = now + Duration::from_millis(ms);
            let does = judge.judge(&settings, watch, no_rats, &mia, at);
            does.is_some_and(|does| does.sound.is_some())
        };
        // At once, and when it's read.
        assert!(sound(Watch::Grid, false, 0));
        assert!(sound(Watch::Grid, true, 300));
        // In Local, right after, it's the same sound again.
        assert!(!sound(Watch::Local, false, 600));
    }
}
