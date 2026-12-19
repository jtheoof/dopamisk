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

    /// What it is, for who hasn't made one yet.
    pub fn says(self) -> &'static str {
        match self {
            Kind::Intel => "Pilots, ships or a gate camp, near you or near a system.",
            Kind::Game => "You're attacked, decloaked or invited to a conversation.",
            Kind::Chat => "A message from somebody, or with a word you choose.",
        }
    }
}

/// The steps a new alert is made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Kind,
    Details,
    Does,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Kind, Step::Details, Step::Does];

    pub fn label(self) -> &'static str {
        match self {
            Step::Kind => "What Sets It Off",
            Step::Details => "Details",
            Step::Does => "What to Do",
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
    /// Where a new one is at. A change has it all on one page.
    step: Step,
    /// None until it's picked.
    kind: Option<Kind>,
    pub intel: Intel,
    pub game: Game,
    pub chat: Chat,
    /// What it does; what sets it off is above.
    rule: Rule,
    /// The sound was picked, so it no longer follows what sets it off.
    own_sound: bool,
    /// What was chosen when it was opened.
    start: Option<Chosen>,
}

type Chosen = (Intel, Game, Chat, Rule);

impl Draft {
    /// To change `rule`.
    pub fn change(id: usize, rule: Rule) -> Self {
        let mut draft = Draft::filled(id, rule.clone(), Step::Details);
        draft.original = Some(rule);
        draft.own_sound = true;
        draft.start = Some(draft.chosen());
        draft
    }

    /// A new one, of no kind yet.
    pub fn blank(id: usize) -> Self {
        let mut draft = Draft::filled(id, most_useful(), Step::Kind);
        draft.kind = None;
        draft
    }

    /// A new one that starts as `rule`, at `step`.
    pub fn filled(id: usize, rule: Rule, step: Step) -> Self {
        let mut draft = Draft {
            id,
            original: None,
            step,
            kind: None,
            intel: hostiles(Near::AnyCharacter, 5),
            game: Game::default(),
            chat: Chat::default(),
            start: None,
            own_sound: false,
            rule: rule.clone(),
        };
        let kind = match rule.when {
            When::Intel(intel) => {
                draft.intel = intel;
                Kind::Intel
            }
            When::Game(game) => {
                draft.game = game;
                Kind::Game
            }
            When::Chat(chat) => {
                draft.chat = chat;
                Kind::Chat
            }
        };
        draft.kind = Some(kind);
        draft.start = Some(draft.chosen());
        draft
    }

    fn chosen(&self) -> Chosen {
        let mut does = self.rule.clone();
        if !self.own_sound {
            does.sound = None;
        }
        (
            self.intel.clone(),
            self.game.clone(),
            self.chat.clone(),
            does,
        )
    }

    /// Whether there's something to lose. Picking a kind is nothing yet.
    pub fn is_changed(&self) -> bool {
        Some(self.chosen()) != self.start
    }

    pub fn is_new(&self) -> bool {
        self.original.is_none()
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    /// Make it of that kind, and go on to its details.
    pub fn pick(&mut self, kind: Kind) {
        self.kind = Some(kind);
        self.step = Step::Details;
        self.suit_sound();
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// Whether `step` can be gone to: those before it are complete.
    pub fn reaches(&self, step: Step) -> bool {
        let before = Step::ALL.into_iter().filter(|s| *s < step);
        before.into_iter().all(|s| self.lacks(s).is_none())
    }

    pub fn go_to(&mut self, step: Step) {
        if self.reaches(step) {
            self.step = step;
        }
    }

    /// The step after the one that's shown, if there's one.
    pub fn next(&self) -> Option<Step> {
        match self.step {
            _ if !self.is_new() => None,
            Step::Kind => Some(Step::Details),
            Step::Details => Some(Step::Does),
            Step::Does => None,
        }
    }

    /// To the next step, if it can be reached. Never past the last.
    pub fn forward(&mut self) {
        if let Some(step) = self.next() {
            self.go_to(step);
        }
    }

    pub fn back(&mut self) {
        self.step = match self.step {
            Step::Kind | Step::Details => Step::Kind,
            Step::Does => Step::Details,
        };
    }

    /// The sound that suits what sets it off, unless one was picked.
    pub fn suit_sound(&mut self) {
        if !self.own_sound {
            self.rule.sound = Some(Sound::BuiltIn(suits(&self.rule().when)));
        }
    }

    pub fn set_sound(&mut self, sound: Option<Sound>) {
        self.own_sound = true;
        self.rule.sound = sound;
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
        let when = match self.kind.unwrap_or(Kind::Intel) {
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

    /// What keeps it from being saved, if anything.
    pub fn problem(&self) -> Option<&'static str> {
        Step::ALL.into_iter().find_map(|step| self.lacks(step))
    }

    /// What `step` still needs, if anything.
    pub fn lacks(&self, step: Step) -> Option<&'static str> {
        let rule = self.rule();
        match step {
            Step::Kind => self.kind.is_none().then_some("Pick what sets it off."),
            Step::Details => rule.when.problem(),
            Step::Does => {
                if let Some(Sound::File(path)) = &rule.sound {
                    if !path.is_absolute() {
                        return Some("Choose a file or type its whole path.");
                    }
                }
                let does = rule.popup || rule.desktop || rule.sound.is_some();
                (!does).then_some("Choose a notification or a sound.")
            }
        }
    }
}

/// The sound for what sets an alert off: the more it matters, the louder.
fn suits(when: &When) -> BuiltIn {
    match when {
        When::Intel(intel) => match intel.near {
            Near::AnyCharacter | Near::Character(_) => BuiltIn::Warning,
            Near::System(_) => BuiltIn::Pulse,
        },
        When::Game(game) => {
            let sounds = game.of.iter().map(|happening| match happening {
                Happening::Attacked | Happening::Scrambled => BuiltIn::Alarm,
                Happening::Decloaked | Happening::InCombat => BuiltIn::Warning,
                Happening::OutOfCharges | Happening::AsteroidDepleted => BuiltIn::Bell,
                Happening::CombatOver | Happening::Invited => BuiltIn::Chime,
            });
            let loudness = |s: &BuiltIn| BuiltIn::ALL.iter().position(|b| b == s);
            sounds.max_by_key(loudness).unwrap_or(BuiltIn::Chime)
        }
        When::Chat(_) => BuiltIn::Ping,
    }
}

fn hostiles(near: Near, to: u32) -> Intel {
    Intel {
        of: vec![Reported::Pilots, Reported::Ships, Reported::GateCamp],
        near,
        to,
        ..Default::default()
    }
}

fn suited(when: When) -> Rule {
    let sound = suits(&when);
    Rule::new(when, sound)
}

/// What to start from for a system on the map: hostiles reported there,
/// and only there.
pub fn hostiles_in(system: &str) -> Rule {
    suited(When::Intel(hostiles(Near::System(system.into()), 0)))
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
    suited(When::Intel(hostiles(Near::AnyCharacter, 5)))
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
    fn an_alert_for_a_system_can_be_saved_as_it_is() {
        let mut draft = Draft::filled(0, hostiles_in("HED-GP"), Step::Does);
        assert_eq!(draft.problem(), None);
        assert!(!draft.is_changed());
        assert_eq!(draft.rule(), hostiles_in("HED-GP"));
        assert_eq!(
            draft.rule().when.sentence(),
            "When any pilot, any ship or a gate camp is reported in HED-GP"
        );
        draft.intel.to = 2;
        assert!(draft.is_changed());
    }

    #[test]
    fn a_step_is_reached_once_those_before_are_complete() {
        let reached = |d: &Draft| Step::ALL.map(|s| d.reaches(s));
        let mut draft = Draft::blank(0);
        assert_eq!(reached(&draft), [true, false, false]);
        assert!(draft.problem().is_some() && !draft.is_changed());
        draft.go_to(Step::Does);
        assert_eq!(draft.step(), Step::Kind);
        // Hostiles near you are complete as they are.
        draft.pick(Kind::Intel);
        assert_eq!(draft.step(), Step::Details);
        assert_eq!(reached(&draft), [true; 3]);
        assert_eq!(draft.rule(), most_useful());
        draft.pick(Kind::Chat);
        assert_eq!(reached(&draft), [true, true, false]);
        assert!(!draft.is_changed(), "only a kind is picked");
        draft.chat.sender = Some("Ana Prime".into());
        draft.go_to(Step::Does);
        assert_eq!((draft.step(), draft.problem()), (Step::Does, None));
        // What the last step lacks is no matter of the one before.
        draft.set_sound(Some(Sound::File("horn.ogg".into())));
        assert!(draft.lacks(Step::Does).is_some());
        draft.back();
        assert_eq!(draft.step(), Step::Details);
        assert_eq!(draft.lacks(Step::Details), None);
        assert!(draft.reaches(Step::Does));
        draft.back();
        draft.back();
        assert_eq!(draft.step(), Step::Kind);
    }

    #[test]
    fn forward_goes_no_further_than_the_steps_do() {
        let mut d = Draft::blank(1);
        d.back();
        d.forward();
        assert_eq!(d.step(), Step::Kind, "nothing picked");
        // Nothing to look for yet.
        d.pick(Kind::Chat);
        d.forward();
        assert_eq!(d.step(), Step::Details);
        d.pick(Kind::Intel);
        for _ in 0..3 {
            d.forward();
        }
        assert_eq!(d.step(), Step::Does);
        for _ in 0..3 {
            d.back();
        }
        assert_eq!(d.step(), Step::Kind);
    }

    #[test]
    fn going_back_for_another_kind_loses_neither() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Intel);
        draft.intel.near = Near::System("HED-GP".into());
        draft.intel.pilots = vec!["Ana Prime".into()];
        let intel = draft.rule();
        draft.back();
        draft.pick(Kind::Game);
        draft.game.of = vec![Happening::Decloaked];
        draft.game.decloaked_not_by = vec!["Stargate".into()];
        let game = draft.rule();
        assert_ne!(intel.when, game.when);
        draft.back();
        assert_eq!(draft.kind(), Some(Kind::Game), "marked as picked");
        draft.pick(Kind::Intel);
        assert_eq!(draft.rule().when, intel.when);
        draft.back();
        draft.pick(Kind::Game);
        assert_eq!(draft.rule().when, game.when);
    }

    #[test]
    fn what_is_of_no_use_is_not_kept() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Game);
        draft.game.of = vec![Happening::Decloaked];
        draft.game.name = Some("Loki".into());
        let When::Game(game) = draft.rule().when else {
            panic!();
        };
        assert_eq!(game.name, None);
        draft.pick(Kind::Intel);
        draft.intel.near = Near::System(" hed-gp".into());
        let When::Intel(intel) = draft.rule().when else {
            panic!();
        };
        assert_eq!(intel.near, Near::System("HED-GP".into()));
        draft.does_mut().popup = false;
        assert_eq!(draft.problem(), None);
        draft.set_sound(None);
        assert!(draft.problem().is_some());
    }

    #[test]
    fn the_sound_follows_until_one_is_picked() {
        let built_in = |d: &Draft| match d.does().sound {
            Some(Sound::BuiltIn(sound)) => sound,
            _ => panic!("not one of ours"),
        };
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Intel);
        assert_eq!(built_in(&draft), BuiltIn::Warning);
        draft.intel.near = Near::System("HED-GP".into());
        draft.suit_sound();
        assert_eq!(built_in(&draft), BuiltIn::Pulse);
        draft.pick(Kind::Chat);
        assert_eq!(built_in(&draft), BuiltIn::Ping);
        draft.pick(Kind::Game);
        // The loudest of them.
        draft.game.of = vec![Happening::Scrambled, Happening::Invited];
        draft.suit_sound();
        assert_eq!(built_in(&draft), BuiltIn::Alarm);
        draft.set_sound(Some(Sound::BuiltIn(BuiltIn::Bell)));
        draft.pick(Kind::Chat);
        assert_eq!(built_in(&draft), BuiltIn::Bell);
        // A saved one keeps its own.
        let mut saved = most_useful();
        saved.sound = Some(Sound::BuiltIn(BuiltIn::Ping));
        let mut draft = Draft::change(0, saved.clone());
        draft.suit_sound();
        assert_eq!(draft.rule(), saved);
        assert!(!draft.is_changed());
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
        assert_eq!(Draft::filled(0, rule, Step::Details).problem(), None);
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
