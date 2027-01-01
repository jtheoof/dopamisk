//! A rule being written, and the changes to the rules in the config.
//! Without widgets.

pub use crate::alerts::kind::Kind;
use crate::alerts::rules::{
    AlertSettings, BuiltIn, Cause, Chat, Eve, Game, Happening, Intel, Mining, MiningEvent, Near,
    Reported, Rule, Sees, Sound, Sovereignty, Threat, TimerEvent, Watchers, When,
};
use crate::eve_data;
use crate::eve_notifications::kinds::{self, Group, Pick};
use crate::local_scan::Watch;
use crate::notify::Urgency;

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

/// The two sorts of alerts there are for threats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// The one with a page of its own: there's one at most.
    Tackled,
    /// Any of what's ticked.
    Any,
}

impl Sort {
    pub const ALL: [Sort; 2] = [Sort::Tackled, Sort::Any];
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
    /// Also where and whom for intel watchers: the same fields.
    pub intel: Intel,
    /// What intel watchers see, and which.
    pub watchers: Watchers,
    pub game: Game,
    pub mining: Mining,
    /// What of sovereignty timers: where is in `timers_near`.
    pub sovereignty: Sovereignty,
    /// Near whom, and how near: of no more is asked there.
    timers_near: Intel,
    pub chat: Chat,
    pub threat: Threat,
    /// Which sort of threat; none until it's chosen.
    pub sort: Option<Sort>,
    pub eve: Eve,
    /// The box that sets where they look is open over a client.
    pub boxed: bool,
    /// What it does; what sets it off is above.
    rule: Rule,
    /// The sound was picked, so it no longer follows what sets it off. The
    /// same for the urgency, and the pause.
    /// The sounds and volumes that were picked, by what sets it off. Kept
    /// for what isn't ticked any more, too.
    picked: Vec<(Cause, Picked)>,
    own_urgency: bool,
    own_pause: bool,
    /// What was chosen when it was opened.
    start: Option<Chosen>,
}

type Chosen = (
    Intel,
    Game,
    Chat,
    Threat,
    Eve,
    (Rule, Vec<(Cause, Picked)>),
    Watchers,
    Mining,
    (Sovereignty, Intel),
);

#[derive(Debug, Clone, Default, PartialEq)]
struct Picked {
    /// None: what suits it.
    sound: Option<Option<Sound>>,
    /// None: as loud as all alerts.
    volume: Option<u8>,
}

impl Draft {
    /// To change `rule`.
    pub fn change(id: usize, rule: Rule) -> Self {
        let mut draft = Draft::filled(id, rule.clone(), Step::Details);
        let causes = rule.when.causes().into_iter();
        draft.picked = causes
            .map(|cause| {
                let picked = Picked {
                    sound: Some(rule.sound_of(cause).cloned()),
                    volume: rule.volume_of(cause),
                };
                (cause, picked)
            })
            .collect();
        draft.original = Some(rule);
        draft.own_urgency = true;
        draft.own_pause = true;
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
            watchers: Watchers::default(),
            game: Game::default(),
            mining: Mining::default(),
            sovereignty: Sovereignty::default(),
            timers_near: Sovereignty::default().as_intel(),
            chat: Chat::default(),
            threat: Threat::default(),
            sort: None,
            eve: Eve::of(Pick::Group(Group::Attacked)),
            boxed: false,
            start: None,
            picked: Vec::new(),
            own_urgency: false,
            own_pause: false,
            rule: rule.clone(),
        };
        let kind = Kind::of(&rule.when);
        match rule.when {
            When::Intel(intel) => draft.intel = intel,
            When::Watchers(watchers) => {
                let intel = watchers.as_intel();
                let Intel {
                    near,
                    from,
                    to,
                    undocked,
                    pilots,
                    ship_classes,
                    ..
                } = intel;
                draft.intel = Intel {
                    near,
                    from,
                    to,
                    undocked,
                    pilots,
                    ship_classes,
                    ..draft.intel
                };
                draft.watchers = watchers;
            }
            When::Game(game) if kind == Kind::Threat => {
                draft.threat.happens = game;
                draft.sort = Some(Sort::Any);
            }
            When::Game(game) => draft.game = game,
            When::Chat(chat) => draft.chat = chat,
            When::Threat(threat) => {
                draft.threat = threat;
                draft.sort = Some(Sort::Any);
            }
            When::Eve(eve) => draft.eve = eve,
            When::Mining(mining) => draft.mining = mining,
            When::Sovereignty(sovereignty) => {
                draft.timers_near = sovereignty.as_intel();
                draft.sovereignty = sovereignty;
            }
        }
        draft.kind = Some(kind);
        draft.start = Some(draft.chosen());
        draft
    }

    fn chosen(&self) -> Chosen {
        let mut does = self.rule.clone();
        if !self.own_urgency {
            does.urgency = Urgency::Normal;
        }
        if !self.own_pause {
            does.repeat_secs = 0;
        }
        (
            self.intel.clone(),
            self.game.clone(),
            self.chat.clone(),
            self.threat.clone(),
            self.eve.clone(),
            (does, self.picked.clone()),
            self.watchers.clone(),
            self.mining.clone(),
            (self.sovereignty.clone(), self.timers_near.clone()),
        )
    }

    /// A new one of which nothing was chosen but what's seen.
    pub fn only_ticks(&self) -> bool {
        let mut chosen = self.chosen();
        if let Some((_, _, _, threat, ..)) = &self.start {
            chosen.3.of.clone_from(&threat.of);
            chosen.3.happens.of.clone_from(&threat.happens.of);
        }
        self.is_new() && Some(chosen) == self.start
    }

    /// What its alert watches.
    pub fn watches(&self) -> &[Watch] {
        match self.kind {
            Some(Kind::Threat) if !self.is_tackled() => &self.threat.of,
            _ => &[],
        }
    }

    /// Whether it's the alert that has a page of its own: that's where its form
    /// goes on.
    pub fn is_tackled(&self) -> bool {
        self.kind == Some(Kind::Threat) && self.sort == Some(Sort::Tackled)
    }

    /// Whether nothing sets it off yet: there's no sentence for it.
    pub fn is_open(&self) -> bool {
        let threat = &self.threat;
        self.kind == Some(Kind::Threat)
            && !self.is_tackled()
            && threat.of.is_empty()
            && threat.happens.of.is_empty()
    }

    /// Near whom it is, and how near: timers matter from farther away, so they
    /// have their own.
    pub fn place(&self) -> &Intel {
        match self.kind {
            Some(Kind::Sovereignty) => &self.timers_near,
            _ => &self.intel,
        }
    }

    pub fn place_mut(&mut self) -> &mut Intel {
        match self.kind {
            Some(Kind::Sovereignty) => &mut self.timers_near,
            _ => &mut self.intel,
        }
    }

    /// Whom one fights is asked in two places, and one answer is for both.
    pub fn both(&mut self, change: impl Fn(&mut Game)) {
        change(&mut self.game);
        change(&mut self.threat.happens);
    }

    /// Of what its alert asks for of the game logs.
    pub fn in_game(&self) -> &Game {
        match self.kind {
            Some(Kind::Threat) => &self.threat.happens,
            _ => &self.game,
        }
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
        self.suit();
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// Whether `step` can be gone to: those before it are complete.
    pub fn reaches(&self, step: Step) -> bool {
        let before = Step::ALL.into_iter().filter(|s| *s < step);
        let goes_on = step < Step::Does || !self.is_tackled();
        goes_on && before.into_iter().all(|s| self.lacks(s).is_none())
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

    /// What suits what sets it off, but for what was picked.
    pub fn suit(&mut self) {
        let when = self.rule().when;
        if !self.own_urgency {
            self.rule.urgency = when.usual_urgency();
        }
        if !self.own_pause {
            self.rule.repeat_secs = when.usual_pause();
        }
    }

    pub fn set_urgency(&mut self, urgency: Urgency) {
        self.own_urgency = true;
        self.rule.urgency = urgency;
    }

    pub fn set_pause(&mut self, secs: u32) {
        self.own_pause = true;
        self.rule.repeat_secs = secs;
    }

    pub fn set_sound(&mut self, cause: Cause, sound: Option<Sound>) {
        self.picked(cause).sound = Some(sound);
    }

    pub fn set_volume(&mut self, cause: Cause, volume: Option<u8>) {
        self.picked(cause).volume = volume;
    }

    fn picked(&mut self, cause: Cause) -> &mut Picked {
        let at = self.picked.iter().position(|(c, _)| *c == cause);
        let at = at.unwrap_or_else(|| {
            self.picked.push((cause, Picked::default()));
            self.picked.len() - 1
        });
        &mut self.picked[at].1
    }

    /// The sound and the volume for each that sets off `when`.
    fn cues(&self, when: &When) -> Vec<(Cause, Option<Sound>, Option<u8>)> {
        let cue = |cause: Cause| {
            let picked = self.picked.iter().find(|(c, _)| *c == cause);
            let Picked { sound, volume } = picked.map(|(_, p)| p.clone()).unwrap_or_default();
            // That it's over is nothing to hurry for.
            let quiet = cause == Cause::Sovereignty(TimerEvent::Over);
            let sound =
                sound.unwrap_or_else(|| (!quiet).then(|| Sound::BuiltIn(suits(cause, when))));
            (cause, sound, volume)
        };
        when.causes().into_iter().map(cue).collect()
    }

    /// What it does, but for its sounds: [`Draft::rule`] has those.
    pub fn does(&self) -> &Rule {
        &self.rule
    }

    pub fn does_mut(&mut self) -> &mut Rule {
        &mut self.rule
    }

    /// The rule as it's written now.
    pub fn rule(&self) -> Rule {
        let near = || {
            let mut near = self.place().near.clone();
            if let Near::System(name) = &mut near {
                let universe = eve_data::universe();
                if let Some(there) = universe.find(name.trim()) {
                    name.clone_from(&universe.systems[there].name);
                }
            }
            near
        };
        let when = match self.kind.unwrap_or(Kind::Intel) {
            Kind::Intel => When::Intel(Intel {
                near: near(),
                ..self.intel.clone()
            }),
            Kind::Watchers => {
                let intel = &self.intel;
                // In their order, whichever they were ticked in.
                let of = Sees::ALL.into_iter();
                let of = of.filter(|s| self.watchers.of.contains(s)).collect();
                When::Watchers(Watchers {
                    of,
                    near: near(),
                    from: intel.from,
                    to: intel.to,
                    // Not asked yet for what watchers see.
                    undocked: false,
                    pilots: intel.pilots.clone(),
                    ship_classes: intel.ship_classes.clone(),
                    ..self.watchers.clone()
                })
            }
            Kind::Game => When::Game(tidied(&self.game)),
            Kind::Mining => When::Mining(self.mining.clone().tidied()),
            Kind::Sovereignty => {
                let of = TimerEvent::ALL.into_iter();
                let of = of.filter(|e| self.sovereignty.of.contains(e)).collect();
                When::Sovereignty(Sovereignty {
                    of,
                    near: near(),
                    from: self.timers_near.from,
                    to: self.timers_near.to,
                    ..self.sovereignty.clone()
                })
            }
            Kind::Chat => When::Chat(self.chat.clone()),
            // In whichever order they were ticked.
            Kind::Threat => {
                let of = Watch::ALL.into_iter();
                let of = of.filter(|w| self.threat.of.contains(w)).collect();
                // Without a notification they'd have nowhere to show.
                let names = self.threat.names && self.rule.popup && !self.threat.of.is_empty();
                let mut happens = tidied(&self.threat.happens);
                let place = |h: &Happening| Happening::THREATS.iter().position(|t| t == h);
                happens.of.sort_by_key(place);
                let no_rats = self.threat.no_rats && self.threat.of.contains(&Watch::Grid);
                When::Threat(Threat {
                    of,
                    names,
                    no_rats,
                    happens,
                })
            }
            Kind::Eve => {
                let of = Group::ALL.into_iter();
                let of = of.filter(|g| self.eve.of.contains(g)).collect();
                let mut types = self.eve.types.clone();
                types.sort_by_key(|name| kinds::KINDS.iter().position(|k| k.name == name));
                When::Eve(Eve { of, types })
            }
        };
        let mut rule = self.rule.clone();
        rule.set_cues(&self.cues(&when));
        Rule { when, ..rule }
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
            // Going on would close it, and lose what was set.
            Step::Details if self.boxed => Some("Press Apply Region or Close the Box first."),
            Step::Details if self.is_tackled() => None,
            Step::Details => rule.when.problem(),
            Step::Does => {
                let whole = |cause: &Cause| match rule.sound_of(*cause) {
                    Some(Sound::File(path)) => path.is_absolute(),
                    _ => true,
                };
                if !rule.when.causes().iter().all(whole) {
                    return Some("Choose a file or type its whole path.");
                }
                (!rule.does_something()).then_some("Choose a notification or a sound.")
            }
        }
    }
}

/// What isn't asked about isn't kept.
fn tidied(game: &Game) -> Game {
    let mut game = game.clone();
    if !game.of.iter().any(|h| h.is_combat()) {
        (game.name, game.only_players) = (None, false);
    }
    if !game.of.contains(&Happening::Decloaked) {
        game.decloaked_not_by.clear();
    }
    game
}

/// The sound for what sets an alert off: the more it matters, the louder.
fn suits(cause: Cause, when: &When) -> BuiltIn {
    match cause {
        Cause::Any => suits_all(when),
        Cause::Game(what) => match what {
            Happening::Attacked | Happening::Scrambled => BuiltIn::Alarm,
            Happening::Decloaked | Happening::InCombat => BuiltIn::Warning,
            Happening::OutOfCharges | Happening::AsteroidDepleted => BuiltIn::Bell,
            Happening::CombatOver | Happening::Invited => BuiltIn::Chime,
        },
        Cause::Threat(_) => BuiltIn::Warning,
        Cause::Mining(what) => match what {
            MiningEvent::NearlyFull | MiningEvent::Every => BuiltIn::Rise,
            MiningEvent::CrystalDestroyed => BuiltIn::Crystal,
            MiningEvent::AsteroidDepleted => BuiltIn::Bell,
        },
        Cause::Sovereignty(what) => match what {
            TimerEvent::New => BuiltIn::TwoNotes,
            TimerEvent::BeforeStart => BuiltIn::Rise,
            TimerEvent::NearlyDecided => BuiltIn::Warning,
            TimerEvent::Over => BuiltIn::Chime,
        },
    }
}

/// The same for those with one sound.
fn suits_all(when: &When) -> BuiltIn {
    match when {
        When::Intel(Intel { near, .. }) | When::Watchers(Watchers { near, .. }) => match near {
            Near::AnyCharacter | Near::Character(_) => BuiltIn::Warning,
            Near::System(_) => BuiltIn::Pulse,
        },
        When::Chat(_) => BuiltIn::Ping,
        When::Eve(eve) => {
            let sounds = eve.groups().map(|group| match group {
                Group::Attacked | Group::Sovereignty => BuiltIn::Warning,
                Group::RunningLow | Group::Wars => BuiltIn::Bell,
                _ => BuiltIn::Chime,
            });
            loudest(sounds)
        }
        // Those have nothing ticked yet.
        When::Game(_) | When::Mining(_) | When::Threat(_) | When::Sovereignty(_) => BuiltIn::Chime,
    }
}

fn loudest(sounds: impl Iterator<Item = BuiltIn>) -> BuiltIn {
    let loudness = |s: &BuiltIn| BuiltIn::ALL.iter().position(|b| b == s);
    sounds.max_by_key(loudness).unwrap_or(BuiltIn::Chime)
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
    let sound = suits(when.causes()[0], &when);
    Rule::new(when, sound)
}

/// What to start from for a system on the map: hostiles reported there,
/// and only there.
pub fn hostiles_in(system: &str) -> Rule {
    suited(When::Intel(hostiles(Near::System(system.into()), 0)))
}

/// What to start from for what `watch` sees.
pub fn threat(watch: Watch) -> Rule {
    suited(When::Threat(Threat {
        of: vec![watch],
        ..Default::default()
    }))
}

/// What to start from for something EVE notifies of.
pub fn eve(pick: Pick) -> Rule {
    suited(When::Eve(Eve::of(pick)))
}

/// An alert that covers some of what `draft` would be for: which. It's on, or
/// only its kind is off.
pub fn already<'a>(settings: &'a AlertSettings, draft: &Draft) -> Option<(&'a Rule, Vec<Watch>)> {
    let others = |r: &&Rule| !draft.original.as_ref().is_some_and(|o| o.same(r));
    let covers = |r: &'a Rule| {
        let When::Threat(its) = &r.when else {
            return None;
        };
        let both = |w: &Watch| its.of.contains(w) && draft.watches().contains(w);
        let both: Vec<Watch> = Watch::ALL.into_iter().filter(both).collect();
        (!both.is_empty()).then_some((r, both))
    };
    let on = settings.rules.iter().filter(|r| settings.is_on_itself(r));
    on.filter(others).find_map(covers)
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
        // Switched on or off in the list since the form was opened.
        Some(place) => {
            let enabled = settings.rules[place].enabled;
            settings.rules[place] = Rule {
                enabled,
                ..rule.clone()
            };
        }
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
    fn an_alert_for_threats() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Threat);
        assert!(draft.is_open() && !draft.reaches(Step::Does));
        assert!(draft.lacks(Step::Details).is_some() && !draft.is_changed());
        let mut draft = Draft::filled(0, threat(Watch::Local), Step::Details);
        assert_eq!(draft.rule(), threat(Watch::Local));
        assert!(draft.reaches(Step::Does) && !draft.is_changed());
        // The usual of each kind, back and forth.
        let usual = |d: &Draft| (d.does().repeat_secs, d.does().urgency);
        assert_eq!(usual(&draft), (0, Urgency::Critical));
        draft.pick(Kind::Intel);
        assert_eq!(usual(&draft), (60, Urgency::Normal));
        assert!(!draft.is_changed() && draft.watches().is_empty());
        draft.set_pause(30);
        draft.pick(Kind::Threat);
        assert_eq!(usual(&draft), (30, Urgency::Critical));
        // With the box open there's no going on, only back.
        draft.boxed = true;
        assert!(!draft.reaches(Step::Does) && draft.problem().is_some());
        draft.boxed = false;
        draft.threat.of = vec![Watch::Grid, Watch::Local];
        let When::Threat(made) = draft.rule().when else {
            panic!("{:?}", draft.rule());
        };
        assert_eq!(made.of, Watch::ALL);
        draft.threat.of.clear();
        assert!(!draft.reaches(Step::Does));
        // Names are sent to others: it's a change, to be saved.
        let mut draft = Draft::filled(0, threat(Watch::Local), Step::Details);
        draft.threat.of.push(Watch::Grid);
        assert!(draft.is_changed() && draft.only_ticks());
        draft.threat.names = true;
        assert!(draft.is_changed() && !draft.only_ticks());
        assert!(draft.rule().looks_up());
        // Kept in the form, to go back and forth, but not in the alert.
        draft.does_mut().popup = false;
        let with_names = |d: &Draft| matches!(d.rule().when, When::Threat(t) if t.names);
        assert!(!with_names(&draft));
        draft.does_mut().popup = true;
        assert!(with_names(&draft));
    }

    #[test]
    fn tackled_goes_on_elsewhere() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Threat);
        draft.threat.of = vec![Watch::Local];
        draft.sort = Some(Sort::Tackled);
        assert_eq!(draft.lacks(Step::Details), None);
        assert!(!draft.reaches(Step::Does) && draft.watches().is_empty());
        assert!(!draft.is_open());
        draft.forward();
        assert_eq!(draft.step(), Step::Details);
        // What was ticked is still there.
        draft.sort = Some(Sort::Any);
        assert!(draft.reaches(Step::Does));
        assert_eq!(draft.watches(), [Watch::Local]);
        draft.threat.happens.of = vec![Happening::Attacked];
        draft.both(|g| g.only_players = true);
        draft.suit();
        assert_eq!(draft.does().repeat_secs, 60);
        assert_eq!(
            draft.rule().when.sentence(),
            "When one of your characters is attacked by a player, or a hostile shows up in Local"
        );
    }

    #[test]
    fn alerts_from_before_open_where_they_belong() {
        let game = |of: &[Happening]| {
            let mut rule = Rule::new(
                When::Game(Game {
                    of: of.to_vec(),
                    name: Some("Loki".into()),
                    ..Default::default()
                }),
                BuiltIn::Bell,
            );
            rule.repeat_secs = 0;
            rule
        };
        use Happening::*;
        // Threats alone: the same alert, but for its place.
        let old = game(&[Scrambled, Attacked]);
        let draft = Draft::change(0, old.clone());
        assert_eq!(draft.kind(), Some(Kind::Threat));
        assert!(!draft.is_changed());
        let made = draft.rule();
        assert_eq!(made.when.sentence(), old.when.sentence());
        assert_eq!(made.then(), old.then());
        assert_eq!((made.pause_in_game(), made.urgency), (0, old.urgency));
        // Both sorts stay together.
        let old = game(&[Attacked, CombatOver]);
        let draft = Draft::change(0, old.clone());
        assert_eq!((draft.kind(), draft.rule()), (Some(Kind::Game), old));
    }

    #[test]
    fn an_alert_for_what_eve_notifies_of() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Eve);
        assert!(draft.reaches(Step::Does) && !draft.is_changed());
        let does = |d: &Draft| (d.does().repeat_secs, d.does().urgency);
        assert_eq!(does(&draft), (3600, Urgency::Critical));
        // In the order of the list, whichever was ticked first.
        draft.eve.of.insert(0, Group::Wars);
        let made = draft.rule();
        let When::Eve(eve) = &made.when else {
            panic!("{made:?}");
        };
        assert_eq!(eve.of, [Group::Attacked, Group::Wars]);
        // As it was made, opened again.
        let again = Draft::filled(0, made.clone(), Step::Details);
        assert_eq!((again.kind(), again.rule()), (Some(Kind::Eve), made));
        // Less urgent news is told less urgently.
        draft.eve.of = vec![Group::Wars];
        draft.suit();
        assert_eq!(does(&draft), (3600, Urgency::Normal));
        draft.eve.of.clear();
        assert!(!draft.reaches(Step::Does) && draft.problem().is_some());
        // Single types, in the order of the list.
        let fuel = Pick::within(Group::RunningLow);
        draft.eve.put(fuel[1], true);
        draft.eve.put(fuel[0], true);
        let When::Eve(eve) = draft.rule().when else {
            panic!("another kind");
        };
        assert_eq!(eve.types[0], "StructureFuelAlert");
        assert!(draft.reaches(Step::Does) && eve.of.is_empty());
        let made = super::eve(fuel[0]);
        assert_eq!((made.repeat_secs, made.urgency), (3600, Urgency::Normal));
    }

    #[test]
    fn an_alert_for_intel_watchers() {
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Watchers);
        assert!(draft.reaches(Step::Does) && !draft.is_changed());
        // Where and who are the fields intel has.
        draft.intel.near = Near::System(" hed-gp".into());
        draft.intel.to = 2;
        draft.intel.pilots = vec!["Ana Prime".into()];
        draft.intel.undocked = true;
        draft.watchers.of = vec![Sees::Blind, Sees::Hostiles];
        let made = draft.rule();
        let When::Watchers(watchers) = &made.when else {
            panic!("{made:?}");
        };
        assert_eq!(watchers.near, Near::System("HED-GP".into()));
        assert_eq!((watchers.to, watchers.undocked), (2, false));
        assert_eq!(watchers.pilots, ["Ana Prime"]);
        assert_eq!(watchers.of, [Sees::Hostiles, Sees::Blind]);
        let again = Draft::filled(0, made.clone(), Step::Details);
        assert_eq!((again.kind(), again.rule()), (Some(Kind::Watchers), made));
        assert_eq!(again.intel.to, 2);
        // Near a system, it sounds as intel does.
        assert_eq!(draft.rule().sound, Some(Sound::BuiltIn(BuiltIn::Pulse)));
        draft.watchers.of.clear();
        assert!(!draft.reaches(Step::Does));
    }

    #[test]
    fn one_that_covers_it_already() {
        let mut settings = AlertSettings::default();
        let draft = Draft::filled(0, threat(Watch::Local), Step::Details);
        assert_eq!(already(&settings, &draft), None);
        settings.rules = vec![threat(Watch::Grid), threat(Watch::Local)];
        let found = already(&settings, &draft);
        assert_eq!(found, Some((&settings.rules[1], vec![Watch::Local])));
        let changed = Draft::change(0, settings.rules[1].clone());
        assert_eq!(already(&settings, &changed), None);
        settings.rules[1].enabled = false;
        assert_eq!(already(&settings, &draft), None);
        let chat = Draft::filled(0, most_useful(), Step::Details);
        settings.rules[1].enabled = true;
        assert_eq!(already(&settings, &chat), None);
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
        draft.set_sound(Cause::Any, Some(Sound::File("horn.ogg".into())));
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
        draft.both(|g| (g.name, g.only_players) = (Some("Loki".into()), true));
        let When::Game(game) = draft.rule().when else {
            panic!();
        };
        assert_eq!((game.name, game.only_players), (None, false));
        draft.pick(Kind::Intel);
        draft.intel.near = Near::System(" hed-gp".into());
        let When::Intel(intel) = draft.rule().when else {
            panic!();
        };
        assert_eq!(intel.near, Near::System("HED-GP".into()));
        draft.does_mut().popup = false;
        assert_eq!(draft.problem(), None);
        draft.set_sound(Cause::Any, None);
        assert!(draft.problem().is_some());
    }

    #[test]
    fn the_sounds_follow_until_one_is_picked() {
        let sounds = |d: &Draft| {
            let rule = d.rule();
            let of = |cause: Cause| match rule.sound_of(cause) {
                Some(Sound::BuiltIn(sound)) => Some(*sound),
                Some(Sound::File(_)) => panic!("not one of ours"),
                None => None,
            };
            rule.when.causes().into_iter().map(of).collect::<Vec<_>>()
        };
        let mut draft = Draft::blank(0);
        draft.pick(Kind::Intel);
        assert_eq!(sounds(&draft), [Some(BuiltIn::Warning)]);
        draft.intel.near = Near::System("HED-GP".into());
        assert_eq!(sounds(&draft), [Some(BuiltIn::Pulse)]);
        draft.pick(Kind::Chat);
        assert_eq!(sounds(&draft), [Some(BuiltIn::Ping)]);
        draft.set_sound(Cause::Any, Some(Sound::BuiltIn(BuiltIn::Bell)));
        draft.pick(Kind::Intel);
        assert_eq!(sounds(&draft), [Some(BuiltIn::Bell)]);
        // Each its own.
        draft.pick(Kind::Mining);
        draft.mining.of = vec![MiningEvent::CrystalDestroyed, MiningEvent::NearlyFull];
        let [hold, crystal] = [Some(BuiltIn::Rise), Some(BuiltIn::Crystal)];
        assert_eq!(sounds(&draft), [hold, crystal]);
        let cause = Cause::Mining(MiningEvent::CrystalDestroyed);
        draft.set_sound(cause, None);
        draft.set_volume(Cause::Mining(MiningEvent::NearlyFull), Some(30));
        assert_eq!(sounds(&draft), [hold, None]);
        assert_eq!(draft.rule().volume, Some(30));
        // Unticked and ticked again, it's as it was.
        draft.mining.of.remove(0);
        assert_eq!(sounds(&draft), [hold]);
        draft.mining.of.push(MiningEvent::CrystalDestroyed);
        assert_eq!(sounds(&draft), [hold, None]);
        // Saved ones keep theirs.
        let saved = draft.rule();
        let mut draft = Draft::change(0, saved.clone());
        draft.suit();
        assert_eq!(draft.rule(), saved);
        assert!(!draft.is_changed());
        draft.set_volume(cause, Some(5));
        assert!(draft.is_changed());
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
        // What the list says since its form was opened stays.
        keep(&mut settings, Some(&rule(1)), &rule(5));
        assert!(!settings.rules[0].enabled);
        switch(&mut settings, &rule(5), true);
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
