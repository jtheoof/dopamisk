//! What EVE notifies the player's characters of. It comes in batches, late,
//! and EVE tells of one attack again and again. So a rule's pause is for
//! what's of the same type and about the same thing, such as a structure:
//! that its shield is gone is told at once after that it was attacked. And
//! of a batch only a few have a notification of their own.

use super::{from, Alert, Engine, Rest};
use crate::alerts::rules::{Rule, When};
use crate::eve_data;
use crate::eve_notifications::book::News;
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::message::Message;
use crate::notifications::{Notification, Origin};
use crate::standings::Standings;
use std::rc::Rc;

/// As many of a batch are told one by one. If there are more, the last of
/// these counts the rest.
const CARDS: usize = 3;

/// What an alert asks for, whether it said so or was resting.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub message: Rc<Message>,
    /// The sentences of the rules.
    pub because: Vec<String>,
    pub held_back: bool,
}

/// What to do about a batch.
#[derive(Debug, Default)]
pub struct Told {
    pub alerts: Vec<Alert>,
    pub asked: Vec<Asked>,
}

impl Engine {
    /// EVE notified my characters of these.
    pub fn notified(&mut self, news: &[News], now: i64) -> Told {
        let mut told = Told::default();
        let mut hits: Vec<(Rc<Message>, Vec<Rule>)> = Vec::new();
        for news in news {
            let message = &news.message;
            let asks =
                |r: &&Rule| matches!(&r.when, When::Eve(e) if e.asks(message.group, &message.kind));
            let mut rules: Vec<Rule> = self.rules.iter().filter(asks).cloned().collect();
            // What's older than that is only in Notifications.
            if rules.is_empty() || !news.alerts {
                continue;
            }
            let mut because: Vec<String> = rules.iter().map(|r| r.when.sentence()).collect();
            because.dedup();
            let event = (message.about).map(|about| (message.kind.clone(), about));
            rules.retain(|rule| {
                let same = |r: &Rest| {
                    let paused = now - r.at < i64::from(rule.repeat_secs);
                    event.is_some() && r.event == event && paused && r.rule == *rule
                };
                !self.rests.iter().any(same)
            });
            told.asked.push(Asked {
                message: message.clone(),
                because,
                held_back: rules.is_empty(),
            });
            if rules.is_empty() {
                continue;
            }
            if event.is_some() {
                for rule in &rules {
                    self.rest(Rest {
                        rule: rule.clone(),
                        character: None,
                        event: event.clone(),
                        at: now,
                        system: None,
                    });
                }
            }
            hits.push((message.clone(), rules));
        }
        // What's in danger first, then what says more, then the newest.
        hits.sort_by_key(|(m, _)| (!m.danger, m.unread, std::cmp::Reverse(m.time)));
        let alone = match hits.len() {
            n if n > CARDS => CARDS - 1,
            n => n,
        };
        let rest = hits.split_off(alone);
        let each = hits.into_iter().map(|(message, rules)| {
            let note = self::note(&message, &self.who, &self.positions);
            (note, rules)
        });
        let mut notes: Vec<(Notification, Vec<Rule>)> = each.collect();
        if !rest.is_empty() {
            let (messages, rules): (Vec<_>, Vec<_>) = rest.into_iter().unzip();
            let mut all: Vec<Rule> = Vec::new();
            for rule in rules.into_iter().flatten() {
                if !all.contains(&rule) {
                    all.push(rule);
                }
            }
            notes.push((counting(messages), all));
        }
        // They're few already: none is left out for what else goes on, nor
        // anything else for them.
        let tokens = self.tokens;
        for (note, rules) in notes {
            let rules: Vec<&Rule> = rules.iter().collect();
            told.alerts.extend(self.alert(&rules, note, now));
        }
        self.tokens = tokens;
        // One sound for all of them.
        let mut sounds = told.alerts.iter_mut().filter_map(|a| a.sound.take());
        let sound = sounds.by_ref().next();
        sounds.for_each(drop);
        if let Some(first) = told.alerts.first_mut() {
            first.sound = sound;
        }
        told.alerts.retain(Alert::does_something);
        told
    }
}

/// What to show of `message`, with how far it is from the nearest of my
/// characters.
pub fn note(message: &Rc<Message>, who: &Standings, positions: &[(String, usize)]) -> Notification {
    let near = message.system.and_then(|system| {
        let jumps = eve_data::universe().jumps([system], u32::MAX);
        let near = positions.iter();
        let near = near.filter_map(|(name, at)| Some((*jumps.get(at)?, name)));
        near.min()
    });
    Notification {
        title: message.title(),
        place: near.map(|(jumps, name)| from(name, jumps)),
        system: message.system_id(),
        facts: message.rows(who),
        good: is_good(&message.kind),
        eve: vec![message.clone()],
        ..Notification::new(message.time, Origin::Eve, message.words(who))
    }
}

/// Whether a structure is back, or there at last.
fn is_good(kind: &str) -> bool {
    matches!(
        kind,
        "StructureWentHighPower" | "StructureOnline" | "SkyhookOnline"
    )
}

/// One that stands for all of `messages`: "2 attacked, 1 war".
fn counting(messages: Vec<Rc<Message>>) -> Notification {
    let of = |group: Group| messages.iter().filter(|m| m.group == group).count();
    let counts = Group::ALL.into_iter().map(|group| (of(group), group));
    let counts = counts.filter(|(count, _)| *count > 0);
    let counts: Vec<String> = counts
        .map(|(n, g)| format!("{n} {}", g.counted()))
        .collect();
    let newest = messages.iter().map(|m| m.time).max().unwrap_or_default();
    let text = format!("{}. They're in Notifications.", counts.join(", "));
    Notification {
        title: format!("{} more from EVE", messages.len()),
        eve: messages,
        ..Notification::new(newest, Origin::Eve, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{AlertSettings, BuiltIn, Eve, Sound};
    use crate::eve_notifications::examples;
    use crate::notify::Urgency;

    const NOW: i64 = 1_797_711_600;

    fn rule(of: &[Group], sound: BuiltIn) -> Rule {
        let of = of.to_vec();
        let types = Vec::new();
        Rule::new(When::Eve(Eve { of, types }), sound)
    }

    fn engine(rules: Vec<Rule>) -> Engine {
        let mut engine = Engine::new(NOW - 10);
        engine.set_rules(&AlertSettings {
            rules,
            ..Default::default()
        });
        engine
    }

    /// Of `group`, as `kind`, about the thing with that number.
    fn news(group: Group, kind: &str, about: u64, ago: i64) -> News {
        let mut message = examples::of(group, NOW - ago).unwrap();
        message.kind = kind.into();
        message.about = Some(about);
        News {
            message: Rc::new(message),
            is_new: true,
            alerts: true,
        }
    }

    fn attacked(about: u64, ago: i64) -> News {
        news(Group::Attacked, "StructureUnderAttack", about, ago)
    }

    #[test]
    fn a_structure_thats_back_is_good_news() {
        let good = |kind| {
            let mut message = examples::of(Group::Structures, NOW).unwrap();
            message.kind = String::from(kind);
            note(&Rc::new(message), &Standings::default(), &[]).good
        };
        assert!(good("StructureWentHighPower") && good("StructureOnline"));
        assert!(!good("StructureUnanchoring"));
    }

    #[test]
    fn a_long_attack_is_one_alert_and_the_next_stage_another() {
        let mut engine = engine(vec![rule(&[Group::Attacked], BuiltIn::Warning)]);
        let first = engine.notified(&[attacked(1, 500), attacked(1, 300)], NOW);
        assert_eq!(first.alerts.len(), 1);
        let alert = &first.alerts[0];
        assert_eq!(alert.sound, Some(Sound::BuiltIn(BuiltIn::Warning)));
        assert_eq!(alert.urgency, Urgency::Critical);
        let held: Vec<bool> = first.asked.iter().map(|a| a.held_back).collect();
        assert_eq!(held, [false, true]);
        // It goes on for half an hour.
        for i in 1..4 {
            let more = engine.notified(&[attacked(1, 60)], NOW + i * 600);
            assert!(more.alerts.is_empty());
            assert!(more.asked[0].held_back);
        }
        // Its shield is gone, and another is attacked.
        let gone = news(Group::Attacked, "StructureLostShields", 1, 60);
        let next = engine.notified(&[gone, attacked(2, 60)], NOW + 2000);
        assert_eq!(next.alerts.len(), 2);
        // The hour is over.
        let again = engine.notified(&[attacked(1, 60)], NOW + 3601);
        assert_eq!(again.alerts.len(), 1);
    }

    #[test]
    fn many_at_once_are_three_with_one_sound() {
        let all = rule(&Group::ALL, BuiltIn::Bell);
        let mut engine = engine(vec![all.clone(), rule(&[Group::Wars], BuiltIn::Chime)]);
        let low = |about, ago| news(Group::RunningLow, "StructureFuelAlert", about, ago);
        let war = news(Group::Wars, "WarDeclared", 9, 5);
        let batch = [
            low(1, 10),
            low(2, 20),
            war,
            attacked(3, 900),
            attacked(4, 600),
        ];
        let told = engine.notified(&batch, NOW);
        let titles: Vec<&str> = told.alerts.iter().map(|a| a.note.title.as_str()).collect();
        let attack = "Under attack: Astrahus in HED-GP";
        assert_eq!(titles, [attack, attack, "3 more from EVE"]);
        // The newest of what's attacked is first.
        assert_eq!(told.alerts[0].note.time, NOW - 600);
        let last = &told.alerts[2].note;
        assert_eq!(
            last.text,
            "2 running low, 1 about wars. They're in Notifications."
        );
        assert_eq!((last.eve.len(), last.because.len()), (3, 2));
        assert_eq!(last.lines(NOW), std::slice::from_ref(&last.text));
        let sounds: Vec<bool> = told.alerts.iter().map(|a| a.sound.is_some()).collect();
        assert_eq!(sounds, [true, false, false]);
        assert_eq!(told.asked.len(), 5);
        // Three fit without counting.
        let mut engine = self::engine(vec![all]);
        let three = [low(1, 10), low(2, 20), attacked(3, 900)];
        assert_eq!(engine.notified(&three, NOW).alerts.len(), 3);
    }

    #[test]
    fn only_what_is_asked_for_and_fresh() {
        let mut engine = engine(vec![rule(&[Group::Wars], BuiltIn::Bell)]);
        let old = News {
            alerts: false,
            ..news(Group::Wars, "WarDeclared", 1, 7200)
        };
        let told = engine.notified(&[attacked(1, 10), old], NOW);
        assert!(told.alerts.is_empty() && told.asked.is_empty());
    }

    #[test]
    fn a_card_says_how_old_it_is_and_how_far() {
        let message = Rc::new(examples::of(Group::Attacked, NOW).unwrap());
        let who = Standings::default();
        let at = |name: &str| eve_data::universe().find(name).unwrap();
        let near = [
            ("Mira Testpilot".to_string(), at("HED-GP")),
            ("Ana Prime".to_string(), at("Jita")),
        ];
        let here = note(&message, &who, &near);
        let said = "Example Haven, shield 94%, by Jorin Vask (Example Raiders)";
        let lines = here.lines(NOW + 480);
        assert_eq!(lines, ["8m ago, in Mira Testpilot's system", said]);
        let nowhere = note(&message, &who, &[]);
        assert_eq!(nowhere.lines(NOW + 480)[0], "8m ago");
        let labels: Vec<&str> = here.details(NOW).iter().map(|(label, _)| *label).collect();
        let wanted = [
            "Structure",
            "Shield",
            "Attacker",
            "System",
            "Distance",
            "When",
        ];
        assert_eq!(labels, wanted);
        assert!(here.said().is_empty(), "the rows have it");
    }
}
