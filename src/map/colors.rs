//! The colours of systems by what they show, and their legends: data,
//! the same in every theme. The window's own come from its theme.

use super::intel::{Age, Layer};
use super::mining::{self, Sites};
use super::status::{Activity, Holder, Status};
use crate::eve_data::universe::Universe;
use crate::mining::settings::Filter;
use crate::scanner::thousands;
use crate::sovereignty::timer::{left, Timer};
use std::collections::{HashMap, HashSet};

/// What systems are coloured by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Security,
    Hostiles,
    Jumps,
    Kills,
    Pods,
    NpcKills,
    Sovereignty,
    /// Where its timers are, instead of who holds what: while they're
    /// listed. Not a filter of its own.
    Timers,
    Mining,
    JumpRange,
}

/// What's counted, from how many each colour is, and the colours.
type Scale = (fn(&Activity) -> u32, [u32; 5], [u32; 5]);

impl Mode {
    /// As they're listed: in groups.
    pub const GROUPS: [(&str, &[Mode]); 4] = [
        ("Travel", &[Mode::Security, Mode::Jumps, Mode::JumpRange]),
        (
            "Combat",
            &[Mode::Hostiles, Mode::Kills, Mode::Pods, Mode::NpcKills],
        ),
        ("Territory", &[Mode::Sovereignty]),
        ("Resources", &[Mode::Mining]),
    ];

    pub fn all() -> impl Iterator<Item = Mode> {
        Mode::GROUPS
            .into_iter()
            .flat_map(|(_, modes)| modes.iter().copied())
    }

    /// What else players call it: a search finds it by that.
    pub fn finds(self) -> &'static str {
        match self {
            Mode::Hostiles => "intel reds",
            Mode::Jumps => "traffic",
            Mode::Kills => "kills",
            Mode::Pods => "capsules kills",
            Mode::NpcKills => "rats ratting",
            Mode::Sovereignty => "alliances holders timers contested campaigns fights hubs entosis",
            Mode::Mining => "ore ice belts",
            Mode::Timers | Mode::Security | Mode::JumpRange => "",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Security => "Security Status",
            Mode::Hostiles => "Hostiles",
            Mode::Jumps => "Jumps (Last Hour)",
            Mode::Kills => "Ships Destroyed (Last Hour)",
            Mode::Pods => "Pods Destroyed (Last Hour)",
            Mode::NpcKills => "NPC Kills (Last Hour)",
            Mode::Sovereignty => "Sovereignty",
            Mode::Timers => "Sovereignty Timers",
            Mode::Mining => "Mining",
            Mode::JumpRange => "Jump Range",
        }
    }

    /// In config.toml.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Security => "security",
            Mode::Hostiles => "hostiles",
            Mode::Jumps => "jumps",
            Mode::Kills => "kills",
            Mode::Pods => "pods",
            Mode::NpcKills => "npc-kills",
            Mode::Sovereignty => "sovereignty",
            Mode::Timers => "sovereignty-timers",
            Mode::Mining => "mining",
            Mode::JumpRange => "jump-range",
        }
    }

    /// The filter it belongs to.
    pub fn filter(self) -> Mode {
        match self {
            Mode::Timers => Mode::Sovereignty,
            mode => mode,
        }
    }

    pub fn from_key(key: &str) -> Option<Mode> {
        Mode::all().find(|m| m.key() == key)
    }

    /// Whether what's in a system's circle needs a line that says what it
    /// is. The sites of Mining have their names.
    pub fn says_inside(self) -> bool {
        use Mode::*;
        !matches!(self, Security | JumpRange | Mining)
    }

    /// Whether EVE has to be asked for it.
    pub fn needs_status(self) -> bool {
        !matches!(
            self,
            Mode::Security | Mode::Hostiles | Mode::Timers | Mode::Mining | Mode::JumpRange
        )
    }

    /// Whether it's a count, which can be 0.
    pub fn is_count(self) -> bool {
        self.scale().is_some()
    }

    /// How many there are of what it counts, and the colour that has on the
    /// map, if any.
    pub fn counted(self, activity: &Activity) -> Option<(u32, Option<u32>)> {
        let (count, from, colors) = self.scale()?;
        let n = count(activity);
        Some((n, step(&from, &colors, n)))
    }

    fn scale(self) -> Option<Scale> {
        match self {
            Mode::Jumps => Some((|a| a.jumps, [1, 10, 25, 50, 250], BUSY)),
            Mode::Kills => Some((|a| a.ships, [1, 3, 5, 10, 25], BUSY)),
            Mode::Pods => Some((|a| a.pods, [1, 3, 5, 10, 25], BUSY)),
            Mode::NpcKills => Some((|a| a.npc_kills, [1, 50, 200, 500, 1000], BUSY)),
            _ => None,
        }
    }
}

/// From few to many, as the client colours what it counts: yellow to
/// orange, measured on its map for up to 64 jumps. The last is ours, for
/// what's busier than that (docs/design.md).
const BUSY: [u32; 5] = [0xEDBE31, 0xEFAF2D, 0xEC9C26, 0xEF831F, 0xE8691A];

/// A number's, on any of these: whichever is read better.
pub const INKS: [u32; 2] = [0x000000, 0xFFFFFF];

/// All that a number is ever on.
#[cfg(test)]
pub fn filled() -> impl Iterator<Item = u32> {
    BUSY.into_iter()
        .chain(HOT)
        .chain([AVAILABLE, MINED])
        .chain(STARTS)
}

/// Hostiles, each brighter than the last, so it reads without telling hues
/// apart.
const HOT: [u32; 5] = [0x8A2A2A, 0xBF3B2B, 0xE8622C, 0xF79A3E, 0xFFE08A];

/// From how many hostiles each of `HOT` is.
const HOSTILES: [u32; 5] = [1, 2, 3, 5, 10];

/// Intel by its age; a system said to be clear has the theme's colour.
pub fn age_color(age: Age) -> u32 {
    match age {
        Age::New => 0xFF5056,
        Age::Recent => 0xF79A3E,
        Age::Old => 0xA8825C,
    }
}

/// A wormhole's icon: nothing else on the map is violet.
pub const WORMHOLE: u32 = 0xB79BFF;
/// What's about a sovereignty fight that runs, on every theme: no intel is
/// blue, nor is danger.
pub const CONTESTED: u32 = 0x62b5f0;

/// How much of that colour it has, by how long ago it was reported, in
/// seconds: it may be gone since.
pub fn wormhole_strength(age: i64) -> f32 {
    match age / 3600 {
        0..=1 => 1.0,
        2..=7 => 0.8,
        _ => 0.62,
    }
}

/// Who holds a system, as the client colours them: by the remainder of
/// their ID, alliances and factions alike. Measured on its map
/// (docs/design.md), as EVE doesn't publish it.
const HOLDERS: [u32; 11] = [
    0x006D32, 0x159B4C, 0x6DC367, 0xE83163, 0xB1D672, 0xDA685E, 0xCDDB8C, 0xE4723F, 0xE2AD61,
    0xE6D48F, 0xE2E2B7,
];
/// The factions with a colour of their own there.
const FACTIONS: [(u64, u32); 7] = [
    (500001, 0x00B5CB), // Caldari State
    (500002, 0xEB3843), // Minmatar Republic
    (500003, 0xDEBF12), // Amarr Empire
    (500004, 0x43B566), // Gallente Federation
    (500006, 0xC8C5A7), // CONCORD Assembly
    (500010, 0xD74400), // Guristas Pirates
    (500011, 0xE1CFAB), // Angel Cartel
];

/// The client's, measured on its map of ore anomalies (docs/design.md).
/// One is much brighter than the other: they read without telling hues
/// apart.
pub(super) const AVAILABLE: u32 = 0x98C9D3;
pub(super) const MINED: u32 = 0x45676F;

const START: u32 = 0x399AEB;
const IN_RANGE: u32 = 0x71E754;

/// A timer that starts later, within a day, and within an hour: the sooner,
/// the brighter. A fight that runs is [`CONTESTED`].
const STARTS: [u32; 3] = [0x2F5A7A, 0x4C93C8, 0xA5D8FF];
const STARTS_SAID: [&str; 3] = [LATER_SAID, "Starts within a day", SOON_SAID];

/// The same words in every legend.
pub const RUNS_SAID: &str = "Sovereignty fight running";
pub const SOON_SAID: &str = "Starts within 1 hour";
pub const LATER_SAID: &str = "Starts later";

const HOUR: i64 = 3600;

fn starts_in(timer: &Timer, now: i64) -> usize {
    match timer.start - now {
        secs if secs <= HOUR => 2,
        secs if secs <= 24 * HOUR => 1,
        _ => 0,
    }
}

pub fn timer_color(timer: &Timer, now: i64) -> u32 {
    match timer.is_running(now) {
        true => CONTESTED,
        false => STARTS[starts_in(timer, now)],
    }
}

/// The sovereignty timers, who defends by their IDs, and the time.
#[derive(Clone, Copy, Default)]
pub struct Contested<'a> {
    pub timers: &'a [Timer],
    pub names: Option<&'a HashMap<u64, String>>,
    pub now: i64,
}

/// Everything a system's colour may depend on.
pub struct Inputs<'a> {
    pub data: &'a Universe,
    pub status: &'a Status,
    pub intel: &'a Layer,
    /// Where a jump starts, and the light years to each system in range.
    pub reach: Option<(usize, &'a HashMap<usize, f32>)>,
    pub sites: &'a Sites,
    pub filter: Filter,
    /// The ores there's a picture of: one that's available has that instead
    /// of words by its system's name.
    pub pictured: &'a [u32],
    pub contested: Contested<'a>,
}

/// What's in a system's circle, once that's big enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inside {
    Count(u32),
    /// Its logo.
    Holder(Holder),
    /// A fight starts in so many seconds.
    Starts(i64),
    /// It runs: the defender's share in percent, if EVE says.
    Runs(Option<u32>),
}

impl Inside {
    pub fn of_timer(timer: &Timer, now: i64) -> Inside {
        match timer.is_running(now) {
            true => Inside::Runs(timer.score_at(now)),
            false => Inside::Starts(timer.start - now),
        }
    }

    pub fn is_timer(self) -> bool {
        matches!(self, Inside::Starts(_) | Inside::Runs(_))
    }

    /// Whether the fight runs, or starts within the hour.
    pub fn is_near(self) -> bool {
        matches!(self, Inside::Runs(_) | Inside::Starts(..=HOUR))
    }

    /// What's in the circle of a timer: the first of these that fits.
    pub fn timer_words(self) -> Vec<String> {
        match self {
            Inside::Starts(secs) => vec![match (secs.max(1) + 59) / 60 {
                minutes @ ..60 => format!("{minutes}m"),
                minutes @ ..6000 => format!("{}h", minutes / 60),
                minutes => format!("{}d", minutes / 1440),
            }],
            Inside::Runs(Some(score)) => vec![format!("{score}%"), score.to_string()],
            _ => Vec::new(),
        }
    }
}

/// A number in a circle, the first of these that `fits`: whole, in thousands
/// with a decimal, or without.
pub fn short_count(n: u32, fits: impl Fn(&str) -> bool) -> String {
    let rounded = format!("{}k", (n + 500) / 1000);
    let whole = (n < 10_000).then(|| n.to_string());
    let decimal = (1000..9950).contains(&n).then(|| {
        let tenths = (n + 50) / 100;
        format!("{}.{}k", tenths / 10, tenths % 10)
    });
    let found = whole
        .iter()
        .chain(&decimal)
        .find(|said| fits(said))
        .cloned();
    match whole {
        Some(whole) if n < 1000 => whole,
        _ => found.unwrap_or(rounded),
    }
}

/// The colours of one mode, worked out once for all systems.
#[derive(Default)]
pub struct Painted {
    /// By the system's index; None when there's nothing to show.
    pub systems: Vec<Option<u32>>,
    /// The same of what's in their circles; empty for a mode without.
    pub inside: Vec<Option<Inside>>,
    pub legend: Vec<(u32, String)>,
    pub hollow: Hollow,
    /// The constellations where a fight runs: its command nodes are there.
    pub fights: HashSet<u32>,
}

/// What isn't known for sure: drawn as a ring instead of a disc.
#[derive(Default)]
pub struct Hollow {
    pub systems: HashSet<usize>,
    pub legend: Option<(u32, String)>,
}

impl Painted {
    /// `shown` are the systems of the chart: a legend of who holds them
    /// names those that hold most of it.
    pub fn new(mode: Mode, inputs: &Inputs, shown: &[usize]) -> Painted {
        let all = 0..inputs.data.systems.len();
        if let Some((count, from, colors)) = mode.scale() {
            let activity = inputs.status.activity.as_ref();
            // Once EVE answered, whoever it has nothing of has 0.
            let there = |i: usize| Some(activity?.get(&i).map_or(0, count));
            let color = |i: usize| step(&from, &colors, there(i)?);
            return Painted {
                systems: all.clone().map(color).collect(),
                inside: all.map(|i| there(i).map(Inside::Count)).collect(),
                legend: activity.map_or(Vec::new(), |_| steps(&from, &colors)),
                ..Painted::default()
            };
        }
        let tenths = |&i: &usize| {
            let security = rounded_security(inputs.data.systems[i].security);
            (security.max(0.0) * 10.0).round() as i32
        };
        let present: HashSet<i32> = shown.iter().map(tenths).collect();
        match mode {
            Mode::Hostiles => {
                let of = |i: usize| inputs.intel.get(&i);
                // A camp or a spike is as bad as more of them, but the
                // number is of those somebody saw.
                let seen = |i: usize| Some(of(i)?.crowd.hostiles).filter(|&n| n > 0);
                Painted {
                    systems: (all.clone())
                        .map(|i| step(&HOSTILES, &HOT, of(i)?.danger))
                        .collect(),
                    inside: all.map(|i| seen(i).map(Inside::Count)).collect(),
                    legend: steps(&HOSTILES, &HOT),
                    ..Painted::default()
                }
            }
            Mode::Timers => timers(inputs, shown),
            Mode::Sovereignty => Painted {
                fights: fights(&inputs.contested, inputs.data),
                ..sovereignty(inputs.status, all.len(), shown)
            },
            Mode::Mining => mining::paint(inputs.sites, inputs.filter, all.len(), shown),
            Mode::JumpRange => {
                let color = |i: usize| match inputs.reach {
                    Some((from, _)) if from == i => Some(START),
                    Some((_, reach)) if reach.contains_key(&i) => Some(IN_RANGE),
                    _ => None,
                };
                let legend = match inputs.reach {
                    Some((from, reach)) => vec![
                        (START, inputs.data.systems[from].name.clone()),
                        (IN_RANGE, format!("In range ({})", reach.len())),
                    ],
                    None => Vec::new(),
                };
                Painted {
                    systems: all.map(color).collect(),
                    legend,
                    ..Painted::default()
                }
            }
            _ => Painted {
                systems: (inputs.data.systems.iter())
                    .map(|s| Some(security_color(s.security)))
                    .collect(),
                // Only what's there: most regions have a few of them.
                legend: (0..=10)
                    .rev()
                    .filter(|tenths| present.contains(tenths))
                    .map(|tenths| tenths as f32 / 10.0)
                    .map(|s| (security_color(s), format!("{s:.1}")))
                    .collect(),
                ..Painted::default()
            },
        }
    }

    /// What's in the circle of a system.
    pub fn inside(&self, system: usize) -> Option<Inside> {
        self.inside.get(system).copied().flatten()
    }
}

fn step(from: &[u32; 5], colors: &[u32; 5], n: u32) -> Option<u32> {
    Some(colors[from.iter().rposition(|&f| n >= f)?])
}

fn steps(from: &[u32; 5], colors: &[u32; 5]) -> Vec<(u32, String)> {
    (0..from.len())
        .map(|i| (colors[i], step_name(from, i)))
        .collect()
}

/// A line under a system's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// It's what one looks for.
    pub stands_out: bool,
    /// What's mined there, to draw before it, and whether it's gone.
    pub ore: Option<(u32, bool)>,
}

impl Note {
    pub fn quiet(text: String) -> Note {
        Note {
            text,
            stands_out: false,
            ore: None,
        }
    }
}

/// What a system's colour stands for, in words, for under its name; `all`
/// there is to say if it's pointed at.
pub fn notes(mode: Mode, inputs: &Inputs, system: usize, all: bool, now: i64) -> Vec<Note> {
    if mode == Mode::Mining {
        let say = if all { mining::all } else { mining::short };
        let sites = inputs.sites.get(&system);
        let say = |s: &Vec<_>| say(s, inputs.filter, inputs.pictured, now);
        return sites.map_or(Vec::new(), say);
    }
    // What a number or a logo in the circle is.
    let full = all && mode.says_inside();
    let note = note(mode, inputs, system, all).map(|text| Note {
        stands_out: full,
        ..Note::quiet(text)
    });
    note.into_iter().collect()
}

/// What so many are, of those a mode counts: jumps there, not how far it is.
pub fn said_of(mode: Mode, n: u32) -> String {
    let (what, did) = match mode {
        Mode::Jumps => ("jump", "through this system"),
        Mode::NpcKills => ("NPC", "killed here"),
        Mode::Pods => ("pod", "destroyed here"),
        _ => ("ship", "destroyed here"),
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{} {what}{s} {did} in the last hour", thousands(n.into()))
}

fn note(mode: Mode, inputs: &Inputs, system: usize, all: bool) -> Option<String> {
    if let Some((count, ..)) = mode.scale() {
        let n = inputs
            .status
            .activity
            .as_ref()?
            .get(&system)
            .map_or(0, count);
        // The number is in its circle.
        return all.then(|| said_of(mode, n));
    }
    match mode {
        Mode::Sovereignty => {
            let holder = inputs.status.holders.as_ref()?.get(&system)?;
            let name = inputs.status.names.get(holder)?;
            Some(match all {
                true => format!("Sovereignty: {name}"),
                false => name.clone(),
            })
        }
        // Else the circle says it.
        Mode::Timers if all => {
            let mut timers = inputs.contested.timers.iter();
            let timer = timers.find(|t| t.system == system)?;
            Some(timer_says(timer, &inputs.contested))
        }
        Mode::JumpRange => {
            let far = inputs.reach?.1.get(&system)?;
            Some(format!("{far:.2} ly"))
        }
        _ => None,
    }
}

fn step_name(from: &[u32], i: usize) -> String {
    match from.get(i + 1) {
        Some(next) if next - 1 == from[i] => from[i].to_string(),
        Some(next) => format!("{}–{}", from[i], next - 1),
        None => format!("{}+", from[i]),
    }
}

/// The most holders a legend names.
const LEGEND: usize = 8;

fn sovereignty(status: &Status, systems: usize, shown: &[usize]) -> Painted {
    let Some(holders) = &status.holders else {
        return Painted {
            systems: vec![None; systems],
            ..Painted::default()
        };
    };
    let mut held: HashMap<Holder, usize> = HashMap::new();
    for holder in shown.iter().filter_map(|i| holders.get(i)) {
        *held.entry(*holder).or_default() += 1;
    }
    let mut held: Vec<(Holder, usize)> = held.into_iter().collect();
    held.sort_by_key(|&(holder, n)| (std::cmp::Reverse(n), holder));
    let name = |h: &Holder| status.names.get(h).cloned().unwrap_or("Unknown".into());
    held.truncate(LEGEND);
    // Those with the same colour are together, where the biggest is.
    let colors: Vec<u32> = held.iter().map(|h| holder_color(h.0)).collect();
    held.sort_by_key(|h| colors.iter().position(|&c| c == holder_color(h.0)));
    let legend = held
        .iter()
        .map(|(h, n)| (holder_color(*h), format!("{} ({n})", name(h))));
    Painted {
        legend: legend.collect(),
        systems: (0..systems)
            .map(|i| holders.get(&i).map(|&h| holder_color(h)))
            .collect(),
        inside: (0..systems)
            .map(|i| holders.get(&i).map(|&h| Inside::Holder(h)))
            .collect(),
        ..Painted::default()
    }
}

/// The constellations where a fight runs.
fn fights(contested: &Contested, data: &Universe) -> HashSet<u32> {
    let running = (contested.timers.iter()).filter(|t| t.is_running(contested.now));
    running
        .map(|t| data.systems[t.system].constellation)
        .collect()
}

/// Those of each system, and a legend of what there is of them on the chart.
fn timers(inputs: &Inputs, shown: &[usize]) -> Painted {
    let Contested { timers, now, .. } = inputs.contested;
    let systems = &inputs.data.systems;
    let mut painted = Painted {
        systems: vec![None; systems.len()],
        inside: vec![None; systems.len()],
        fights: fights(&inputs.contested, inputs.data),
        ..Painted::default()
    };
    // The first to start has the circle.
    for timer in timers.iter().rev() {
        painted.systems[timer.system] = Some(timer_color(timer, now));
        painted.inside[timer.system] = Some(Inside::of_timer(timer, now));
    }
    let there: HashSet<u32> = (shown.iter())
        .filter_map(|&system| painted.systems[system])
        .collect();
    let starts = STARTS.into_iter().zip(STARTS_SAID).rev();
    painted.legend = starts
        .filter(|(ink, _)| there.contains(ink))
        .map(|(ink, said)| (ink, said.to_string()))
        .collect();
    let runs = || (CONTESTED, RUNS_SAID.to_string());
    painted.hollow.legend = there.contains(&CONTESTED).then(runs);
    painted
}

/// "Sample Coalition defends in 1d 7h", or its score once it runs.
pub fn timer_says(timer: &Timer, contested: &Contested) -> String {
    let now = contested.now;
    let name = timer.defender.and_then(|id| contested.names?.get(&id));
    let (running, score) = (timer.is_running(now), timer.score_at(now));
    let score = score.map_or(String::new(), |score| format!(", {score}%"));
    match (name, running) {
        (Some(name), true) => format!("{name} defends{score}"),
        (Some(name), false) => format!("{name} defends in {}", left(timer.start - now)),
        (None, true) => format!("Sovereignty Hub contested{score}"),
        (None, false) => format!("Sovereignty Hub contested in {}", left(timer.start - now)),
    }
}

fn holder_color(holder: Holder) -> u32 {
    let id = holder.id();
    let own = FACTIONS.iter().find(|f| f.0 == id);
    own.map_or(HOLDERS[(id % HOLDERS.len() as u64) as usize], |f| f.1)
}

/// Security status as the game shows it: rounded to one decimal, except
/// that anything above 0.0 and up to 0.05 shows as 0.1.
pub fn rounded_security(security: f32) -> f32 {
    if security > 0.0 && security <= 0.05 {
        0.1
    } else {
        // Never -0.0.
        (security * 10.0).round() / 10.0 + 0.0
    }
}

/// The client's security colours (docs/design.md).
pub fn security_color(security: f32) -> u32 {
    // Tenths, so 0.5 compares as 5 without float trouble.
    match (rounded_security(security) * 10.0).round() as i32 {
        10.. => 0x2C75E1,
        9 => 0x399AEB,
        8 => 0x4ECEF8,
        7 => 0x60DBA3,
        6 => 0x71E754,
        5 => 0xF5FF83,
        4 => 0xDC6C06,
        3 => 0xCE440F,
        2 => 0xBB1116,
        1 => 0x731F1F,
        _ => 0x8D3163,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{intel::Intel, jump_range};

    #[test]
    fn a_wormhole_is_seen_in_every_theme() {
        use crate::panel::tokens::{Rgb, Tokens, NORD, PRESETS};
        for seeds in PRESETS.iter().map(|p| p.seeds).chain([NORD]) {
            for t in [Tokens::tinted(&seeds), Tokens::neutral(&seeds)] {
                let violet = Rgb(WORMHOLE);
                for on in [t.map_background, t.surface, t.surface_popup, t.hover] {
                    assert!(violet.contrast(on) >= 4.5, "{seeds:?}");
                }
                let old = (t.map_background).mix(violet, wormhole_strength(86_400));
                assert!(old.contrast(t.map_background) >= 3.0, "{seeds:?}");
            }
        }
    }

    #[test]
    fn security_colours_follow_the_client() {
        assert_eq!(security_color(0.946), 0x399AEB);
        assert_eq!(security_color(0.46), 0xF5FF83);
        assert_eq!(security_color(0.04), 0x731F1F);
        assert_eq!(security_color(0.0), 0x8D3163);
        assert_eq!(security_color(-0.6), 0x8D3163);
        assert_eq!(security_color(1.0), 0x2C75E1);
    }

    #[test]
    fn the_legend_has_the_security_that_is_there() {
        let data = crate::eve_data::universe();
        let shown = ["Jita", "HED-GP", "Amamake"].map(|name| data.find(name).unwrap());
        let painted = paint(Mode::Security, &Status::default(), &shown);
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["0.9", "0.4", "0.0"]);
    }

    fn paint(mode: Mode, status: &Status, shown: &[usize]) -> Painted {
        let data = crate::eve_data::universe();
        let inputs = Inputs {
            data,
            status,
            intel: &Layer::new(),
            reach: None,
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested::default(),
        };
        Painted::new(mode, &inputs, shown)
    }

    #[test]
    fn counts_fall_in_steps() {
        let of = |jumps| Activity {
            jumps,
            ..Default::default()
        };
        let status = Status {
            activity: Some([(0, of(0)), (1, of(9)), (2, of(10)), (3, of(5000))].into()),
            ..Default::default()
        };
        let painted = paint(Mode::Jumps, &status, &[]);
        assert_eq!(
            painted.systems[..5],
            [None, Some(BUSY[0]), Some(BUSY[1]), Some(BUSY[4]), None]
        );
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["1–9", "10–24", "25–49", "50–249", "250+"]);
        let inputs = Inputs {
            data: crate::eve_data::universe(),
            status: &status,
            intel: &Layer::new(),
            reach: None,
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested::default(),
        };
        let said = |system| note(Mode::Jumps, &inputs, system, true);
        let nine = Some("9 jumps through this system in the last hour".into());
        let none = Some("0 jumps through this system in the last hour".into());
        assert_eq!((said(0), said(1)), (none, nine));
        assert!(said(3).unwrap().starts_with("5,000 jumps"));
        // Its circle has the number.
        assert_eq!(note(Mode::Jumps, &inputs, 1, false), None);
        let inside = |system| painted.inside(system);
        let counts = [0, 1, 4].map(inside);
        assert_eq!(counts, [0, 9, 0].map(|n| Some(Inside::Count(n))));
        // Nothing to explain before EVE answered.
        let unknown = paint(Mode::Jumps, &Status::default(), &[]);
        assert!(unknown.legend.is_empty() && unknown.systems.iter().all(Option::is_none));
        assert_eq!(unknown.inside(0), None, "not 0");
    }

    #[test]
    fn a_number_is_as_long_as_its_circle_has_room_for() {
        let said = |n, most: usize| short_count(n, |said| said.len() <= most);
        let of = |most| [7, 612, 1284, 9870, 12_840].map(|n| said(n, most));
        assert_eq!(of(4), ["7", "612", "1284", "9870", "13k"]);
        assert_eq!(of(3), ["7", "612", "1k", "10k", "13k"]);
        // Never one that isn't there, nor "10.0k".
        assert_eq!((said(612, 1), said(9960, 3)), ("612".into(), "10k".into()));
        assert_eq!(short_count(1284, |said| said.contains('.')), "1.3k");
    }

    #[test]
    fn what_is_counted_goes_from_yellow_to_orange() {
        let [red, green, blue] = [16, 8, 0].map(|by| BUSY.map(|c| c >> by & 0xFF));
        assert!(green.is_sorted_by(|few, many| few > many));
        // Orange to the end: red is new intel.
        assert!(red.iter().all(|&r| r > 0xE0) && green[4] > 0x60);
        assert!(blue.iter().all(|&b| b < 0x40));
        // Pods aren't ships.
        let pods = Activity {
            pods: 9,
            ..Default::default()
        };
        let ship = Activity { ships: 1, ..pods };
        let status = Status {
            activity: Some([(0, pods), (1, ship)].into()),
            ..Default::default()
        };
        let painted = paint(Mode::Kills, &status, &[]);
        assert_eq!(painted.systems[..2], [None, Some(BUSY[0])]);
        let inputs = Inputs {
            data: crate::eve_data::universe(),
            status: &status,
            intel: &Layer::new(),
            reach: None,
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested::default(),
        };
        let said = |system| note(Mode::Kills, &inputs, system, true);
        let one = Some("1 ship destroyed here in the last hour".into());
        let none = Some("0 ships destroyed here in the last hour".into());
        assert_eq!((said(0), said(1)), (none, one));
        // They have a filter of their own.
        let nine = Some("9 pods destroyed here in the last hour".into());
        assert_eq!(note(Mode::Pods, &inputs, 0, true), nine);
    }

    #[test]
    fn holders_have_their_colour_in_the_client() {
        for (holder, color) in [
            (Holder::Alliance(498125261), 0xE4723F),  // Test
            (Holder::Alliance(1042504553), 0x6DC367), // Solyaris Chtonium
            (Holder::Faction(500018), 0x6DC367),      // Mordu's Legion Command
            (Holder::Faction(500016), 0x006D32),      // Servant Sisters of EVE
            (Holder::Faction(500001), 0x00B5CB),      // Caldari State
        ] {
            assert_eq!(holder_color(holder), color, "{holder:?}");
        }
    }

    #[test]
    fn a_legend_has_those_of_one_colour_together() {
        // 11 and 22 have the same.
        let held = [(11, 5), (12, 4), (13, 3), (22, 2), (14, 1)];
        let held = held.map(|(id, n)| std::iter::repeat_n(Holder::Alliance(id), n));
        let holders: HashMap<usize, Holder> = held.into_iter().flatten().enumerate().collect();
        let status = Status {
            holders: Some(holders),
            names: [(Holder::Alliance(22), "Second".to_string())].into(),
            ..Default::default()
        };
        let said = |shown: &[usize]| -> Vec<(u32, String)> {
            paint(Mode::Sovereignty, &status, shown).legend
        };
        let all: Vec<usize> = (0..15).collect();
        let counts: Vec<String> = said(&all).into_iter().map(|l| l.1).collect();
        assert_eq!(
            counts,
            [
                "Unknown (5)",
                "Second (2)",
                "Unknown (4)",
                "Unknown (3)",
                "Unknown (1)"
            ]
        );
        assert_eq!(said(&all)[0].0, said(&all)[1].0);
        // Of the systems shown only.
        assert_eq!(said(&[12, 13]), [(HOLDERS[0], "Second (2)".to_string())]);
    }

    #[test]
    fn a_timer_has_its_time_then_its_score() {
        let data = crate::eve_data::universe();
        let (now, minute) = (1_000_000, 60);
        let timer = |id, system, minutes: i64, score| Timer {
            id,
            system,
            start: now + minutes * minute,
            defender: Some(7),
            score,
        };
        let timers = [
            timer(1, 0, -5, Some(81)),
            timer(2, 1, -5, None),
            timer(3, 2, 40, Some(60)),
            timer(4, 3, 310, Some(60)),
            timer(5, 4, 1865, Some(60)),
        ];
        let names = [(7, "Example Alliance".to_string())].into();
        let status = Status::default();
        let inputs = Inputs {
            data,
            status: &status,
            intel: &Layer::new(),
            reach: None,
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested {
                timers: &timers,
                names: Some(&names),
                now,
            },
        };
        let painted = Painted::new(Mode::Timers, &inputs, &[0, 2, 5]);
        let [later, day, hour] = STARTS.map(Some);
        let colors = [Some(CONTESTED), Some(CONTESTED), hour, day, later, None];
        assert_eq!(painted.systems[..6], colors);
        let words = |system| painted.inside(system).map(Inside::timer_words);
        let first = |system| words(system).unwrap().into_iter().next();
        assert_eq!(words(0).unwrap(), ["81%", "81"]);
        assert_eq!(first(1), None);
        assert_eq!([2, 3, 4].map(|s| first(s).unwrap()), ["40m", "5h", "31h"]);
        let near = [0, 1, 2, 3, 4].map(|s| painted.inside(s).unwrap().is_near());
        assert_eq!(near, [true, true, true, false, false]);
        // Only what's on the chart.
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["Starts within 1 hour"]);
        assert!(painted.hollow.legend.is_some());
        let there = [0, 1].map(|s| data.systems[s].constellation);
        assert_eq!(painted.fights, there.into());
        // They're lit among the holders too, also before EVE said who.
        let lit = |mode| Painted::new(mode, &inputs, &[]).fights;
        assert_eq!(lit(Mode::Sovereignty), there.into());
        assert!(lit(Mode::Jumps).is_empty());
        let said = |system| note(Mode::Timers, &inputs, system, true);
        assert_eq!(said(0).unwrap(), "Example Alliance defends, 81%");
        assert_eq!(said(1).unwrap(), "Example Alliance defends");
        assert_eq!(said(4).unwrap(), "Example Alliance defends in 1d 7h");
        assert_eq!(
            (said(5), note(Mode::Timers, &inputs, 0, false)),
            (None, None)
        );
    }

    #[test]
    fn hostiles_by_how_many() {
        let intel = |count| Intel {
            time: 0,
            crowd: Default::default(),
            only_friends: false,
            danger: count,
            clear: count == 0,
            lines: vec![],
            ships: vec![],
        };
        let mut camp = intel(4);
        camp.crowd.hostiles = 1;
        let inputs = Inputs {
            data: crate::eve_data::universe(),
            status: &Status::default(),
            intel: &[(0, intel(0)), (1, camp), (2, intel(30))].into(),
            reach: None,
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested::default(),
        };
        let painted = Painted::new(Mode::Hostiles, &inputs, &[]);
        assert_eq!(
            painted.systems[..4],
            [None, Some(HOT[2]), Some(HOT[4]), None]
        );
        // A spike that nobody counted has no number.
        let inside = [0, 1, 2].map(|system| painted.inside(system));
        assert_eq!(inside, [None, Some(Inside::Count(1)), None]);
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["1", "2", "3–4", "5–9", "10+"]);
    }

    #[test]
    fn a_jump_starts_somewhere() {
        let data = crate::eve_data::universe();
        let from = data.find("Amamake").unwrap();
        let reach = jump_range::reach(data, from, 6.0);
        let inputs = Inputs {
            data,
            status: &Status::default(),
            intel: &Layer::new(),
            reach: Some((from, &reach)),
            sites: &Sites::new(),
            filter: Filter::All,
            pictured: &[],
            contested: Contested::default(),
        };
        let painted = Painted::new(Mode::JumpRange, &inputs, &[]);
        assert_eq!(painted.systems[from], Some(START));
        assert_eq!(note(Mode::JumpRange, &inputs, from, false), None);
        let (near, far) = reach.iter().next().unwrap();
        let said = note(Mode::JumpRange, &inputs, *near, false).unwrap();
        assert_eq!(said, format!("{far:.2} ly"));
        let green = painted
            .systems
            .iter()
            .filter(|c| **c == Some(IN_RANGE))
            .count();
        assert_eq!(green, reach.len());
        for mode in Mode::all() {
            assert_eq!(Mode::from_key(mode.key()), Some(mode));
        }
    }
}
