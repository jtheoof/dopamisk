//! The colours of systems by what they show, and their legends: data,
//! the same in every theme. The window's own come from its theme.

use super::intel::{Age, Layer};
use super::status::{Activity, Holder, Status};
use crate::eve_data::universe::Universe;
use std::collections::{HashMap, HashSet};

/// What systems are coloured by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Security,
    Hostiles,
    Jumps,
    Kills,
    NpcKills,
    Sovereignty,
    JumpRange,
}

/// What's counted, from how many each colour is, and the colours.
type Scale = (fn(&Activity) -> u32, [u32; 5], [u32; 5]);

impl Mode {
    pub const ALL: [Mode; 7] = [
        Mode::Security,
        Mode::Hostiles,
        Mode::Jumps,
        Mode::Kills,
        Mode::NpcKills,
        Mode::Sovereignty,
        Mode::JumpRange,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Security => "Security Status",
            Mode::Hostiles => "Hostiles",
            Mode::Jumps => "Jumps (Last Hour)",
            Mode::Kills => "Ships Destroyed (Last Hour)",
            Mode::NpcKills => "NPC Kills (Last Hour)",
            Mode::Sovereignty => "Sovereignty",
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
            Mode::NpcKills => "npc-kills",
            Mode::Sovereignty => "sovereignty",
            Mode::JumpRange => "jump-range",
        }
    }

    pub fn from_key(key: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == key)
    }

    /// Whether EVE has to be asked for it.
    pub fn needs_status(self) -> bool {
        !matches!(self, Mode::Security | Mode::Hostiles | Mode::JumpRange)
    }

    fn scale(self) -> Option<Scale> {
        match self {
            Mode::Jumps => Some((|a| a.jumps, [1, 10, 25, 50, 250], BUSY)),
            Mode::Kills => Some((|a| a.ships, [1, 3, 5, 10, 25], BUSY)),
            Mode::NpcKills => Some((|a| a.npc_kills, [1, 50, 200, 500, 1000], BUSY)),
            _ => None,
        }
    }
}

/// From few to many, as the client colours what it counts: yellow to
/// orange, measured on its map for up to 64 jumps. The last is ours, for
/// what's busier than that (docs/design.md).
const BUSY: [u32; 5] = [0xEDBE31, 0xEFAF2D, 0xEC9C26, 0xEF831F, 0xE8691A];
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

/// Alliances' colours in the client, measured on its map, by their ID. EVE
/// doesn't publish them, and they aren't in the logos: add one as it's
/// seen (docs/design.md says how).
const MEASURED: [(u64, u32); 2] = [
    (498125261, 0xDF6D3C),  // Test Alliance Please Ignore
    (1042504553, 0x6DC367), // Solyaris Chtonium
];
/// The others', easy to tell apart on black.
const ALLIANCES: [u32; 12] = [
    0x5B9BD5, 0xE8883A, 0x63B95B, 0xD9534F, 0xA07CD0, 0xB58463, 0xE57FBF, 0xC9C04A, 0x4FC4CF,
    0xA4D65E, 0xF2C879, 0x3F9E86,
];
const SMALL_ALLIANCE: u32 = 0x6F7480;
const FACTION: u32 = 0x565B64;

const START: u32 = 0x399AEB;
const IN_RANGE: u32 = 0x71E754;

/// Everything a system's colour may depend on.
pub struct Inputs<'a> {
    pub data: &'a Universe,
    pub status: &'a Status,
    pub intel: &'a Layer,
    /// Where a jump starts, and the light years to each system in range.
    pub reach: Option<(usize, &'a HashMap<usize, f32>)>,
}

/// The colours of one mode, worked out once for all systems.
pub struct Painted {
    /// By the system's index; None when there's nothing to show.
    pub systems: Vec<Option<u32>>,
    pub legend: Vec<(u32, String)>,
}

impl Painted {
    /// `shown` are the systems of the chart: a legend of who holds them
    /// names those that hold most of it.
    pub fn new(mode: Mode, inputs: &Inputs, shown: &[usize]) -> Painted {
        let all = 0..inputs.data.systems.len();
        if let Some((count, from, colors)) = mode.scale() {
            let activity = inputs.status.activity.as_ref();
            let color = |i: usize| step(&from, &colors, count(activity?.get(&i)?));
            return Painted {
                systems: all.map(color).collect(),
                legend: activity.map_or(Vec::new(), |_| steps(&from, &colors)),
            };
        }
        let tenths = |&i: &usize| {
            let security = rounded_security(inputs.data.systems[i].security);
            (security.max(0.0) * 10.0).round() as i32
        };
        let present: HashSet<i32> = shown.iter().map(tenths).collect();
        match mode {
            Mode::Hostiles => Painted {
                systems: all
                    .map(|i| step(&HOSTILES, &HOT, inputs.intel.get(&i)?.danger))
                    .collect(),
                legend: steps(&HOSTILES, &HOT),
            },
            Mode::Sovereignty => sovereignty(inputs.status, all.len(), shown),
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
            },
        }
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

/// What a system's colour stands for, in words, for under its name.
pub fn note(mode: Mode, inputs: &Inputs, system: usize) -> Option<String> {
    if let Some((count, ..)) = mode.scale() {
        let n = inputs
            .status
            .activity
            .as_ref()?
            .get(&system)
            .map_or(0, count);
        let what = match mode {
            Mode::Jumps => "jump",
            Mode::NpcKills => "NPC kill",
            _ => "ship",
        };
        let s = if n == 1 { "" } else { "s" };
        let lost = if mode == Mode::Kills {
            " destroyed"
        } else {
            ""
        };
        return (n > 0).then(|| format!("{n} {what}{s}{lost}"));
    }
    match mode {
        Mode::Sovereignty => {
            let holder = inputs.status.holders.as_ref()?.get(&system)?;
            inputs.status.names.get(holder).cloned()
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
            legend: Vec::new(),
        };
    };
    let colors = holder_colors(holders);
    let mut held: HashMap<Holder, usize> = HashMap::new();
    for holder in shown.iter().filter_map(|i| holders.get(i)) {
        *held.entry(*holder).or_default() += 1;
    }
    let mut held: Vec<(Holder, usize)> = held.into_iter().collect();
    held.sort_by_key(|&(holder, n)| (std::cmp::Reverse(n), holder));
    let name = |h: &Holder| status.names.get(h).cloned().unwrap_or("Unknown".into());
    let legend = held
        .iter()
        .take(LEGEND)
        .map(|(h, n)| (colors[h], format!("{} ({n})", name(h))));
    Painted {
        legend: legend.collect(),
        systems: (0..systems)
            .map(|i| holders.get(&i).map(|h| colors[h]))
            .collect(),
    }
}

/// An alliance has the colour the client gives it, where we know it. Of the
/// others, those with the most systems get one of ours each. It starts from
/// their ID, so that it stays the same as they grow and shrink, unless a
/// bigger one has it, or it could be taken for a measured one.
fn holder_colors(holders: &HashMap<usize, Holder>) -> HashMap<Holder, u32> {
    let mut held: HashMap<Holder, usize> = HashMap::new();
    for holder in holders.values() {
        *held.entry(*holder).or_default() += 1;
    }
    let mut biggest: Vec<(Holder, usize)> = held.into_iter().collect();
    biggest.sort_by_key(|&(holder, n)| (std::cmp::Reverse(n), holder));
    let free = |color: u32| (!MEASURED.iter().any(|m| are_alike(m.1, color))).then_some(color);
    let mut free: Vec<Option<u32>> = ALLIANCES.iter().copied().map(free).collect();
    let measured = |id: u64| MEASURED.iter().find(|m| m.0 == id).map(|m| m.1);
    let mut color = |holder: Holder| match holder {
        Holder::Faction(id) => faction_color(id),
        Holder::Alliance(id) => {
            if let Some(color) = measured(id) {
                return color;
            }
            let first = (id % free.len() as u64) as usize;
            let slots = free.len();
            let mut tried = (0..slots).map(|n| (first + n) % slots);
            tried.find_map(|i| free[i].take()).unwrap_or(SMALL_ALLIANCE)
        }
    };
    biggest.into_iter().map(|(h, _)| (h, color(h))).collect()
}

/// Too much so to tell two alliances apart.
fn are_alike(a: u32, b: u32) -> bool {
    let apart = |by: u32| ((a >> by & 0xFF) as f32 - (b >> by & 0xFF) as f32).powi(2);
    [16, 8, 0].map(apart).iter().sum::<f32>() < 50.0_f32.powi(2)
}

/// Rift's colours of the empires; the others are one grey.
fn faction_color(id: u64) -> u32 {
    match id {
        500001 => 0x9AD2E3,
        500002 => 0x9D452D,
        500003 => 0xFFEE93,
        500004 => 0x6DB09E,
        _ => FACTION,
    }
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
        let shown = ["Jita", "N2IS-B", "Amamake"].map(|name| data.find(name).unwrap());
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
        };
        let said = |system| note(Mode::Jumps, &inputs, system);
        assert_eq!((said(0), said(1)), (None, Some("9 jumps".into())));
        // Nothing to explain before EVE answered.
        let unknown = paint(Mode::Jumps, &Status::default(), &[]);
        assert!(unknown.legend.is_empty() && unknown.systems.iter().all(Option::is_none));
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
        };
        let said = |system| note(Mode::Kills, &inputs, system);
        assert_eq!((said(0), said(1)), (None, Some("1 ship destroyed".into())));
    }

    #[test]
    fn the_biggest_alliances_have_a_colour_of_their_own() {
        let mut holders = HashMap::new();
        for alliance in 0..20u64 {
            for _ in 0..(40 - alliance) {
                // All want the same one.
                holders.insert(holders.len(), Holder::Alliance(alliance * 12));
            }
        }
        let colors = holder_colors(&holders);
        let ours: HashSet<u32> = (0..20).map(|a| colors[&Holder::Alliance(a * 12)]).collect();
        // Nine and the grey: green and orange are like measured ones, and
        // so is red.
        assert_eq!(ours.len(), 10);
        let like_measured = |c: &u32| MEASURED.iter().any(|m| are_alike(m.1, *c));
        assert!(!ours.iter().any(like_measured));
        assert_eq!(colors[&Holder::Alliance(0)], ALLIANCES[0]);
        assert_eq!(colors[&Holder::Alliance(19 * 12)], SMALL_ALLIANCE);
        let names = [(Holder::Alliance(12), "Second".to_string())].into();
        let status = Status {
            holders: Some(holders),
            names,
            ..Default::default()
        };
        // Of the systems shown only.
        let painted = paint(Mode::Sovereignty, &status, &[40, 41, 0]);
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["Second (2)", "Unknown (1)"]);
    }

    #[test]
    fn alliances_have_the_clients_colour_where_it_is_known() {
        // With fewer systems than any other.
        let holders: HashMap<usize, Holder> = (0..40)
            .map(|i| (i, Holder::Alliance(i as u64 / 2)))
            .chain([(40, Holder::Alliance(1042504553))])
            .chain([(41, Holder::Alliance(498125261))])
            .collect();
        let colors = holder_colors(&holders);
        assert_eq!(colors[&Holder::Alliance(1042504553)], 0x6DC367);
        assert_eq!(colors[&Holder::Alliance(498125261)], 0xDF6D3C);
        let ids: HashSet<u64> = MEASURED.iter().map(|m| m.0).collect();
        assert_eq!(ids.len(), MEASURED.len());
    }

    #[test]
    fn hostiles_by_how_many() {
        let intel = |count| Intel {
            time: 0,
            count,
            danger: count,
            clear: count == 0,
            lines: vec![],
            ships: vec![],
        };
        let inputs = Inputs {
            data: crate::eve_data::universe(),
            status: &Status::default(),
            intel: &[(0, intel(0)), (1, intel(1)), (2, intel(30))].into(),
            reach: None,
        };
        let painted = Painted::new(Mode::Hostiles, &inputs, &[]);
        assert_eq!(
            painted.systems[..4],
            [None, Some(HOT[0]), Some(HOT[4]), None]
        );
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
        };
        let painted = Painted::new(Mode::JumpRange, &inputs, &[]);
        assert_eq!(painted.systems[from], Some(START));
        assert_eq!(note(Mode::JumpRange, &inputs, from), None);
        let (near, far) = reach.iter().next().unwrap();
        let said = note(Mode::JumpRange, &inputs, *near).unwrap();
        assert_eq!(said, format!("{far:.2} ly"));
        let green = painted
            .systems
            .iter()
            .filter(|c| **c == Some(IN_RANGE))
            .count();
        assert_eq!(green, reach.len());
        for mode in Mode::ALL {
            assert_eq!(Mode::from_key(mode.key()), Some(mode));
        }
    }
}
