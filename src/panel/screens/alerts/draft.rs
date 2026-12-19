//! A rule being written, and the changes to the rules in the config.
//! Without widgets.

use crate::alerts::rules::{
    AlertSettings, BuiltIn, Chat, Game, Happening, Intel, Near, Reported, Rule, Sound, When,
};
use crate::eve_data;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Intel,
    Game,
    Chat,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Intel, Kind::Game, Kind::Chat];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Intel => "Intel Is Reported",
            Kind::Game => "It Happens to You",
            Kind::Chat => "Somebody Writes",
        }
    }
}

/// What's chosen for each kind is kept, to go back and forth.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    /// Another one is another form.
    pub id: usize,
    /// The rule it changes; none for a new one.
    pub original: Option<Rule>,
    pub kind: Kind,
    pub intel: Intel,
    pub game: Game,
    pub chat: Chat,
    /// What it does; what sets it off is above.
    rule: Rule,
    /// What it started as.
    start: Rule,
}

impl Draft {
    pub fn of(id: usize, rule: Rule, original: Option<Rule>) -> Self {
        let mut draft = Draft {
            id,
            original,
            kind: Kind::Intel,
            intel: Intel {
                of: vec![Reported::Pilots],
                ..Default::default()
            },
            game: Game::default(),
            chat: Chat::default(),
            start: rule.clone(),
            rule: rule.clone(),
        };
        match rule.when {
            When::Intel(intel) => (draft.kind, draft.intel) = (Kind::Intel, intel),
            When::Game(game) => (draft.kind, draft.game) = (Kind::Game, game),
            When::Chat(chat) => (draft.kind, draft.chat) = (Kind::Chat, chat),
        }
        // As it's written when nothing is changed.
        draft.start = draft.rule();
        draft
    }

    /// Whether there's something to lose.
    pub fn is_changed(&self) -> bool {
        self.rule() != self.start
    }

    /// What it does.
    pub fn does(&self) -> &Rule {
        &self.rule
    }

    pub fn does_mut(&mut self) -> &mut Rule {
        &mut self.rule
    }

    /// The rule as it's written now.
    pub fn rule(&self) -> Rule {
        let when = match self.kind {
            Kind::Intel => {
                let mut intel = self.intel.clone();
                if let Near::System(name) = &mut intel.near {
                    let universe = eve_data::universe();
                    if let Some(there) = universe.find(name.trim()) {
                        name.clone_from(&universe.systems[there].name);
                    }
                }
                When::Intel(intel)
            }
            Kind::Game => {
                let mut game = self.game.clone();
                // What isn't asked about isn't kept.
                if !game.of.iter().any(|h| h.is_combat()) {
                    game.name = None;
                }
                if !game.of.contains(&Happening::Decloaked) {
                    game.decloaked_not_by.clear();
                }
                When::Game(game)
            }
            Kind::Chat => When::Chat(self.chat.clone()),
        };
        Rule {
            when,
            ..self.rule.clone()
        }
    }

    /// Why it can't be saved, if so.
    pub fn problem(&self) -> Option<&'static str> {
        let rule = self.rule();
        if let Some(problem) = rule.when.problem() {
            return Some(problem);
        }
        if let Some(Sound::File(path)) = &rule.sound {
            if !path.is_absolute() {
                return Some("Choose a sound file, or type its whole path.");
            }
        }
        let does = rule.popup || rule.desktop || rule.sound.is_some();
        (!does).then_some("Choose what to do: a notification, a sound, or both.")
    }
}

const HOSTILES: [Reported; 3] = [Reported::Pilots, Reported::Ships, Reported::GateCamp];

/// What there is to start from: the name, and the rule.
pub fn presets() -> Vec<(&'static str, Rule)> {
    use Happening::*;
    let intel = |of: &[Reported], near: Near, to: u32, sound| {
        let intel = Intel {
            of: of.to_vec(),
            near,
            to,
            ..Default::default()
        };
        Rule::new(When::Intel(intel), sound)
    };
    let game = |of: &[Happening], sound| {
        let game = Game {
            of: of.to_vec(),
            ..Default::default()
        };
        Rule::new(When::Game(game), sound)
    };
    let system = Near::System(String::new());
    vec![
        (
            "Hostiles near You",
            intel(&HOSTILES, Near::AnyCharacter, 5, BuiltIn::Warning),
        ),
        (
            "Hostiles near a System",
            intel(&HOSTILES, system, 3, BuiltIn::Pulse),
        ),
        ("Under Attack", game(&[Attacked], BuiltIn::Alarm)),
        ("Warp Scrambled", game(&[Scrambled], BuiltIn::Alarm)),
        ("Decloaked", game(&[Decloaked], BuiltIn::Warning)),
        ("Combat Over", game(&[CombatOver], BuiltIn::Chime)),
        ("Out of Charges", game(&[OutOfCharges], BuiltIn::Bell)),
        (
            "Asteroid Depleted",
            game(&[AsteroidDepleted], BuiltIn::Bell),
        ),
        ("Conversation Invite", game(&[Invited], BuiltIn::Chime)),
        (
            "Chat Message",
            Rule::new(When::Chat(Chat::default()), BuiltIn::Ping),
        ),
    ]
}

/// What to start from for a system on the map: hostiles reported there,
/// and only there.
pub fn hostiles_in(system: &str) -> Rule {
    let intel = Intel {
        of: HOSTILES.to_vec(),
        near: Near::System(system.into()),
        to: 0,
        ..Default::default()
    };
    Rule::new(When::Intel(intel), BuiltIn::Pulse)
}

/// Keep `rule`, in the place of `original` if it's still there.
pub fn keep(settings: &mut AlertSettings, original: Option<&Rule>, rule: &Rule) {
    let place = original.and_then(|o| settings.rules.iter().position(|r| r.same(o)));
    let twin = settings.rules.iter().position(|r| r.same(rule));
    match place {
        // The same as another one now: one is enough.
        Some(place) if twin.is_some_and(|t| t != place) => {
            settings.rules.remove(place);
        }
        Some(place) => settings.rules[place] = rule.clone(),
        // Who makes it again wants it, also if it was switched off.
        None if twin.is_some() => switch(settings, rule, rule.enabled),
        None => settings.rules.push(rule.clone()),
    }
    drop_empty_groups(settings);
}

pub fn remove(settings: &mut AlertSettings, rule: &Rule) {
    settings.rules.retain(|r| !r.same(rule));
    drop_empty_groups(settings);
}

/// Put back a rule that was removed from place `index`.
pub fn put_back(settings: &mut AlertSettings, index: usize, rule: &Rule) {
    if !settings.rules.iter().any(|r| r.same(rule)) {
        let index = index.min(settings.rules.len());
        settings.rules.insert(index, rule.clone());
    }
}

pub fn switch(settings: &mut AlertSettings, rule: &Rule, on: bool) {
    for r in settings.rules.iter_mut().filter(|r| r.same(rule)) {
        r.enabled = on;
    }
}

pub fn switch_group(settings: &mut AlertSettings, group: &str, on: bool) {
    settings.groups_off.retain(|g| g != group);
    if !on {
        settings.groups_off.push(group.to_string());
    }
}

/// The most useful alert there is, for who has none.
pub fn most_useful() -> Rule {
    presets().remove(0).1
}

/// A group is there as long as a rule is in it.
fn drop_empty_groups(settings: &mut AlertSettings) {
    let groups: Vec<String> = settings.groups().iter().map(|g| g.to_string()).collect();
    settings.groups_off.retain(|g| groups.contains(g));
}

/// "a, b" as two.
pub fn split(text: &str) -> Vec<String> {
    let parts = text.split(',').map(str::trim).filter(|p| !p.is_empty());
    parts.map(str::to_string).collect()
}

/// Nothing typed is none.
pub fn typed(text: &str) -> Option<String> {
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(to: u32) -> Rule {
        let intel = Intel {
            of: vec![Reported::Ess],
            to,
            ..Default::default()
        };
        Rule::new(When::Intel(intel), BuiltIn::Ping)
    }

    #[test]
    fn a_preset_is_a_rule_or_lacks_one_thing() {
        for (name, rule) in presets() {
            let draft = Draft::of(0, rule.clone(), None);
            assert_eq!(draft.rule(), rule, "{name}");
            let unfinished = ["Hostiles near a System", "Chat Message"].contains(&name);
            assert_eq!(draft.problem().is_some(), unfinished, "{name}");
        }
    }

    #[test]
    fn an_alert_for_a_system_can_be_saved_as_it_is() {
        let mut draft = Draft::of(0, hostiles_in("HED-GP"), None);
        assert_eq!(draft.problem(), None);
        assert!(!draft.is_changed());
        assert_eq!(
            draft.rule().when.sentence(),
            "When any pilot, any ship or a gate camp is reported in HED-GP"
        );
        draft.intel.to = 2;
        assert!(draft.is_changed());
    }

    #[test]
    fn a_draft_keeps_what_each_kind_chose() {
        let mut draft = Draft::of(0, rule(3), None);
        draft.kind = Kind::Game;
        assert!(draft.problem().is_some());
        draft.game.of = vec![Happening::Decloaked];
        draft.game.name = Some("Loki".into());
        let When::Game(game) = draft.rule().when else {
            panic!();
        };
        assert_eq!(game.name, None, "of no use here");
        draft.kind = Kind::Intel;
        assert_eq!(draft.rule(), rule(3));
        draft.intel.near = Near::System(" hed-gp".into());
        let When::Intel(intel) = draft.rule().when else {
            panic!();
        };
        assert_eq!(intel.near, Near::System("HED-GP".into()));
        draft.does_mut().popup = false;
        assert_eq!(draft.problem(), None);
        draft.does_mut().sound = None;
        assert!(draft.problem().is_some());
        draft.does_mut().sound = Some(Sound::File("horn.ogg".into()));
        assert!(draft.problem().is_some());
    }

    #[test]
    fn rules_are_changed_one_at_a_time() {
        let mut settings = AlertSettings::default();
        keep(&mut settings, None, &rule(1));
        keep(&mut settings, None, &rule(2));
        keep(&mut settings, None, &rule(2));
        assert_eq!(settings.rules, [rule(1), rule(2)]);
        switch(&mut settings, &rule(1), false);
        assert!(!settings.rules[0].enabled && settings.rules[1].enabled);
        // Switched off since it was opened: still the one.
        switch(&mut settings, &rule(2), false);
        keep(&mut settings, None, &rule(2));
        assert!(settings.rules[1].enabled);
        keep(&mut settings, Some(&rule(1)), &rule(5));
        assert_eq!(settings.rules, [rule(5), rule(2)]);
        // Changed into another one.
        keep(&mut settings, Some(&rule(5)), &rule(2));
        assert_eq!(settings.rules, [rule(2)]);
        // Gone from the file meanwhile.
        keep(&mut settings, Some(&rule(9)), &rule(3));
        assert_eq!(settings.rules.len(), 2);
        remove(&mut settings, &rule(2));
        assert_eq!(settings.rules, [rule(3)]);
        put_back(&mut settings, 0, &rule(2));
        put_back(&mut settings, 0, &rule(2));
        assert_eq!(settings.rules, [rule(2), rule(3)]);
    }

    /// As the Alerts screen says it is.
    #[test]
    fn the_most_useful_one_shows_and_sounds() {
        let rule = most_useful();
        assert!(rule.enabled && rule.popup && rule.sound.is_some());
        let When::Intel(intel) = &rule.when else {
            panic!("it's about intel");
        };
        assert_eq!((&intel.near, intel.to), (&Near::AnyCharacter, 5));
    }

    #[test]
    fn a_group_goes_with_its_last_rule() {
        let mut settings = AlertSettings::default();
        let mut grouped = rule(1);
        grouped.group = Some("Mining".into());
        keep(&mut settings, None, &grouped);
        switch_group(&mut settings, "Mining", false);
        switch_group(&mut settings, "Mining", false);
        assert_eq!(settings.groups_off, ["Mining"]);
        remove(&mut settings, &grouped);
        assert!(settings.groups_off.is_empty());
    }

    #[test]
    fn lists_are_typed_with_commas() {
        assert_eq!(split("Ana Prime, Ben ,,"), ["Ana Prime", "Ben"]);
        assert_eq!(typed("  "), None);
        assert_eq!(typed(" Corp "), Some("Corp".into()));
    }
}
