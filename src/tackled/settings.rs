//! `[alerts.tackled]`: what's done when one of my characters is tackled, what
//! is copied, and what to do. It's there from the start, on until it's switched
//! off: nobody looks for it before they need it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::message::{DISCORD, FLEET};
use super::New;
use crate::alerts::engine::Alert;
use crate::alerts::rules::{loud, BuiltIn, Cue, Sound};

/// How many lines of what to do there's room for.
pub const STEPS: usize = 5;

/// What to do in any ship, until the user says otherwise.
const FIRST: [&str; 3] = [
    "Tell the fleet.",
    "Warp the others out, one by one.",
    "Hardeners on.",
];

/// A text by the name the user gave it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NamedText {
    pub name: String,
    pub text: String,
}

/// Only what the user changed is in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tackled {
    #[serde(skip_serializing_if = "is_true")]
    pub on: bool,
    /// The user took it out of the list. It's off then, and all else is kept
    /// for who wants it back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// Our own notification, over the game.
    #[serde(skip_serializing_if = "is_true")]
    pub popup: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
    /// Off, with `false` in the file.
    #[serde(with = "or_off", skip_serializing_if = "is_alarm")]
    pub sound: Option<Sound>,
    /// Unset, as loud as all alerts.
    #[serde(
        deserialize_with = "loud::one",
        skip_serializing_if = "Option::is_none"
    )]
    pub volume: Option<u8>,
    /// The edge of the screen turns red for a moment.
    #[serde(skip_serializing_if = "is_true")]
    pub red_edge: bool,
    /// Nothing for a rat, else it has a small card.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub only_players: bool,
    /// What's copied: see [`super::message::fill`].
    #[serde(skip_serializing_if = "is_fleet")]
    pub fleet_message: String,
    #[serde(skip_serializing_if = "is_discord")]
    pub discord_message: String,
    /// Others for Discord, for another channel or another kind of call.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more_discord: Vec<NamedText>,
    /// What to do, a line each.
    #[serde(skip_serializing_if = "is_first_steps")]
    pub steps: Vec<String>,
    /// The same for a ship, by its name in English, where EVE says what ship
    /// it is.
    #[serde(skip_serializing_if = "is_first_ship_steps")]
    pub ship_steps: BTreeMap<String, Vec<String>>,
}

fn is_true(on: &bool) -> bool {
    *on
}

fn is_alarm(sound: &Option<Sound>) -> bool {
    *sound == Some(Sound::BuiltIn(BuiltIn::Alarm))
}

fn is_fleet(message: &str) -> bool {
    message == FLEET
}

fn is_discord(message: &str) -> bool {
    message == DISCORD
}

fn is_first_steps(steps: &[String]) -> bool {
    steps == FIRST
}

fn is_first_ship_steps(steps: &BTreeMap<String, Vec<String>>) -> bool {
    *steps == Tackled::default().ship_steps
}

/// A sound, or `false` for none: without a line of it, it's the usual one.
pub mod or_off {
    use super::Sound;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Written {
        Sound(Sound),
        On(bool),
    }

    pub fn serialize<S: Serializer>(sound: &Option<Sound>, s: S) -> Result<S::Ok, S::Error> {
        let written = sound.clone().map_or(Written::On(false), Written::Sound);
        written.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Sound>, D::Error> {
        read(d, super::Tackled::default().sound)
    }

    /// `true` for the `usual` one.
    pub fn read<'de, D: Deserializer<'de>>(
        d: D,
        usual: Option<Sound>,
    ) -> Result<Option<Sound>, D::Error> {
        Ok(match Written::deserialize(d)? {
            Written::Sound(sound) => Some(sound),
            Written::On(true) => usual,
            Written::On(false) => None,
        })
    }
}

/// What's done of it, but for the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Does {
    pub desktop: bool,
    /// The first of them that can be played. None for what's no alarm.
    pub sounds: Vec<Cue>,
}

impl Tackled {
    /// What a `new` tackle does. `cards`: whether there can be any, or the
    /// desktop shows it instead. `rule`: what one of the user's own alerts did
    /// for the same: the desktop says it once. `its_sound`: the one of an alert
    /// that asks for just this, which takes the place of the usual one, but not
    /// if it can't be played: a player's tackle is never silent.
    pub fn does(
        &self,
        new: New,
        cards: bool,
        rule: Option<&Alert>,
        its_sound: Option<Cue>,
    ) -> Does {
        let is_player = new == New::Player;
        let desktop = self.desktop && is_player || self.popup && !cards;
        let sounds = its_sound
            .into_iter()
            .chain(Cue::of(self.sound.clone(), self.volume));
        Does {
            desktop: desktop && !rule.is_some_and(|a| a.desktop),
            sounds: sounds.filter(|_| is_player).collect(),
        }
    }
}

impl Default for Tackled {
    fn default() -> Self {
        let porpoise = [
            "Industrial core off. No warp until its cycle ends.",
            "Warp the miners out, one by one.",
            "Shield hardeners on.",
        ];
        let porpoise = porpoise.map(str::to_string).to_vec();
        Tackled {
            on: true,
            removed: false,
            popup: true,
            desktop: false,
            sound: Some(Sound::BuiltIn(BuiltIn::Alarm)),
            volume: None,
            red_edge: true,
            only_players: false,
            fleet_message: FLEET.into(),
            discord_message: DISCORD.into(),
            more_discord: Vec::new(),
            steps: FIRST.map(str::to_string).to_vec(),
            ship_steps: BTreeMap::from([("Porpoise".into(), porpoise)]),
        }
    }
}

/// What to do in `ship` until the user says otherwise.
pub fn first_steps(ship: Option<&str>) -> Vec<String> {
    Tackled::default().steps_in(ship).to_vec()
}

impl Tackled {
    pub fn is_untouched(&self) -> bool {
        *self == Tackled::default()
    }

    /// Whether it's among the alerts, on or off.
    pub fn is_there(&self) -> bool {
        self.on || !self.removed
    }

    /// Take it out of the list. Whether it was on, for [`Tackled::put_back`].
    pub fn remove(&mut self) -> bool {
        self.removed = true;
        std::mem::take(&mut self.on)
    }

    pub fn put_back(&mut self, on: bool) {
        (self.on, self.removed) = (on, false);
    }

    /// What to do in `ship`, or in any.
    pub fn steps_in(&self, ship: Option<&str>) -> &[String] {
        let own = ship.and_then(|ship| self.ship_steps.get(ship));
        own.unwrap_or(&self.steps)
    }

    /// When it goes off.
    pub fn sentence(&self) -> &'static str {
        match self.only_players {
            true => "When one of your characters is tackled by a player",
            false => "When one of your characters is tackled",
        }
    }

    /// Whether that's a reason a notification has, also from before it was
    /// changed.
    pub fn is_reason(because: &[String]) -> bool {
        [true, false].into_iter().any(|only_players| {
            let sentence = Tackled {
                only_players,
                ..Tackled::default()
            }
            .sentence();
            because.contains(&crate::notifications::reason(sentence))
        })
    }

    /// What it does, in a sentence.
    pub fn then(&self) -> String {
        let mut what = Vec::new();
        if self.popup {
            what.push("show a notification until it ends".to_string());
        }
        if self.desktop {
            what.push("send a critical desktop notification".to_string());
        }
        if let Some(sound) = &self.sound {
            what.push(format!("play {}", sound.name()));
        }
        let mut says = match &what[..] {
            [] => "do nothing".to_string(),
            [one] => one.clone(),
            [first @ .., last] => format!("{} and {last}", first.join(", ")),
        };
        if let Some(first) = says.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        says
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::{Notification, Origin};
    use crate::notify::Urgency;

    #[test]
    fn named_texts_are_kept_and_not_written_without_one() {
        let mut settings = Tackled::default();
        assert!(!toml::to_string(&settings).unwrap().contains("discord"));
        settings.more_discord.push(NamedText {
            name: "Home Defence".into(),
            text: "@here {pilot}\nin {system}".into(),
        });
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Tackled>(&text).unwrap(), settings);
    }

    #[test]
    fn only_what_was_changed_is_kept() {
        assert_eq!(toml::to_string(&Tackled::default()).unwrap(), "");
        assert_eq!(toml::from_str::<Tackled>("").unwrap(), Tackled::default());
        let mut settings = Tackled {
            on: false,
            sound: None,
            only_players: true,
            discord_message: "@here {pilot}".into(),
            ..Tackled::default()
        };
        // No ship has a list any more.
        settings.ship_steps.clear();
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Tackled>(&text).unwrap(), settings);
        settings.sound = Some(Sound::BuiltIn(BuiltIn::Bell));
        settings.volume = Some(40);
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Tackled>(&text).unwrap(), settings);
    }

    #[test]
    fn what_an_alert_of_the_users_did_is_not_done_twice() {
        let usual = Tackled::default();
        let (alarm, bell) = (BuiltIn::Alarm, BuiltIn::Bell);
        let does = |desktop, sounds: &[BuiltIn]| Does {
            desktop,
            sounds: sounds.iter().map(|s| (*s).into()).collect(),
        };
        let mut rule = Alert {
            note: Notification::new(0, Origin::Game, ""),
            repeats: false,
            popup: true,
            desktop: false,
            urgency: Urgency::Normal,
            sound: Some(bell.into()),
        };
        assert_eq!(
            usual.does(New::Player, true, None, None),
            does(false, &[alarm])
        );
        let its = || Some(bell.into());
        let by_rule = |rule: &Alert, cards| usual.does(New::Player, cards, Some(rule), its());
        // One about any attack isn't enough.
        let attacked = usual.does(New::Player, true, Some(&rule), None);
        assert_eq!(attacked, does(false, &[alarm]));
        // One about just this is, if it can be played.
        assert_eq!(by_rule(&rule, true), does(false, &[bell, alarm]));
        // Without cards the desktop has it, once.
        assert_eq!(by_rule(&rule, false), does(true, &[bell, alarm]));
        rule.desktop = true;
        assert_eq!(by_rule(&rule, false), does(false, &[bell, alarm]));
        // A rat's has a card alone, or what's in its place.
        assert_eq!(usual.does(New::Rat, true, None, its()), does(false, &[]));
        assert_eq!(usual.does(New::Rat, false, None, None), does(true, &[]));
        let desktop = Tackled {
            desktop: true,
            popup: false,
            ..usual.clone()
        };
        assert_eq!(
            desktop.does(New::Player, true, None, None),
            does(true, &[alarm])
        );
        assert_eq!(desktop.does(New::Rat, true, None, None), does(false, &[]));
    }

    #[test]
    fn removed_and_back_with_its_texts() {
        let mut settings = Tackled {
            discord_message: "@here {pilot}".into(),
            ..Tackled::default()
        };
        let before = settings.clone();
        assert!(settings.is_there());
        assert!(settings.remove(), "it was on");
        assert!(!settings.is_there() && !settings.on);
        let text = toml::to_string(&settings).unwrap();
        settings = toml::from_str(&text).unwrap();
        settings.put_back(true);
        assert_eq!(settings, before);
        settings.on = false;
        assert!(settings.is_there(), "only off");
    }

    #[test]
    fn a_ship_has_a_list_of_its_own() {
        let settings = Tackled::default();
        assert_ne!(settings.steps_in(Some("Porpoise")), settings.steps);
        assert_eq!(settings.steps_in(Some("Hulk")), settings.steps);
        assert_eq!(settings.steps_in(None), first_steps(None));
    }

    #[test]
    fn what_it_does() {
        let mut settings = Tackled::default();
        let says = "Show a notification until it ends and play Alarm";
        assert_eq!(settings.then(), says);
        (settings.popup, settings.sound) = (false, None);
        assert_eq!(settings.then(), "Do nothing");
        assert!(Tackled::is_reason(&[crate::notifications::reason(
            settings.sentence()
        )]));
    }
}
