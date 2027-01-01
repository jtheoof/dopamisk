//! A rule: when this happens, do that. How it's kept in config.toml, and
//! how it reads as a sentence.

use super::installed;
use super::kind::Kind;
use crate::eve_notifications::kinds::{self, Group, Pick};
use crate::local_scan::Watch;
use crate::notifications::reason;
use crate::notify::Urgency;
pub use crate::sovereignty::timer::TimerEvent;
use crate::tackled::Tackled;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;

/// `[alerts]` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct AlertSettings {
    /// How loud the sounds are that have no volume of their own, 0 to 100.
    pub volume: u8,
    /// The groups switched off, by name.
    pub groups_off: Vec<String>,
    /// The kinds switched off, by [`Kind::key`]. One from a later version
    /// stays there.
    pub kinds_off: Vec<String>,
    /// `[alerts.popup]`.
    pub popup: PopupSettings,
    /// `[alerts.tackled]`: the one there's from the start.
    pub tackled: Tackled,
    /// `[alerts.good_news]`.
    pub good_news: GoodNews,
    /// `[[alerts.rules]]`.
    pub rules: Vec<Rule>,
    /// Those there that make no sense, from a typo or a later version.
    /// They're kept, to be written back as they are.
    pub unread: Vec<toml::Value>,
}

/// [`AlertSettings`] as it's written. Rules are written by hand, too: one
/// that can't be read must not keep the whole config from being.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Written {
    volume: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups_off: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    kinds_off: Vec<String>,
    popup: PopupSettings,
    #[serde(skip_serializing_if = "Tackled::is_untouched")]
    tackled: Tackled,
    #[serde(skip_serializing_if = "GoodNews::is_untouched")]
    good_news: GoodNews,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rules: Vec<WrittenRule>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenRule {
    Read(Box<Rule>),
    Unread(toml::Value),
}

impl Default for Written {
    fn default() -> Self {
        AlertSettings::default().into()
    }
}

impl From<Written> for AlertSettings {
    fn from(written: Written) -> Self {
        let mut settings = AlertSettings {
            volume: written.volume.min(100) as u8,
            groups_off: written.groups_off,
            kinds_off: written.kinds_off,
            popup: written.popup,
            tackled: written.tackled,
            good_news: written.good_news,
            rules: Vec::new(),
            unread: Vec::new(),
        };
        for rule in written.rules {
            match rule {
                WrittenRule::Read(rule) => settings.rules.push(*rule),
                WrittenRule::Unread(value) => settings.unread.push(value),
            }
        }
        settings
    }
}

impl From<AlertSettings> for Written {
    fn from(settings: AlertSettings) -> Self {
        let rules = settings.rules.into_iter();
        let rules = rules.map(|rule| WrittenRule::Read(Box::new(rule)));
        let unread = settings.unread.into_iter().map(WrittenRule::Unread);
        Written {
            volume: settings.volume.into(),
            groups_off: settings.groups_off,
            kinds_off: settings.kinds_off,
            popup: settings.popup,
            tackled: settings.tackled,
            good_news: settings.good_news,
            rules: rules.chain(unread).collect(),
        }
    }
}

/// What's wrong with a rule that can't be read, on a line.
pub fn unread_because(rule: &toml::Value) -> String {
    match rule.clone().try_into::<Rule>() {
        Ok(_) => String::new(),
        Err(e) => e.message().lines().next().unwrap_or_default().to_string(),
    }
}

impl Default for AlertSettings {
    fn default() -> Self {
        AlertSettings {
            volume: 70,
            groups_off: Vec::new(),
            kinds_off: Vec::new(),
            popup: PopupSettings::default(),
            tackled: Tackled::default(),
            good_news: GoodNews::default(),
            rules: Vec::new(),
            unread: Vec::new(),
        }
    }
}

/// `[alerts.good_news]` table: how what an alert told of is said to be over,
/// a system clear again or one of my characters away. Only for alerts that
/// have the like of it themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoodNews {
    /// A notification, ours and the desktop's.
    pub show: bool,
    /// Off, with `false` in the file.
    #[serde(with = "good_or_off")]
    pub sound: Option<Sound>,
    /// Unset, as loud as all alerts.
    #[serde(
        deserialize_with = "loud::one",
        skip_serializing_if = "Option::is_none"
    )]
    pub volume: Option<u8>,
}

impl Default for GoodNews {
    fn default() -> Self {
        GoodNews {
            show: true,
            sound: Some(Sound::BuiltIn(BuiltIn::TwoNotes)),
            volume: None,
        }
    }
}

impl GoodNews {
    pub fn cue(&self) -> Option<Cue> {
        Cue::of(self.sound.clone(), self.volume)
    }

    pub fn is_untouched(&self) -> bool {
        *self == GoodNews::default()
    }
}

/// Volumes, 0 to 100 whatever the file says.
pub mod loud {
    use serde::{Deserialize, Deserializer};
    use std::collections::BTreeMap;

    fn within(volume: u32) -> u8 {
        volume.min(100) as u8
    }

    pub fn one<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
        Ok(Option::<u32>::deserialize(d)?.map(within))
    }

    pub fn each<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u8>, D::Error> {
        let all = BTreeMap::<String, u32>::deserialize(d)?.into_iter();
        Ok(all.map(|(key, volume)| (key, within(volume))).collect())
    }
}

/// A sound, or `false` for none.
mod good_or_off {
    use super::{GoodNews, Sound};
    pub use crate::tackled::settings::or_off::serialize;
    use serde::Deserializer;

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Sound>, D::Error> {
        crate::tackled::settings::or_off::read(d, GoodNews::default().sound)
    }
}

/// `[alerts.popup]` table: our own notification, over the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupSettings {
    /// The monitor's connector ("DP-1"). Unset, the one EVE is on (see
    /// `crate::eve_monitor`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    pub spot: Spot,
    /// How far from the left or right edge, and from the top or bottom
    /// one, in logical pixels.
    pub side: u32,
    pub edge: u32,
    /// How long it stays.
    pub secs: u32,
}

impl Default for PopupSettings {
    fn default() -> Self {
        PopupSettings {
            screen: None,
            spot: Spot::TopRight,
            side: 24,
            edge: 80,
            secs: 10,
        }
    }
}

/// Where on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Spot {
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Spot {
    pub const ALL: [Spot; 6] = [
        Spot::TopLeft,
        Spot::Top,
        Spot::TopRight,
        Spot::BottomLeft,
        Spot::Bottom,
        Spot::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Spot::TopLeft => "Top Left",
            Spot::Top => "Top",
            Spot::TopRight => "Top Right",
            Spot::BottomLeft => "Bottom Left",
            Spot::Bottom => "Bottom",
            Spot::BottomRight => "Bottom Right",
        }
    }

    pub fn is_bottom(self) -> bool {
        matches!(self, Spot::BottomLeft | Spot::Bottom | Spot::BottomRight)
    }

    /// In the middle, it has no side to be far from.
    pub fn is_centered(self) -> bool {
        matches!(self, Spot::Top | Spot::Bottom)
    }
}

impl AlertSettings {
    /// Whether a rule counts: it's on, and so are its kind and its group.
    pub fn is_on(&self, rule: &Rule) -> bool {
        self.is_on_itself(rule) && self.is_kind_on(Kind::of(&rule.when))
    }

    /// Whether it would count with its kind on.
    pub fn is_on_itself(&self, rule: &Rule) -> bool {
        let off = |group: &String| self.groups_off.contains(group);
        rule.enabled && !rule.group.as_ref().is_some_and(off)
    }

    /// Whether Tackled counts, which is no rule: it's on, and so are threats.
    pub fn is_tackled_on(&self) -> bool {
        self.tackled.on && self.is_kind_on(Kind::Threat)
    }

    pub fn is_kind_on(&self, kind: Kind) -> bool {
        !self.kinds_off.iter().any(|off| off == kind.key())
    }

    /// Switch all alerts of a kind on or off. Each keeps its own switch.
    pub fn switch_kind(&mut self, kind: Kind, on: bool) {
        self.kinds_off.retain(|off| off != kind.key());
        if !on {
            self.kinds_off.push(kind.key().to_string());
        }
    }

    /// The rules that count.
    pub fn active(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| self.is_on(r))
    }

    /// The rules that count for who mines.
    pub fn mining(&self) -> impl Iterator<Item = (&Rule, &Mining)> {
        self.active().filter_map(|r| match &r.when {
            When::Mining(mining) => Some((r, mining)),
            _ => None,
        })
    }

    /// From how many percent on a hold is nearly full, if an alert asks.
    pub fn nearly_full(&self) -> Option<u32> {
        self.mining().filter_map(|(_, m)| m.nearly_full()).min()
    }

    /// The rules that count for what `watch` sees.
    pub fn threats(&self, watch: Watch) -> impl Iterator<Item = &Rule> {
        self.active()
            .filter(move |r| matches!(&r.when, When::Threat(t) if t.of.contains(&watch)))
    }

    /// The rule for all of `pick`, of what EVE notifies of: it counts, or would
    /// with its kind on.
    pub fn for_eve(&self, pick: Pick) -> Option<&Rule> {
        (self.rules.iter().filter(|r| self.is_on_itself(r)))
            .find(|r| matches!(&r.when, When::Eve(eve) if eve.how_much(pick) == Some(true)))
    }

    /// The rule that a notification says it's because of, unless it was
    /// changed or removed since.
    pub fn rule_for(&self, because: &[String]) -> Option<&Rule> {
        let says = |rule: &&Rule| because.contains(&reason(&rule.when.sentence()));
        self.rules.iter().find(says)
    }

    /// The groups there are, in the order of their first rules.
    pub fn groups(&self) -> Vec<&str> {
        let mut groups: Vec<&str> = Vec::new();
        for group in self.rules.iter().filter_map(|r| r.group.as_deref()) {
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        groups
    }
}

/// A rule has no name nor number: it's told from the others by what it
/// says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Rules of the same group are switched on and off together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Show a notification of our own, over the game.
    #[serde(default)]
    pub popup: bool,
    /// Send one to the desktop.
    #[serde(default)]
    pub desktop: bool,
    /// How urgent that one is.
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub urgency: Urgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Sound>,
    /// How loud that is, 0 to 100. Unset, as loud as all alerts.
    #[serde(
        default,
        deserialize_with = "loud::one",
        skip_serializing_if = "Option::is_none"
    )]
    pub volume: Option<u8>,
    /// For how long it isn't repeated, in seconds; 0 to alert each time.
    #[serde(default = "a_minute")]
    pub repeat_secs: u32,
    /// `[alerts.rules.sounds]`: by what sets it off ([`Cause::key`]), where
    /// that has another sound than `sound`, or none, with `false`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, OrOff>,
    /// `[alerts.rules.volumes]`: the same for `volume`.
    #[serde(
        default,
        deserialize_with = "loud::each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub volumes: BTreeMap<String, u8>,
    pub when: When,
}

/// A sound, or `false` for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrOff(#[serde(with = "crate::tackled::settings::or_off")] pub Option<Sound>);

/// A sound, and how loud it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub sound: Sound,
    /// 0 to 100. None: as loud as all alerts.
    pub volume: Option<u8>,
}

impl Cue {
    pub fn of(sound: Option<Sound>, volume: Option<u8>) -> Option<Cue> {
        sound.map(|sound| Cue { sound, volume })
    }

    /// 0 to 100, where all alerts are as loud as `shared`.
    pub fn loud(&self, shared: u8) -> u8 {
        self.volume.unwrap_or(shared)
    }

    pub fn is_heard(&self, shared: u8) -> bool {
        self.loud(shared) > 0
    }
}

impl From<BuiltIn> for Cue {
    fn from(sound: BuiltIn) -> Self {
        Cue {
            sound: Sound::BuiltIn(sound),
            volume: None,
        }
    }
}

/// What sets an alert off, of those that can have a sound each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// All that sets off one that has a single sound.
    Any,
    Game(Happening),
    Threat(Watch),
    Mining(MiningEvent),
    Sovereignty(TimerEvent),
}

impl Cause {
    /// As the alert's `of` has it in the file.
    fn key(self) -> String {
        let value = match self {
            Cause::Any => return String::new(),
            Cause::Game(what) => toml::Value::try_from(what),
            Cause::Threat(what) => toml::Value::try_from(what),
            Cause::Mining(what) => toml::Value::try_from(what),
            Cause::Sovereignty(what) => toml::Value::try_from(what),
        };
        let value = value.ok();
        value
            .and_then(|v| v.as_str().map(Into::into))
            .unwrap_or_default()
    }

    /// In Title Case, for the row of its sound.
    pub fn label(self) -> &'static str {
        match self {
            Cause::Any => "Sound",
            // Its room is narrow.
            Cause::Game(Happening::Invited) => "Invited",
            Cause::Game(what) => what.label(),
            Cause::Threat(Watch::Local) => "Hostile in Local",
            Cause::Threat(Watch::Grid) => "New on the Overview",
            Cause::Mining(MiningEvent::NearlyFull) => "Hold Nearly Full",
            Cause::Mining(MiningEvent::Every) => "Minutes of Mining",
            Cause::Mining(MiningEvent::CrystalDestroyed) => "Crystal Destroyed",
            Cause::Mining(MiningEvent::AsteroidDepleted) => "Asteroid Depleted",
            Cause::Sovereignty(what) => what.label(),
        }
    }
}

impl When {
    /// What sets it off, for a sound each. Never empty: intel, a chat and what
    /// EVE notifies of have one for all.
    pub fn causes(&self) -> Vec<Cause> {
        let game = |of: &[Happening]| {
            let mut all = of.to_vec();
            all.sort_by_key(|h| *h as u8);
            all.dedup();
            all.into_iter().map(Cause::Game).collect::<Vec<Cause>>()
        };
        let causes = match self {
            When::Game(g) => game(&g.of),
            When::Threat(t) => {
                let seen = Watch::ALL.into_iter().filter(|w| t.of.contains(w));
                let happens = game(&t.happens.of).into_iter();
                happens.chain(seen.map(Cause::Threat)).collect()
            }
            When::Mining(m) => {
                let all = MiningEvent::ALL.into_iter().filter(|e| m.of.contains(e));
                all.map(Cause::Mining).collect()
            }
            When::Sovereignty(s) => {
                let all = TimerEvent::ALL.into_iter().filter(|e| s.of.contains(e));
                all.map(Cause::Sovereignty).collect()
            }
            When::Intel(_) | When::Watchers(_) | When::Chat(_) | When::Eve(_) => Vec::new(),
        };
        match causes.is_empty() {
            true => vec![Cause::Any],
            false => causes,
        }
    }
}

fn normal() -> Urgency {
    Urgency::Normal
}

fn is_normal(urgency: &Urgency) -> bool {
    *urgency == Urgency::Normal
}

fn yes() -> bool {
    true
}

fn a_minute() -> u32 {
    60
}

impl Rule {
    pub fn does_something(&self) -> bool {
        self.popup || self.desktop || self.has_sound()
    }

    pub fn has_sound(&self) -> bool {
        let mut causes = self.when.causes().into_iter();
        causes.any(|cause| self.sound_of(cause).is_some())
    }

    /// The sound for `cause`, which is one of its own.
    pub fn sound_of(&self, cause: Cause) -> Option<&Sound> {
        match self.sounds.get(&cause.key()) {
            Some(OrOff(own)) => own.as_ref(),
            None => self.sound.as_ref(),
        }
    }

    pub fn volume_of(&self, cause: Cause) -> Option<u8> {
        self.volumes.get(&cause.key()).copied().or(self.volume)
    }

    /// What it plays for the first of `causes` that sets it off.
    pub fn cue(&self, causes: &[Cause]) -> Option<Cue> {
        let own = self.when.causes();
        let cause = causes.iter().find(|c| own.contains(c));
        let cause = *cause.unwrap_or(&own[0]);
        Cue::of(self.sound_of(cause).cloned(), self.volume_of(cause))
    }

    /// Each of all that sets it off with its sound, and its volume if it has
    /// its own. An older Dopamisk only knows `sound`.
    pub fn set_cues(&mut self, cues: &[(Cause, Option<Sound>, Option<u8>)]) {
        self.sound = cues.iter().find_map(|(_, sound, _)| sound.clone());
        let others = cues.iter().filter(|(_, sound, _)| *sound != self.sound);
        self.sounds = others
            .map(|(cause, sound, _)| (cause.key(), OrOff(sound.clone())))
            .collect();
        // A volume of no sound is of no use.
        let loud = || cues.iter().filter(|(_, sound, _)| sound.is_some());
        let first = loud().next().and_then(|(.., volume)| *volume);
        let all = loud().all(|(.., volume)| *volume == first);
        self.volume = first.filter(|_| all);
        let own = loud().filter(|_| !all);
        self.volumes = own
            .filter_map(|(cause, _, volume)| Some((cause.key(), (*volume)?)))
            .collect();
    }

    /// Whether who they are is looked up: only where it can be shown.
    pub fn looks_up(&self) -> bool {
        self.popup && matches!(&self.when, When::Threat(t) if t.names)
    }

    /// Whether it goes off for what `watch` sees only once rats are told from
    /// the rest.
    pub fn leaves_out_rats(&self, watch: Watch) -> bool {
        watch == Watch::Grid && matches!(&self.when, When::Threat(t) if t.no_rats)
    }

    /// The pause after something that happened to a character. A fight goes on
    /// and on, while each hostile who comes is news: "each time" is meant for
    /// those where a rule has both.
    pub fn pause_in_game(&self) -> u32 {
        match &self.when {
            When::Threat(t) if self.repeat_secs == 0 && t.happens.of.is_empty() => 0,
            When::Threat(t) if self.repeat_secs == 0 && !t.of.is_empty() => a_minute(),
            _ => self.repeat_secs,
        }
    }

    /// With a notification, a sound, and what's usual for its kind.
    pub fn new(when: When, sound: BuiltIn) -> Self {
        Rule {
            enabled: true,
            group: None,
            popup: true,
            desktop: false,
            urgency: when.usual_urgency(),
            sound: Some(Sound::BuiltIn(sound)),
            volume: None,
            repeat_secs: when.usual_pause(),
            sounds: BTreeMap::new(),
            volumes: BTreeMap::new(),
            when,
        }
    }

    /// Whether it's the same rule, switched on or off.
    pub fn same(&self, other: &Rule) -> bool {
        let on = |r: &Rule| Rule {
            enabled: true,
            ..r.clone()
        };
        on(self) == on(other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case")]
pub enum When {
    /// Something is reported in an intel channel, or seen on a killmail.
    Intel(Intel),
    /// An intel watcher, a website that watches Local, sees something.
    Watchers(Watchers),
    /// Something is said in a chat channel.
    Chat(Chat),
    /// Something happens to one of my characters.
    Game(Game),
    /// Something is seen in the clients' windows.
    Threat(Threat),
    /// EVE notifies one of my characters of something.
    Eve(Eve),
    /// Something happens to one of my characters who mines.
    Mining(Mining),
    /// The timer of a Sovereignty Hub, of any alliance.
    Sovereignty(Sovereignty),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MiningEvent {
    NearlyFull,
    /// So many minutes of mining are over.
    Every,
    CrystalDestroyed,
    AsteroidDepleted,
}

impl MiningEvent {
    pub const ALL: [MiningEvent; 4] = [
        MiningEvent::NearlyFull,
        MiningEvent::Every,
        MiningEvent::CrystalDestroyed,
        MiningEvent::AsteroidDepleted,
    ];
}

fn within(range: RangeInclusive<u32>, n: u32) -> u32 {
    n.clamp(*range.start(), *range.end())
}

/// Any of `of` happens to one of my characters who mines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mining {
    pub of: Vec<MiningEvent>,
    /// How full a hold is then.
    pub percent: u32,
    /// In minutes of mining.
    pub every: u32,
}

impl Default for Mining {
    fn default() -> Self {
        Mining {
            of: Vec::new(),
            percent: 75,
            every: 10,
        }
    }
}

impl Mining {
    pub const PERCENT: RangeInclusive<u32> = 50..=95;
    pub const EVERY: RangeInclusive<u32> = 1..=60;

    // The file may say anything.

    /// At how many percent it alerts, if it does for a hold.
    pub fn nearly_full(&self) -> Option<u32> {
        let asks = self.of.contains(&MiningEvent::NearlyFull);
        asks.then(|| within(Self::PERCENT, self.percent))
    }

    /// Every how many minutes, if it does for that.
    pub fn minutes(&self) -> Option<u32> {
        let asks = self.of.contains(&MiningEvent::Every);
        asks.then(|| within(Self::EVERY, self.every))
    }

    /// With the numbers as they count.
    pub fn tidied(mut self) -> Self {
        self.percent = within(Self::PERCENT, self.percent);
        self.every = within(Self::EVERY, self.every);
        self
    }

    fn words(&self) -> Vec<String> {
        let words = MiningEvent::ALL.into_iter().filter(|e| self.of.contains(e));
        let words = words.map(|event| match event {
            MiningEvent::NearlyFull => {
                format!("a hold is {}% full", self.nearly_full().unwrap_or_default())
            }
            MiningEvent::Every => match self.minutes() {
                Some(1) => "a minute of mining is over".into(),
                n => format!("{} minutes of mining are over", n.unwrap_or_default()),
            },
            MiningEvent::CrystalDestroyed => "a mining crystal is destroyed".into(),
            MiningEvent::AsteroidDepleted => "an asteroid is depleted".into(),
        });
        words.collect()
    }
}

/// Where timers matter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Area {
    #[default]
    Near,
    Regions,
    /// Those the map has open.
    OnTheMap,
    Anywhere,
}

impl Area {
    pub const ALL: [Area; 4] = [Area::Near, Area::Regions, Area::OnTheMap, Area::Anywhere];

    pub fn label(self) -> &'static str {
        match self {
            Area::Near => "Near a Character or System",
            Area::Regions => "Regions",
            Area::OnTheMap => "Regions Open on the Map",
            Area::Anywhere => "All of New Eden",
        }
    }
}

/// Any of `of` happens to a timer there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sovereignty {
    pub of: Vec<TimerEvent>,
    /// How long before the start.
    pub minutes: u32,
    #[serde(rename = "where")]
    pub area: Area,
    /// The same as for intel, for [`Area::Near`].
    pub near: Near,
    pub from: u32,
    pub to: u32,
    /// By name, for [`Area::Regions`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    /// Only what these defend, by name. None: whoever does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alliances: Vec<String>,
}

impl Default for Sovereignty {
    fn default() -> Self {
        Sovereignty {
            of: Vec::new(),
            minutes: 30,
            area: Area::Near,
            near: Near::AnyCharacter,
            from: 0,
            to: 10,
            regions: Vec::new(),
            alliances: Vec::new(),
        }
    }
}

impl Sovereignty {
    /// A timer isn't there for much longer before its start.
    pub const MINUTES: RangeInclusive<u32> = 1..=1440;

    // The file may say anything.

    pub fn minutes(&self) -> u32 {
        within(Self::MINUTES, self.minutes)
    }

    /// Where it's about, as for intel.
    pub fn as_intel(&self) -> Intel {
        Intel {
            near: self.near.clone(),
            from: self.from,
            to: self.to,
            ..Intel::default()
        }
    }

    fn place_problem(&self) -> Option<&'static str> {
        match self.area {
            Area::Near => self.as_intel().place_problem(),
            Area::Regions if self.regions.is_empty() => Some("Choose a region."),
            Area::Regions | Area::OnTheMap | Area::Anywhere => None,
        }
    }

    fn words(&self) -> String {
        let place = match self.area {
            Area::Near => self.as_intel().place_words(),
            Area::Regions if self.regions.is_empty() => "in …".into(),
            Area::Regions => format!("in {}", any_of(&self.regions)),
            Area::OnTheMap => "in a region open on the map".into(),
            Area::Anywhere => "anywhere in New Eden".into(),
        };
        let whose = match &self.alliances[..] {
            [] => String::new(),
            names => format!(" of {}", any_of(names)),
        };
        let words = TimerEvent::ALL.into_iter().filter(|e| self.of.contains(e));
        let words: Vec<String> = words
            .map(|event| match event {
                TimerEvent::New => "is new".into(),
                TimerEvent::BeforeStart => format!("starts in {}", duration(self.minutes() * 60)),
                TimerEvent::NearlyDecided => "is nearly decided".into(),
                TimerEvent::Over => "is over".into(),
            })
            .collect();
        let what = match &words[..] {
            [] => "…".into(),
            words => any_of(words),
        };
        format!("a sovereignty timer{whose} {place} {what}")
    }
}

/// Intel: any of `of`, `pilots` and `ship_classes`, near a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Intel {
    pub of: Vec<Reported>,
    /// These pilots, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pilots: Vec<String>,
    /// Ships of these classes: "Interdictor".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ship_classes: Vec<String>,
    pub near: Near,
    /// How many jumps away, at least and at most.
    pub from: u32,
    pub to: u32,
    /// Whether the kills zKillboard gets count as reports.
    pub kills: bool,
    /// Near characters: not those known to be docked, from their login with
    /// EVE.
    #[serde(skip_serializing_if = "is_false")]
    pub undocked: bool,
}

fn is_false(b: &bool) -> bool {
    !b
}

impl Default for Intel {
    fn default() -> Self {
        Intel {
            of: Vec::new(),
            pilots: Vec::new(),
            ship_classes: Vec::new(),
            near: Near::AnyCharacter,
            from: 0,
            to: 5,
            kills: true,
            undocked: false,
        }
    }
}

/// Intel watchers: what any of `of` sees, by any pilot, these pilots or
/// ships of these classes, near a place. Friends never count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watchers {
    /// The watchers, by name; none for all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watchers: Vec<String>,
    pub of: Vec<Sees>,
    /// For [`Sees::AtLeast`].
    pub hostiles: u32,
    pub any_pilot: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pilots: Vec<String>,
    /// Ships of these classes, when the watcher says what they fly.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ship_classes: Vec<String>,
    pub near: Near,
    pub from: u32,
    pub to: u32,
    #[serde(skip_serializing_if = "is_false")]
    pub undocked: bool,
}

impl Default for Watchers {
    fn default() -> Self {
        Watchers {
            watchers: Vec::new(),
            of: vec![Sees::Hostiles, Sees::Joins, Sees::Clear],
            hostiles: 5,
            any_pilot: true,
            pilots: Vec::new(),
            ship_classes: Vec::new(),
            near: Near::AnyCharacter,
            from: 0,
            to: 5,
            undocked: false,
        }
    }
}

impl Watchers {
    /// Who and where, as an intel rule says them.
    pub fn as_intel(&self) -> Intel {
        Intel {
            of: match self.any_pilot {
                true => vec![Reported::Pilots],
                false => Vec::new(),
            },
            pilots: self.pilots.clone(),
            ship_classes: self.ship_classes.clone(),
            near: self.near.clone(),
            from: self.from,
            to: self.to,
            kills: false,
            undocked: self.undocked,
        }
    }

    /// Whether it's about the watcher called `name`.
    pub fn watches(&self, name: &str) -> bool {
        let named = |w: &String| w.eq_ignore_ascii_case(name);
        self.watchers.is_empty() || self.watchers.iter().any(named)
    }

    /// Whether who it's about counts.
    fn asks_who(&self) -> bool {
        self.of.iter().any(|s| s.has_pilots())
    }
}

/// What an intel watcher sees, that sets one off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sees {
    /// Somebody is in a system where nobody was.
    Hostiles,
    /// A pilot more is where somebody was.
    Joins,
    /// So many are there, or more, where fewer were.
    AtLeast,
    /// Nobody is there any more.
    Clear,
    /// Local isn't read there any more.
    Blind,
}

impl Sees {
    pub const ALL: [Sees; 5] = [
        Sees::Hostiles,
        Sees::Joins,
        Sees::AtLeast,
        Sees::Clear,
        Sees::Blind,
    ];

    /// In Title Case, for a checkbox. "At Least" has its number after it.
    pub fn label(self) -> &'static str {
        match self {
            Sees::Hostiles => "Hostiles Appear",
            Sees::Joins => "A Hostile Joins",
            Sees::AtLeast => "At Least",
            Sees::Clear => "Clear Again",
            Sees::Blind => "Watcher Goes Blind",
        }
    }

    /// Whether it's about who is there.
    pub fn has_pilots(self) -> bool {
        matches!(self, Sees::Hostiles | Sees::Joins | Sees::AtLeast)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reported {
    /// Any pilot, named or only counted.
    Pilots,
    Ships,
    GateCamp,
    Bubbles,
    Wormhole,
    Ess,
    Skyhook,
}

impl Reported {
    pub const ALL: [Reported; 7] = [
        Reported::Pilots,
        Reported::Ships,
        Reported::GateCamp,
        Reported::Bubbles,
        Reported::Wormhole,
        Reported::Ess,
        Reported::Skyhook,
    ];

    /// In Title Case, for a checkbox.
    pub fn label(self) -> &'static str {
        match self {
            Reported::Pilots => "Any Pilot",
            Reported::Ships => "Any Ship",
            Reported::GateCamp => "Gate Camp",
            Reported::Bubbles => "Bubbles",
            Reported::Wormhole => "Wormhole",
            Reported::Ess => "ESS",
            Reported::Skyhook => "Skyhook",
        }
    }

    fn words(self) -> &'static str {
        match self {
            Reported::Pilots => "any pilot",
            Reported::Ships => "any ship",
            Reported::GateCamp => "a gate camp",
            Reported::Bubbles => "bubbles",
            Reported::Wormhole => "a wormhole",
            Reported::Ess => "an ESS",
            Reported::Skyhook => "a skyhook",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Near {
    /// The nearest of my characters.
    #[default]
    AnyCharacter,
    Character(String),
    System(String),
}

/// A message: all of what's given has to match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    /// As its tab in the game. Unset, any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Any of these is in it, whatever the case.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<String>,
}

/// Any of `of` happens to one of my characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub of: Vec<Happening>,
    /// In combat: only with somebody or something that has this in its
    /// name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Decloaked: not by what has any of these in its name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decloaked_not_by: Vec<String>,
    /// In combat: a rat doesn't count.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub only_players: bool,
    /// Combat is over after so many seconds without any.
    pub over_secs: u32,
}

impl Default for Game {
    fn default() -> Self {
        Game {
            of: Vec::new(),
            name: None,
            decloaked_not_by: Vec::new(),
            only_players: false,
            over_secs: 30,
        }
    }
}

impl Game {
    /// "one of your characters is attacked by a player".
    fn words(&self) -> String {
        let what: Vec<String> = (self.of.iter())
            .map(|&h| {
                let words = match self.only_players {
                    true => h.by_players(),
                    false => h.words(),
                };
                match h {
                    Happening::CombatOver => format!("{words} for {}", duration(self.over_secs)),
                    _ => words.to_string(),
                }
            })
            .collect();
        let what = if what.is_empty() {
            "…".to_string()
        } else {
            any_of(&what)
        };
        let combat = self.of.iter().any(|h| h.is_combat());
        let with = match self.name.as_ref().filter(|_| combat) {
            Some(name) => format!(", with “{name}” in the enemy's name"),
            None => String::new(),
        };
        format!("one of your characters {what}{with}")
    }
}

/// Any of `of` sees more than before: hostiles in Local, or entries of the
/// overview. Or any of `happens` does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Threat {
    pub of: Vec<Watch>,
    /// Look up who they are, for our notification: the names read are sent
    /// to EVE's public API, and the pilots' IDs to zKillboard.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub names: bool,
    /// On the overview, rats alone don't set it off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_rats: bool,
    /// What happens to one of my characters, and is a threat.
    #[serde(skip_serializing_if = "nothing_happens")]
    pub happens: Game,
}

fn nothing_happens(happens: &Game) -> bool {
    happens.of.is_empty()
}

/// Any of `of`, or of `types`, is what EVE notifies of.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eve {
    pub of: Vec<Group>,
    /// Single types of other groups, as EVE calls them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
}

/// So many of a group are named in a sentence. More are counted.
const NAMED: usize = 3;

impl Eve {
    pub fn of(pick: Pick) -> Self {
        let mut eve = Eve::default();
        eve.put(pick, true);
        eve
    }

    /// Whether it's for this type.
    pub fn asks(&self, group: Group, name: &str) -> bool {
        kinds::has(&self.of, &self.types, group, name)
    }

    /// All, some or none of it.
    pub fn how_much(&self, pick: Pick) -> Option<bool> {
        kinds::how_much(&self.of, &self.types, pick)
    }

    pub fn put(&mut self, pick: Pick, there: bool) {
        kinds::put(&mut self.of, &mut self.types, pick, there);
    }

    /// The groups it's for, or for some of, in their order.
    pub fn groups(&self) -> impl Iterator<Item = Group> + '_ {
        let any = |g: &Group| self.how_much(Pick::Group(*g)) != Some(false);
        Group::ALL.into_iter().filter(any)
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty() && self.types.is_empty()
    }

    /// Some of it may cost a structure.
    fn is_urgent(&self) -> bool {
        self.groups()
            .any(|group| matches!(group, Group::Attacked | Group::Sovereignty))
    }

    /// What it's for, after "When EVE notifies you of".
    fn words(&self) -> Vec<String> {
        let words = self.groups().flat_map(|group| {
            if self.of.contains(&group) {
                return vec![group.words().to_string()];
            }
            let within = Pick::within(group).into_iter();
            let some = within.filter(|pick| self.how_much(*pick) != Some(false));
            let some: Vec<String> = some.map(|pick| pick.label().to_string()).collect();
            match some.len() {
                n if n > NAMED => vec![format!("{n} kinds in {}", group.label())],
                _ => quoted(&some),
            }
        });
        words.collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Happening {
    Attacked,
    Scrambled,
    Decloaked,
    /// Attacking or being attacked.
    InCombat,
    CombatOver,
    OutOfCharges,
    AsteroidDepleted,
    Invited,
}

impl Happening {
    /// Those of an alert for threats. [`Happening::Scrambled`] has an alert of
    /// its own since ([`Tackled`]): a rule from before keeps it.
    pub const THREATS: [Happening; 3] = [
        Happening::Attacked,
        Happening::Decloaked,
        Happening::InCombat,
    ];

    /// The others, that one waits for.
    /// [`Happening::AsteroidDepleted`] is [`Mining`]'s since: a rule from before
    /// keeps it.
    pub const WHILE_PLAYING: [Happening; 3] = [
        Happening::CombatOver,
        Happening::OutOfCharges,
        Happening::Invited,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Happening::Attacked => "Attacked",
            Happening::Scrambled => "Warp Scrambled",
            Happening::Decloaked => "Decloaked",
            Happening::InCombat => "In Combat",
            Happening::CombatOver => "Combat Over",
            Happening::OutOfCharges => "Out of Charges",
            Happening::AsteroidDepleted => "Asteroid Depleted",
            Happening::Invited => "Invited to a Conversation",
        }
    }

    /// In a rule from before the two were apart, too.
    pub fn is_threat(self) -> bool {
        self == Happening::Scrambled || Happening::THREATS.contains(&self)
    }

    /// Whether it's with somebody, whom `Game::name` can choose.
    pub fn is_combat(self) -> bool {
        use Happening::*;
        matches!(self, Attacked | Scrambled | InCombat | CombatOver)
    }

    /// After "one of your characters".
    fn words(self) -> &'static str {
        match self {
            Happening::Attacked => "is attacked",
            Happening::Scrambled => "is warp scrambled",
            Happening::Decloaked => "is decloaked",
            Happening::InCombat => "is in combat",
            Happening::CombatOver => "is out of combat",
            Happening::OutOfCharges => "runs out of charges",
            Happening::AsteroidDepleted => "depletes an asteroid",
            Happening::Invited => "is invited to a conversation",
        }
    }

    /// The same where a rat doesn't count.
    fn by_players(self) -> &'static str {
        match self {
            Happening::Attacked => "is attacked by a player",
            Happening::Scrambled => "is warp scrambled by a player",
            Happening::InCombat => "is in combat with a player",
            Happening::CombatOver => "is out of combat with players",
            _ => self.words(),
        }
    }
}

/// `sound = "chime"`, or the path of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Sound {
    BuiltIn(BuiltIn),
    File(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltIn {
    Chime,
    Ping,
    Bell,
    Pulse,
    Warning,
    Alarm,
    Rise,
    TwoNotes,
    SoftChime,
    Crystal,
}

impl BuiltIn {
    /// From the quietest to what can't be missed.
    pub const ALL: [BuiltIn; 10] = [
        BuiltIn::TwoNotes,
        BuiltIn::SoftChime,
        BuiltIn::Ping,
        BuiltIn::Crystal,
        BuiltIn::Rise,
        BuiltIn::Chime,
        BuiltIn::Bell,
        BuiltIn::Pulse,
        BuiltIn::Warning,
        BuiltIn::Alarm,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BuiltIn::Chime => "Chime",
            BuiltIn::Ping => "Ping",
            BuiltIn::Bell => "Bell",
            BuiltIn::Pulse => "Pulse",
            BuiltIn::Warning => "Warning",
            BuiltIn::Alarm => "Alarm",
            BuiltIn::Rise => "Rise",
            BuiltIn::TwoNotes => "Two Notes",
            BuiltIn::SoftChime => "Soft Chime",
            BuiltIn::Crystal => "Crystal",
        }
    }
}

impl From<String> for Sound {
    fn from(s: String) -> Self {
        let named = |b: &BuiltIn| b.label().eq_ignore_ascii_case(&s);
        match BuiltIn::ALL.into_iter().find(named) {
            Some(built_in) => Sound::BuiltIn(built_in),
            None => Sound::File(s.into()),
        }
    }
}

impl From<Sound> for String {
    fn from(sound: Sound) -> Self {
        match sound {
            Sound::BuiltIn(b) => b.label().to_lowercase(),
            Sound::File(path) => path.to_string_lossy().into_owned(),
        }
    }
}

impl Sound {
    /// What it's called in a sentence.
    pub fn name(&self) -> String {
        match self {
            Sound::BuiltIn(b) => b.label().to_string(),
            Sound::File(path) => match (installed::locate(path), path.file_name()) {
                (Some((_, name)), _) => name,
                (None, Some(name)) => name.to_string_lossy().into_owned(),
                // Not typed yet.
                (None, None) => "your own file".into(),
            },
        }
    }
}

/// "a, b or c".
fn any_of(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}

fn quoted(words: &[String]) -> Vec<String> {
    words.iter().map(|w| format!("“{w}”")).collect()
}

/// "30 seconds", "1 minute".
pub fn duration(secs: u32) -> String {
    let (n, unit) = match secs {
        s if s >= 3600 && s % 3600 == 0 => (s / 3600, "hour"),
        s if s >= 60 && s % 60 == 0 => (s / 60, "minute"),
        s => (s, "second"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

impl When {
    /// What it asks for of what the game logs say.
    pub fn happens(&self) -> Option<&Game> {
        match self {
            When::Game(game) => Some(game),
            When::Threat(threat) => Some(&threat.happens),
            _ => None,
        }
        .filter(|game| !game.of.is_empty())
    }

    /// How urgent the desktop's notification is unless one is chosen: a
    /// hostile isn't for Do Not Disturb to hold back.
    pub fn usual_urgency(&self) -> Urgency {
        match self {
            When::Threat(_) => Urgency::Critical,
            When::Eve(eve) if eve.is_urgent() => Urgency::Critical,
            _ => normal(),
        }
    }

    /// The pause until one is chosen, in seconds. A watcher is quiet by
    /// itself while nothing comes, and those who come after the first are
    /// news. EVE tells of the same attack again and again.
    pub fn usual_pause(&self) -> u32 {
        match self {
            When::Threat(t) if t.happens.of.is_empty() => 0,
            When::Eve(_) => 3600,
            When::Mining(_) => 0,
            When::Sovereignty(_) => 600,
            _ => a_minute(),
        }
    }

    /// Why it can't happen as it's written, if so.
    pub fn problem(&self) -> Option<&'static str> {
        match self {
            When::Intel(i) => {
                if i.of.is_empty() && i.pilots.is_empty() && i.ship_classes.is_empty() {
                    return Some("Choose what's reported.");
                }
                i.place_problem()
            }
            When::Watchers(w) => {
                if w.of.is_empty() {
                    return Some("Choose what a watcher sees.");
                }
                let nobody = !w.any_pilot && w.pilots.is_empty() && w.ship_classes.is_empty();
                if w.asks_who() && nobody {
                    return Some("Choose who: any pilot, pilots or ship classes.");
                }
                if w.of.contains(&Sees::AtLeast) && w.hostiles < 2 {
                    return Some("Choose at least 2 hostiles.");
                }
                w.as_intel().place_problem()
            }
            When::Chat(c) if c.channel.is_none() && c.sender.is_none() && c.text.is_empty() => {
                Some("Choose a channel, a sender or words.")
            }
            When::Chat(_) => None,
            When::Game(g) if g.of.is_empty() => Some("Choose what happens."),
            When::Game(_) => None,
            When::Threat(t) if t.of.is_empty() && t.happens.of.is_empty() => {
                Some("Choose what sets it off.")
            }
            When::Threat(_) => None,
            When::Eve(e) if e.is_empty() => Some("Choose what EVE notifies you of."),
            When::Eve(_) => None,
            When::Mining(m) if m.of.is_empty() => Some("Choose what happens."),
            When::Mining(_) => None,
            When::Sovereignty(s) if s.of.is_empty() => Some("Choose what happens."),
            When::Sovereignty(s) => s.place_problem(),
        }
    }

    /// "When any pilot is reported within 5 jumps of your characters".
    pub fn sentence(&self) -> String {
        match self {
            When::Intel(i) => {
                let mut what: Vec<String> = i.of.iter().map(|r| r.words().to_string()).collect();
                what.extend(i.pilots.iter().cloned());
                what.extend(i.ship_classes.iter().map(|c| format!("any {c}")));
                if what.is_empty() {
                    what.push("…".into());
                }
                let are = match (&i.of[..], what.len()) {
                    ([.., Reported::Bubbles], n) if n == i.of.len() => "are",
                    _ => "is",
                };
                format!("When {} {are} reported {}", any_of(&what), i.place_words())
            }
            When::Watchers(w) => {
                let which = match &w.watchers[..] {
                    [] => "an intel watcher".to_string(),
                    names => any_of(names),
                };
                let of = |s: Sees| w.of.contains(&s);
                // Those it's about, in place of "hostiles".
                let mut named: Vec<String> = w.pilots.clone();
                named.extend(w.ship_classes.iter().map(|c| format!("any {c}")));
                let named = match (w.any_pilot, &named[..]) {
                    (true, _) => None,
                    (false, []) => Some("…".to_string()),
                    (false, named) => Some(any_of(named)),
                };
                let mut seen: Vec<String> = Vec::new();
                match (&named, of(Sees::Hostiles), of(Sees::Joins)) {
                    (None, appear, join) => {
                        seen.extend(appear.then(|| "hostiles appear".to_string()));
                        seen.extend(join.then(|| "another hostile join".to_string()));
                    }
                    (Some(who), true, true) => seen.push(format!("{who} appear or join")),
                    (Some(who), true, false) => seen.push(format!("{who} appear")),
                    (Some(who), false, true) => seen.push(format!("{who} join")),
                    (Some(_), false, false) => {}
                }
                if of(Sees::AtLeast) {
                    let with = named.as_ref().map(|who| format!(" with {who}"));
                    seen.push(format!(
                        "at least {} hostiles{}",
                        w.hostiles,
                        with.unwrap_or_default()
                    ));
                }
                if of(Sees::Clear) {
                    seen.push("a system clear again".to_string());
                }
                let place = w.as_intel().place_words();
                let blind = w.of.contains(&Sees::Blind);
                match &seen[..] {
                    [] if blind => format!("When {which} goes blind {place}"),
                    [] => format!("When {which} sees … {place}"),
                    seen if blind => {
                        let seen = any_of(seen);
                        format!("When {which} sees {seen} {place}, or goes blind there")
                    }
                    seen => format!("When {which} sees {} {place}", any_of(seen)),
                }
            }
            When::Chat(c) => {
                let who = c.sender.as_deref().unwrap_or("anybody");
                let what = if c.text.is_empty() {
                    "writes".to_string()
                } else {
                    format!("writes {}", any_of(&quoted(&c.text)))
                };
                let channel = c.channel.as_deref().unwrap_or("any channel");
                format!("When {who} {what} in {channel}")
            }
            When::Game(g) => format!("When {}", g.words()),
            When::Mining(m) if m.of.is_empty() => "When …".into(),
            When::Mining(m) => format!("When {}", any_of(&m.words())),
            When::Sovereignty(s) => format!("When {}", s.words()),
            When::Threat(t) => {
                let new = match t.no_rats {
                    true => "something new, other than rats, is on the overview",
                    false => "something new is on the overview",
                };
                let seen = [
                    (Watch::Local, "a hostile shows up in Local"),
                    (Watch::Grid, new),
                ];
                let seen = seen.into_iter().filter(|(watch, _)| t.of.contains(watch));
                let seen: Vec<String> = seen.map(|(_, says)| says.to_string()).collect();
                let mine = (!t.happens.of.is_empty()).then(|| t.happens.words());
                match (mine, &seen[..]) {
                    (None, []) => "When …".to_string(),
                    (None, seen) => format!("When {}", any_of(seen)),
                    (Some(mine), []) => format!("When {mine}"),
                    (Some(mine), seen) => format!("When {mine}, or {}", any_of(seen)),
                }
            }
            When::Eve(e) => {
                let of = e.words();
                match &of[..] {
                    [] => "When EVE notifies you of …".to_string(),
                    _ if e.of == [Group::Other] && e.types.is_empty() => {
                        "When EVE notifies you of news that's in no other group".to_string()
                    }
                    of => format!("When EVE notifies you of {}", any_of(of)),
                }
            }
        }
    }
}

impl Intel {
    /// Why where it's about can't be, if so.
    fn place_problem(&self) -> Option<&'static str> {
        if self.from > self.to {
            return Some("The nearest distance is farther than the farthest.");
        }
        match &self.near {
            Near::System(name) if name.trim().is_empty() => Some("Type a system's name."),
            Near::System(name) if crate::eve_data::universe().find(name).is_none() => {
                Some("There's no system of that name.")
            }
            Near::Character(name) if name.is_empty() => Some("Choose a character."),
            _ => None,
        }
    }

    /// "within 5 jumps of HED-GP".
    fn place_words(&self) -> String {
        let who = match &self.near {
            Near::AnyCharacter if self.undocked => "your undocked characters",
            Near::AnyCharacter => "your characters",
            Near::Character(name) | Near::System(name) if name.is_empty() => "…",
            Near::Character(name) | Near::System(name) => name,
        };
        let jumps = |n: u32| if n == 1 { "jump" } else { "jumps" };
        let place = match (self.from, self.to) {
            (0, 0) if matches!(self.near, Near::System(_)) => format!("in {who}"),
            (0, 0) => format!("in the same system as {who}"),
            (0, to) => format!("within {to} {} of {who}", jumps(to)),
            (from, to) if from == to => format!("{to} {} from {who}", jumps(to)),
            (from, to) => format!("{from} to {to} jumps from {who}"),
        };
        match &self.near {
            Near::Character(_) if self.undocked => format!("{place}, while undocked"),
            _ => place,
        }
    }

    /// Whether where a character is docked makes a difference.
    pub fn asks_docked(&self) -> bool {
        self.undocked && !matches!(self.near, Near::System(_))
    }
}

impl Rule {
    /// "Show a notification and play Chime, at most once in 1 minute".
    pub fn then(&self) -> String {
        let mut what = Vec::new();
        if self.popup {
            what.push(match self.looks_up() {
                true => "show a notification with who they are".to_string(),
                false => "show a notification".to_string(),
            });
        }
        if self.desktop {
            what.push(match self.urgency {
                Urgency::Low => "send a low-urgency desktop notification".to_string(),
                Urgency::Normal => "send a desktop notification".to_string(),
                Urgency::Critical => "send a critical desktop notification".to_string(),
            });
        }
        let mut sounds: Vec<String> = Vec::new();
        for cause in self.when.causes() {
            let name = self.sound_of(cause).map(Sound::name);
            sounds.extend(name.filter(|name| !sounds.contains(name)));
        }
        if !sounds.is_empty() {
            what.push(format!("play {}", any_of(&sounds)));
        }
        let what = match &what[..] {
            [] => "do nothing".to_string(),
            [first @ .., last] if !first.is_empty() => {
                format!("{} and {last}", first.join(", "))
            }
            [one, ..] => one.clone(),
        };
        let mut sentence = match self.repeat_secs {
            0 if self.pause_in_game() > 0 => format!(
                "{what}, each time, but at most once in {} for what happens to a character",
                duration(self.pause_in_game())
            ),
            0 => format!("{what}, each time"),
            secs => {
                // Its pause is for more of the same, not for all of it.
                let each = match self.when {
                    When::Eve(_) => " for the same thing",
                    _ => "",
                };
                format!("{what}, at most once in {}{each}", duration(secs))
            }
        };
        if let Some(first) = sentence.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        sentence
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intel(of: &[Reported], near: Near, from: u32, to: u32) -> Intel {
        Intel {
            of: of.to_vec(),
            near,
            from,
            to,
            ..Default::default()
        }
    }

    #[test]
    fn good_news_is_kept() {
        let read = |text: &str| toml::from_str::<AlertSettings>(text).unwrap();
        assert_eq!(read("").good_news, GoodNews::default());
        assert!(!toml::to_string(&read("")).unwrap().contains("good_news"));
        for sound in [None, Some(Sound::BuiltIn(BuiltIn::SoftChime))] {
            let settings = AlertSettings {
                good_news: GoodNews {
                    show: false,
                    sound,
                    volume: Some(30),
                },
                ..Default::default()
            };
            let again = read(&toml::to_string(&settings).unwrap());
            assert_eq!(again.good_news, settings.good_news);
        }
        let named = read("[good_news]\nsound = \"two notes\"").good_news;
        assert_eq!(named, GoodNews::default());
    }

    #[test]
    fn a_sound_and_a_volume_for_each() {
        let when = r#"when = { what = "mining", of = ["nearly-full", "crystal-destroyed"] }"#;
        let read = |text: &str| toml::from_str::<Rule>(&format!("{text}\n{when}")).unwrap();
        let [hold, crystal] =
            [MiningEvent::NearlyFull, MiningEvent::CrystalDestroyed].map(Cause::Mining);
        let (rise, bell) = (Sound::BuiltIn(BuiltIn::Rise), Sound::BuiltIn(BuiltIn::Bell));
        // From before each had its own.
        let old = read("sound = \"rise\"");
        assert_eq!(old.cue(&[crystal]), Some(BuiltIn::Rise.into()));
        assert_eq!(old.then(), "Play Rise, at most once in 1 minute");
        let written = toml::to_string(&old).unwrap();
        assert!(!written.contains("volume") && !written.contains("sounds"));
        // By hand: what isn't said is as `sound` and `volume` are.
        let own = "sound = \"rise\"\nvolume = 300\nsounds = { crystal-destroyed = \"bell\" }\n\
                   volumes = { nearly-full = 20 }";
        let own = read(own);
        assert_eq!(own.cue(&[hold]), Cue::of(Some(rise.clone()), Some(20)));
        assert_eq!(own.cue(&[crystal]), Cue::of(Some(bell.clone()), Some(100)));
        assert_eq!(own.then(), "Play Rise or Bell, at most once in 1 minute");
        let none = read("sound = \"rise\"\nsounds = { crystal-destroyed = false }");
        assert_eq!(none.cue(&[crystal]), None);
        assert!(none.has_sound() && none.cue(&[hold]).is_some());

        for cues in [
            [(hold, Some(rise.clone()), None), (crystal, None, None)],
            [(hold, None, None), (crystal, Some(bell.clone()), Some(0))],
            [
                (hold, Some(rise.clone()), None),
                (crystal, Some(bell.clone()), Some(40)),
            ],
            [
                (hold, Some(rise.clone()), Some(40)),
                (crystal, Some(rise.clone()), Some(40)),
            ],
        ] {
            let mut rule = old.clone();
            rule.set_cues(&cues);
            let again: Rule = toml::from_str(&toml::to_string(&rule).unwrap()).unwrap();
            assert_eq!(again, rule);
            for (cause, sound, volume) in cues {
                assert_eq!(again.cue(&[cause]), Cue::of(sound, volume), "{again:?}");
            }
        }
        // One for all needs no table.
        let mut rule = old.clone();
        rule.set_cues(&[
            (hold, Some(bell.clone()), Some(9)),
            (crystal, Some(bell), Some(9)),
        ]);
        assert!(rule.sounds.is_empty() && rule.volumes.is_empty() && rule.volume == Some(9));
    }

    #[test]
    fn mining_reads_as_a_sentence() {
        let says = |text: &str| toml::from_str::<Rule>(text).unwrap().when.sentence();
        let of = |of: &str| says(&format!("when = {{ what = \"mining\", {of} }}"));
        assert_eq!(
            of("of = [\"nearly-full\"], percent = 80"),
            "When a hold is 80% full"
        );
        assert_eq!(
            of("of = [\"crystal-destroyed\", \"every\"]"),
            "When 10 minutes of mining are over or a mining crystal is destroyed"
        );
        // What the file says out of range is kept within.
        assert_eq!(
            of("of = [\"nearly-full\"], percent = 7"),
            "When a hold is 50% full"
        );
        let wild = Mining {
            of: vec![MiningEvent::Every],
            every: 0,
            ..Mining::default()
        };
        assert_eq!(wild.minutes(), Some(1));
        assert_eq!(wild.nearly_full(), None);
        assert!(When::Mining(Mining::default()).problem().is_some());
    }

    #[test]
    fn intel_reads_as_a_sentence() {
        use Reported::*;
        let system = || Near::System("HED-GP".into());
        let mut named = intel(&[], system(), 0, 0);
        named.pilots = vec!["Ana Prime".into()];
        named.ship_classes = vec!["Interdictor".into()];
        let undocked = |near: Near| Intel {
            undocked: true,
            ..intel(&[Ess], near, 0, 5)
        };
        for (intel, says) in [
            (
                undocked(Near::AnyCharacter),
                "When an ESS is reported within 5 jumps of your undocked characters",
            ),
            (
                undocked(Near::Character("Ben".into())),
                "When an ESS is reported within 5 jumps of Ben, while undocked",
            ),
            (
                intel(&[Pilots, Ships], Near::AnyCharacter, 0, 5),
                "When any pilot or any ship is reported within 5 jumps of your characters",
            ),
            (
                intel(&[GateCamp, Bubbles], Near::Character("Ben".into()), 0, 1),
                "When a gate camp or bubbles are reported within 1 jump of Ben",
            ),
            (
                intel(&[Ess], Near::AnyCharacter, 0, 0),
                "When an ESS is reported in the same system as your characters",
            ),
            (
                intel(&[Pilots, Wormhole, Skyhook], system(), 3, 5),
                "When any pilot, a wormhole or a skyhook is reported 3 to 5 jumps from HED-GP",
            ),
            (
                intel(&[Ships], system(), 2, 2),
                "When any ship is reported 2 jumps from HED-GP",
            ),
            (
                named,
                "When Ana Prime or any Interdictor is reported in HED-GP",
            ),
        ] {
            assert_eq!(When::Intel(intel).sentence(), says);
        }
    }

    #[test]
    fn the_rest_reads_as_a_sentence() {
        let chat = Chat {
            channel: Some("Corp".into()),
            sender: None,
            text: vec!["form up".into(), "ping".into()],
        };
        assert_eq!(
            When::Chat(chat).sentence(),
            "When anybody writes “form up” or “ping” in Corp"
        );
        let boss = Chat {
            sender: Some("Ana Prime".into()),
            ..Default::default()
        };
        assert_eq!(
            When::Chat(boss).sentence(),
            "When Ana Prime writes in any channel"
        );
        let mut game = Game {
            of: vec![Happening::Attacked, Happening::CombatOver],
            ..Default::default()
        };
        assert_eq!(
            When::Game(game.clone()).sentence(),
            "When one of your characters is attacked or is out of combat for 30 seconds"
        );
        game.of = vec![Happening::Scrambled];
        game.name = Some("Dire".into());
        assert_eq!(
            When::Game(game.clone()).sentence(),
            "When one of your characters is warp scrambled, with “Dire” in the enemy's name"
        );
        game.of = vec![Happening::OutOfCharges];
        assert_eq!(
            When::Game(game.clone()).sentence(),
            "When one of your characters runs out of charges"
        );
        game.of = vec![Happening::Attacked];
        (game.only_players, game.name) = (true, None);
        let mut threat = Threat {
            of: vec![Watch::Local],
            happens: game.clone(),
            ..Default::default()
        };
        let mut mixed = Rule::new(When::Threat(threat.clone()), BuiltIn::Warning);
        assert_eq!(
            mixed.when.sentence(),
            "When one of your characters is attacked by a player, or a hostile shows up in Local"
        );
        assert_eq!((mixed.repeat_secs, mixed.pause_in_game()), (60, 60));
        // Each hostile, but not each shot.
        mixed.repeat_secs = 0;
        assert_eq!(mixed.pause_in_game(), 60);
        assert!(mixed
            .then()
            .ends_with("at most once in 1 minute for what happens to a character"));
        threat.of.clear();
        mixed.when = When::Threat(threat.clone());
        assert_eq!(mixed.pause_in_game(), 0, "as it was chosen");
        assert_eq!(
            mixed.when.sentence(),
            "When one of your characters is attacked by a player"
        );
        let text = toml::to_string(&mixed).unwrap();
        assert_eq!(toml::from_str::<Rule>(&text).unwrap(), mixed);
        threat = toml::from_str("of = [\"local\"]").unwrap();
        assert!(!toml::to_string(&threat).unwrap().contains("happens"));
        game.of = vec![Happening::OutOfCharges];
        let mut rule = Rule::new(When::Game(game), BuiltIn::Chime);
        assert_eq!(
            rule.then(),
            "Show a notification and play Chime, at most once in 1 minute"
        );
        rule.desktop = true;
        rule.urgency = Urgency::Critical;
        rule.repeat_secs = 0;
        rule.sound = Some(Sound::File("/home/ana/horn.ogg".into()));
        assert_eq!(
            rule.then(),
            "Show a notification, send a critical desktop notification and play horn.ogg, each time"
        );
        (rule.popup, rule.desktop, rule.sound) = (false, false, None);
        rule.repeat_secs = 7200;
        assert_eq!(rule.then(), "Do nothing, at most once in 2 hours");
    }

    #[test]
    fn says_what_is_missing() {
        let problem = |i: Intel| When::Intel(i).problem();
        let near = |name: &str| Near::System(name.into());
        assert!(problem(intel(&[], Near::AnyCharacter, 0, 5)).is_some());
        assert!(problem(intel(&[Reported::Ess], Near::AnyCharacter, 6, 5)).is_some());
        assert!(problem(intel(&[Reported::Ess], near("Nowhere"), 0, 5)).is_some());
        assert!(problem(intel(&[Reported::Ess], near(""), 0, 5)).is_some());
        assert_eq!(problem(intel(&[Reported::Ess], near("hed-gp"), 0, 5)), None);
        assert!(When::Chat(Chat::default()).problem().is_some());
        assert!(When::Game(Game::default()).problem().is_some());
        assert!(When::Threat(Threat::default()).problem().is_some());
    }

    #[test]
    fn intel_watchers() {
        let toml = r#"
            popup = true
            repeat_secs = 60
            when = { what = "watchers", of = ["hostiles", "at-least"], hostiles = 10, near = { system = "HED-GP" }, to = 3 }
        "#;
        let rule: Rule = toml::from_str(toml).unwrap();
        let When::Watchers(watchers) = &rule.when else {
            panic!("{rule:?}");
        };
        assert!(watchers.any_pilot && watchers.watches("Tower"));
        assert_eq!(
            rule.when.sentence(),
            "When an intel watcher sees hostiles appear or at least 10 hostiles within 3 jumps \
             of HED-GP"
        );
        let text = toml::to_string(&rule).unwrap();
        assert_eq!(toml::from_str::<Rule>(&text).unwrap(), rule);
        // What a new one sees.
        let new = Watchers::default();
        assert_eq!(new.of, [Sees::Hostiles, Sees::Joins, Sees::Clear]);
        let when = |w: Watchers| When::Watchers(w);
        let named = Watchers {
            watchers: vec!["Tower".into(), "Eye".into()],
            any_pilot: false,
            pilots: vec!["Ana Prime".into()],
            ship_classes: vec!["Interceptor".into()],
            of: vec![Sees::Joins, Sees::Blind],
            ..Default::default()
        };
        assert!(named.watches("tower") && !named.watches("Spire"));
        assert_eq!(
            when(named.clone()).sentence(),
            "When Tower or Eye sees Ana Prime or any Interceptor join within 5 jumps of your \
             characters, or goes blind there"
        );
        let crowd = Watchers {
            of: vec![Sees::Hostiles, Sees::AtLeast],
            ..named.clone()
        };
        assert_eq!(
            when(crowd).sentence(),
            "When Tower or Eye sees Ana Prime or any Interceptor appear or at least 5 hostiles \
             with Ana Prime or any Interceptor within 5 jumps of your characters"
        );
        let blind = Watchers {
            of: vec![Sees::Blind],
            ..named.clone()
        };
        assert_eq!(
            when(blind.clone()).sentence(),
            "When Tower or Eye goes blind within 5 jumps of your characters"
        );
        // Who doesn't matter to what's blind or clear.
        let nobody = Watchers {
            pilots: Vec::new(),
            ship_classes: Vec::new(),
            ..blind
        };
        assert_eq!(when(nobody.clone()).problem(), None);
        let problem = |w: Watchers| when(w).problem();
        assert!(problem(Watchers {
            of: vec![Sees::Joins],
            ..nobody.clone()
        })
        .is_some());
        assert!(problem(Watchers {
            of: Vec::new(),
            ..named.clone()
        })
        .is_some());
        let few = Watchers {
            of: vec![Sees::AtLeast],
            hostiles: 1,
            ..named.clone()
        };
        assert!(problem(few).is_some());
        let far = Watchers {
            near: Near::System("Nowhere".into()),
            ..named
        };
        assert!(problem(far).is_some());
    }

    #[test]
    fn threats() {
        let when = |of: &[Watch]| {
            When::Threat(Threat {
                of: of.to_vec(),
                ..Default::default()
            })
        };
        assert_eq!(
            when(&[Watch::Local]).sentence(),
            "When a hostile shows up in Local"
        );
        assert_eq!(
            when(&[Watch::Grid, Watch::Local]).sentence(),
            "When a hostile shows up in Local or something new is on the overview"
        );
        let mut rule = Rule::new(when(&[Watch::Grid]), BuiltIn::Warning);
        assert_eq!((rule.urgency, rule.repeat_secs), (Urgency::Critical, 0));
        assert!(!rule.looks_up());
        rule.when = When::Threat(Threat {
            of: vec![Watch::Grid],
            names: true,
            ..Default::default()
        });
        assert!(rule.looks_up() && rule.then().contains("with who they are"));
        rule.popup = false;
        assert!(!rule.looks_up(), "nowhere to show it");
        rule.popup = true;
        let text = toml::to_string(&rule).unwrap();
        assert!(text.contains("of = [\"overview\"]"), "{text}");
        assert_eq!(toml::from_str::<Rule>(&text).unwrap(), rule);
        // Written before rats could be left out: they count.
        assert!(!text.contains("rats") && !rule.leaves_out_rats(Watch::Grid));
        let mut without = rule.clone();
        without.when = When::Threat(Threat {
            of: Watch::ALL.to_vec(),
            no_rats: true,
            ..Default::default()
        });
        assert_eq!(
            without.when.sentence(),
            "When a hostile shows up in Local or something new, other than rats, is on the overview"
        );
        let text = toml::to_string(&without).unwrap();
        assert_eq!(toml::from_str::<Rule>(&text).unwrap(), without);
        assert!(without.leaves_out_rats(Watch::Grid) && !without.leaves_out_rats(Watch::Local));
        let mut settings = AlertSettings {
            rules: vec![rule],
            ..Default::default()
        };
        assert_eq!(settings.threats(Watch::Grid).count(), 1);
        assert_eq!(settings.threats(Watch::Local).count(), 0);
        settings.rules[0].enabled = false;
        assert_eq!(settings.threats(Watch::Grid).count(), 0);
    }

    #[test]
    fn a_group_is_switched_off_together() {
        let mut settings = AlertSettings::default();
        for (group, enabled) in [
            (Some("Mining"), true),
            (None, true),
            (Some("Mining"), false),
        ] {
            let mut rule = Rule::new(When::Game(Game::default()), BuiltIn::Ping);
            rule.group = group.map(str::to_string);
            rule.enabled = enabled;
            settings.rules.push(rule);
        }
        assert_eq!(settings.groups(), ["Mining"]);
        assert_eq!(settings.active().count(), 2);
        settings.groups_off.push("Mining".into());
        assert_eq!(settings.active().count(), 1);
    }

    #[test]
    fn a_kind_is_switched_off_as_a_whole() {
        let threat = |of: Vec<Watch>| {
            let threat = Threat {
                of,
                ..Default::default()
            };
            Rule::new(When::Threat(threat), BuiltIn::Alarm)
        };
        let from_before = When::Game(Game {
            of: vec![Happening::Attacked],
            ..Default::default()
        });
        let mut settings = AlertSettings {
            rules: vec![
                threat(vec![Watch::Local]),
                threat(vec![Watch::Grid]),
                Rule::new(from_before, BuiltIn::Alarm),
                Rule::new(When::Chat(Chat::default()), BuiltIn::Ping),
            ],
            ..Default::default()
        };
        settings.rules[1].enabled = false;
        let before = settings.clone();
        assert!(settings.is_tackled_on());
        settings.switch_kind(Kind::Threat, false);
        settings.switch_kind(Kind::Threat, false);
        assert_eq!(settings.kinds_off, ["threat"]);
        let left: Vec<_> = settings.active().map(|r| Kind::of(&r.when)).collect();
        assert_eq!(left, [Kind::Chat]);
        assert!(!settings.is_tackled_on() && settings.tackled.on);
        assert!(Watch::ALL
            .into_iter()
            .all(|w| settings.threats(w).next().is_none()));
        // All is as it was: also what was off by itself.
        settings.switch_kind(Kind::Threat, true);
        assert_eq!(settings, before);
        settings.tackled.on = false;
        assert!(!settings.is_tackled_on());
    }

    #[test]
    fn a_kind_from_a_later_version_is_kept() {
        let text = r#"
            kinds_off = ["sovereignty", "mining"]
            [[rules]]
            when = { what = "game", of = ["attacked"] }
        "#;
        let mut read: AlertSettings = toml::from_str(text).unwrap();
        assert_eq!(read.active().count(), 1);
        assert!(!read.is_kind_on(Kind::Mining));
        read.switch_kind(Kind::Mining, true);
        let written = toml::to_string(&read).unwrap();
        assert!(
            written.contains(r#"kinds_off = ["sovereignty"]"#),
            "{written}"
        );
        read.kinds_off.clear();
        assert!(!toml::to_string(&read).unwrap().contains("kinds_off"));
    }

    #[test]
    fn a_notification_leads_to_its_rule() {
        let rule = |of: Happening| {
            let of = vec![of];
            let game = Game {
                of,
                ..Default::default()
            };
            Rule::new(When::Game(game), BuiltIn::Ping)
        };
        let mut settings = AlertSettings {
            rules: vec![rule(Happening::Attacked), rule(Happening::Decloaked)],
            ..Default::default()
        };
        let because = [reason(&settings.rules[1].when.sentence())];
        assert_eq!(settings.rule_for(&because), Some(&settings.rules[1]));
        settings.switch_kind(Kind::Threat, false);
        assert_eq!(settings.rule_for(&because), Some(&settings.rules[1]));
        assert_eq!(settings.rule_for(&[]), None);
        settings.rules[1] = rule(Happening::Invited);
        assert_eq!(settings.rule_for(&because), None);
    }

    #[test]
    fn a_config_is_written_and_read() {
        let mut settings = AlertSettings::default();
        let mut classes = intel(&[Reported::GateCamp], Near::System("HED-GP".into()), 1, 3);
        classes.ship_classes = vec!["Interdictor".into()];
        // Not there unless it's on: an older Dopamisk's is left as it was.
        let text = toml::to_string(&classes).unwrap();
        assert!(!text.contains("undocked"), "{text}");
        classes.undocked = true;
        settings.rules = vec![
            Rule::new(When::Intel(classes), BuiltIn::Alarm),
            Rule::new(
                When::Intel(intel(
                    &[Reported::Pilots],
                    Near::Character("Ben".into()),
                    0,
                    5,
                )),
                BuiltIn::Ping,
            ),
            Rule::new(When::Chat(Chat::default()), BuiltIn::Chime),
            Rule::new(When::Game(Game::default()), BuiltIn::Bell),
        ];
        settings.groups_off = vec!["Mining".into()];
        settings.popup.screen = Some("DP-1".into());
        settings.popup.spot = Spot::BottomLeft;
        settings.rules[3].sound = Some(Sound::File("/home/ana/horn.ogg".into()));
        settings.rules[2].urgency = Urgency::Low;
        settings.tackled.sound = None;
        let text = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(toml::from_str::<AlertSettings>(&text).unwrap(), settings);
        assert_eq!(text.matches("urgency").count(), 1, "{text}");
        // By hand, with only what's needed.
        let short = r#"
            [[rules]]
            popup = true
            sound = "alarm"
            when = { what = "intel", of = ["pilots"], near = { system = "HED-GP" }, to = 3 }
            [[rules]]
            when = { what = "game", of = ["scrambled", "out-of-charges"] }
        "#;
        let read: AlertSettings = toml::from_str(short).unwrap();
        assert_eq!(read.volume, 70);
        assert!(read.tackled.on, "also in a file from before it");
        assert_eq!(read.rules[0].sound, Some(Sound::BuiltIn(BuiltIn::Alarm)));
        assert!(read.rules[0].enabled && read.rules[0].repeat_secs == 60);
        let When::Intel(i) = &read.rules[0].when else {
            panic!("{:?}", read.rules[0].when);
        };
        assert_eq!((i.from, i.to, i.kills), (0, 3, true));
        assert!(!i.undocked);
    }

    #[test]
    fn a_rule_with_a_typo_is_left_out_and_kept() {
        let text = r#"
            volume = 300
            [[rules]]
            when = { what = "intel", of = ["pilot"] }
            [[rules]]
            when = { what = "game", of = ["scrambled"] }
            [[rules]]
            when = { what = "from-a-later-version", at = 3 }
        "#;
        let read: AlertSettings = toml::from_str(text).unwrap();
        assert_eq!((read.volume, read.rules.len()), (100, 1));
        assert_eq!(read.unread.len(), 2);
        let why = unread_because(&read.unread[0]);
        assert!(why.contains("pilot"), "{why}");
        let again = toml::to_string_pretty(&read).unwrap();
        assert!(again.contains("from-a-later-version") && again.contains("\"pilot\""));
        assert_eq!(toml::from_str::<AlertSettings>(&again).unwrap(), read);
    }

    #[test]
    fn an_alert_for_what_eve_notifies_of() {
        let toml = r#"
            popup = true
            repeat_secs = 3600
            when = { what = "eve", of = ["attacked", "running-low"] }
        "#;
        let rule: Rule = toml::from_str(toml).unwrap();
        let of = vec![Group::Attacked, Group::RunningLow];
        let types = Vec::new();
        assert_eq!(rule.when, When::Eve(Eve { of, types }));
        assert!(!toml::to_string(&rule).unwrap().contains("types"));
        assert_eq!(
            rule.when.sentence(),
            "When EVE notifies you of attacked structures or structures running low"
        );
        assert_eq!(
            rule.then(),
            "Show a notification, at most once in 1 hour for the same thing"
        );
        let wars = When::Eve(Eve::of(Pick::Group(Group::Wars)));
        assert_eq!(rule.when.usual_urgency(), Urgency::Critical);
        assert_eq!(wars.usual_urgency(), Urgency::Normal);
        assert_eq!(wars.usual_pause(), 3600);
        let none = When::Eve(Eve::default());
        assert!(none.problem().is_some() && wars.problem().is_none());
    }

    #[test]
    fn an_alert_for_single_types() {
        let toml = r#"
            popup = true
            when = { what = "eve", of = ["wars"], types = ["StructureFuelAlert"] }
        "#;
        let rule: Rule = toml::from_str(toml).unwrap();
        let When::Eve(eve) = &rule.when else {
            panic!("{rule:?}");
        };
        assert!(eve.asks(Group::RunningLow, "StructureFuelAlert"));
        assert!(eve.asks(Group::Wars, "WarDeclared"));
        assert!(!eve.asks(Group::RunningLow, "StructureWentLowPower"));
        assert_eq!(
            rule.when.sentence(),
            "When EVE notifies you of “Low on fuel” or wars"
        );
        // It's written as it was read.
        let again: Rule = toml::from_str(&toml::to_string(&rule).unwrap()).unwrap();
        assert_eq!(again, rule);

        let shield = Pick::within(Group::Attacked)[1];
        let one = When::Eve(Eve::of(shield));
        assert_eq!(one.usual_urgency(), Urgency::Critical);
        assert!(one.problem().is_none());
        // All but one of a group are too many to name.
        let mut most = Eve::of(Pick::Group(Group::Moons));
        most.put(Pick::within(Group::Moons)[0], false);
        let count = Pick::within(Group::Moons).len() - 1;
        let says = format!("When EVE notifies you of {count} kinds in Moon Mining");
        assert_eq!(When::Eve(most).sentence(), says);

        // The alert for all of what's picked, if it's on.
        let fuel = Pick::within(Group::RunningLow)[0];
        let rule = Rule {
            when: When::Eve(Eve::of(fuel)),
            ..rule
        };
        let mut settings = AlertSettings {
            rules: vec![rule.clone()],
            ..Default::default()
        };
        assert_eq!(settings.for_eve(fuel), Some(&rule));
        assert_eq!(settings.for_eve(Pick::Group(Group::RunningLow)), None);
        // It's still the one with all of its kind off.
        settings.switch_kind(Kind::Eve, false);
        assert_eq!(settings.for_eve(fuel), Some(&rule));
        settings.rules[0].enabled = false;
        assert_eq!(settings.for_eve(fuel), None);
    }

    #[test]
    fn a_place_chosen_before_they_were_dragged_is_kept() {
        let old = "[popup]\nscreen = \"DP-1\"\nspot = \"bottom-left\"\nside = 1900\nedge = 4\n\
                   secs = 20\n";
        let read: AlertSettings = toml::from_str(old).unwrap();
        let popup = PopupSettings {
            screen: Some("DP-1".into()),
            spot: Spot::BottomLeft,
            side: 1900,
            edge: 4,
            secs: 20,
        };
        assert_eq!(read.popup, popup);
        assert_eq!(
            toml::to_string(&read.popup).unwrap(),
            old.replace("[popup]\n", "")
        );
    }
}
