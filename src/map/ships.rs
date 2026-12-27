//! The ships drawn around a system with intel: which classes, and how far
//! round they've gone.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::intel::{Age, Layer};
use crate::eve_data::types::Types;
use crate::intel::state::Found;
use crate::standings::sides::Crowd;
use crate::standings::Standings;

/// As EVE's overview tells ships apart, from the one that matters most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Titan,
    Supercarrier,
    Dreadnought,
    Carrier,
    ForceAuxiliary,
    Battleship,
    Battlecruiser,
    Cruiser,
    Destroyer,
    Frigate,
    Corvette,
    /// The Rorqual.
    CapitalIndustrial,
    /// The Orca and the Porpoise.
    IndustrialCommand,
    /// Somebody, and nobody said in what.
    Unknown,
    Freighter,
    Hauler,
    /// Barges and exhumers.
    Miner,
    MiningDestroyer,
    MiningFrigate,
    Shuttle,
    Capsule,
}

impl Class {
    /// Of a ship, by its group in the game's data.
    pub fn of(ship: u32, types: &Types) -> Class {
        let group = types.group_of(ship).map_or("", |g| g.name.as_str());
        let name = types.get(ship).map_or("", |s| s.name.as_str());
        // Miners that EVE has in a group with warships.
        if name.starts_with("Venture") {
            return Class::MiningFrigate;
        }
        if name.starts_with("Pioneer") || name == "Outrider" {
            return Class::MiningDestroyer;
        }
        match group {
            "Titan" => Class::Titan,
            "Supercarrier" => Class::Supercarrier,
            "Dreadnought" | "Lancer Dreadnought" => Class::Dreadnought,
            "Carrier" | "Command Carrier" => Class::Carrier,
            "Force Auxiliary" => Class::ForceAuxiliary,
            "Battleship" | "Black Ops" | "Marauder" => Class::Battleship,
            "Combat Battlecruiser"
            | "Attack Battlecruiser"
            | "Command Ship"
            | "Expedition Command Ship" => Class::Battlecruiser,
            "Cruiser"
            | "Heavy Assault Cruiser"
            | "Strategic Cruiser"
            | "Logistics"
            | "Force Recon Ship"
            | "Combat Recon Ship"
            | "Heavy Interdiction Cruiser"
            | "Flag Cruiser" => Class::Cruiser,
            "Destroyer" | "Interdictor" | "Tactical Destroyer" | "Command Destroyer" => {
                Class::Destroyer
            }
            "Frigate"
            | "Assault Frigate"
            | "Interceptor"
            | "Covert Ops"
            | "Stealth Bomber"
            | "Electronic Attack Ship"
            | "Logistics Frigate" => Class::Frigate,
            "Corvette" | "Prototype Exploration Ship" => Class::Corvette,
            "Freighter" | "Jump Freighter" => Class::Freighter,
            "Hauler" | "Deep Space Transport" | "Blockade Runner" => Class::Hauler,
            "Capital Industrial Ship" => Class::CapitalIndustrial,
            "Industrial Command Ship" => Class::IndustrialCommand,
            "Mining Barge" | "Exhumer" => Class::Miner,
            "Expedition Frigate" => Class::MiningFrigate,
            "Shuttle" => Class::Shuttle,
            "Capsule" => Class::Capsule,
            _ => Class::Unknown,
        }
    }
}

/// One of the ships around a system. Hostiles go before friends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ship {
    pub friend: bool,
    pub class: Class,
}

/// The most symbols around a system.
const MOST: usize = 8;

/// A symbol for each of the `crowd` there, the hostiles and the biggest
/// ships first. Of too many, at least one of each class there is room for.
pub fn around(there: &[&Found], crowd: Crowd, types: &Types, who: &Standings) -> Vec<Ship> {
    let mut all: Vec<Ship> = Vec::new();
    let mut add = |friend, class, count: u32| {
        let ship = Ship { friend, class };
        all.extend(std::iter::repeat_n(ship, MOST.min(count as usize)));
    };
    let (mut hostiles, mut friends) = (0, 0);
    for found in there {
        if let Found::Ship { ship, count } = found {
            let class = Class::of(*ship, types);
            let count = (*count).max(1);
            let theirs = who.whose(there.iter().copied(), *ship, count).friends;
            add(false, class, count - theirs);
            add(true, class, theirs);
            (hostiles, friends) = (hostiles + count - theirs, friends + theirs);
        }
    }
    let unknown = Class::Unknown;
    add(false, unknown, crowd.hostiles.saturating_sub(hostiles));
    add(true, unknown, crowd.friends.saturating_sub(friends));
    all.sort_unstable();
    if all.len() > MOST {
        let mut one_each = all.clone();
        one_each.dedup();
        one_each.truncate(MOST);
        for class in &one_each {
            all.remove(all.iter().position(|c| c == class).unwrap_or(0));
        }
        all.truncate(MOST - one_each.len());
        all.extend(one_each);
        all.sort_unstable();
    }
    all
}

/// The most classes named in the legend.
const NAMED: usize = 8;

/// The classes drawn, for the legend: EVE's, the worst first, and the one
/// that's ours last, which nobody knows from the game. And how many are
/// left out.
pub fn named<'a>(drawn: impl Iterator<Item = &'a [Ship]>) -> (Vec<Class>, usize) {
    let mut all: Vec<Class> = drawn.flatten().map(|s| s.class).collect();
    all.sort_unstable_by_key(|&c| (c == Class::Unknown, c));
    all.dedup();
    let unknown = all.pop_if(|c| *c == Class::Unknown);
    let room = NAMED - unknown.iter().len();
    let left = all.len().saturating_sub(room);
    all.truncate(room);
    all.extend(unknown);
    (all, left)
}

/// The most systems whose ships turn at once: more than that says nothing.
const TURNING: usize = 8;
/// Once around.
const TURN: Duration = Duration::from_secs(30);
/// The most they go on by in one step: after a pause they go on from where
/// they were.
const LONGEST_STEP: Duration = Duration::from_millis(250);

/// The systems whose ships turn, of those seen: where the last was said
/// not long ago. The nearest to my characters first, as with the popups,
/// by how many `jumps` away they are; then the freshest.
pub fn turning(
    intel: &Layer,
    jumps: &HashMap<usize, u32>,
    seen: impl Iterator<Item = usize>,
    now: i64,
) -> Vec<usize> {
    let far = |system| jumps.get(&system).copied().unwrap_or(u32::MAX);
    let mut fresh: Vec<(u32, i64, usize)> = seen
        .filter_map(|system| Some((intel.get(&system)?, system)))
        .filter(|(intel, _)| !intel.ships.is_empty() && intel.age(now) != Age::Old)
        .filter(|(intel, _)| !intel.only_friends)
        .map(|(intel, system)| (far(system), -intel.time, system))
        .collect();
    fresh.sort_unstable();
    fresh.truncate(TURNING);
    fresh.into_iter().map(|(.., system)| system).collect()
}

/// How far round the ships of each system are. They stop where they are,
/// and go on from there.
#[derive(Default)]
pub struct Orbits {
    /// In turns, by system.
    turned: HashMap<usize, f32>,
    last: Option<Instant>,
}

impl Orbits {
    /// Go on with those that turn, up to `now`.
    pub fn step(&mut self, turning: &[usize], now: Instant) {
        let since = self.last.map_or(Duration::ZERO, |last| now - last);
        self.last = Some(now);
        let by = since.min(LONGEST_STEP).as_secs_f32() / TURN.as_secs_f32();
        for &system in turning {
            let turned = self.turned.entry(system).or_default();
            *turned = (*turned + by).fract();
        }
    }

    /// Forget the systems without intel.
    pub fn keep(&mut self, intel: &Layer) {
        self.turned.retain(|system, _| intel.contains_key(system));
    }

    /// Where each of `count` ships is: to the right and down of their
    /// system, as parts of how far from it they are. The first starts at
    /// the top.
    pub fn places(&self, system: usize, count: usize) -> impl Iterator<Item = (f32, f32)> {
        let turned = self.turned.get(&system).copied().unwrap_or_default();
        (0..count).map(move |i| {
            let angle = std::f32::consts::TAU * (turned + i as f32 / count as f32);
            (angle.sin(), -angle.cos())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;
    use crate::map::intel::Intel;

    fn ships(said: &[(&str, u32)]) -> Vec<Found> {
        let found = |&(name, count): &(&str, u32)| Found::Ship {
            ship: types().ship(name).unwrap().id,
            count,
        };
        said.iter().map(found).collect()
    }

    fn drawn(said: &[(&str, u32)], count: u32) -> Vec<Class> {
        let found = ships(said);
        let crowd = Crowd {
            hostiles: count,
            ..Crowd::default()
        };
        let who = Standings::default();
        let drawn = around(&found.iter().collect::<Vec<_>>(), crowd, types(), &who);
        drawn.into_iter().map(|s| s.class).collect()
    }

    fn hostile(classes: &[Class]) -> Vec<Ship> {
        let friend = false;
        let all = classes.iter().map(|&class| Ship { friend, class });
        all.collect()
    }

    #[test]
    fn one_for_each_ship() {
        use Class::*;
        assert_eq!(
            drawn(&[("Sabre", 2), ("Loki", 1), ("Thanatos", 1)], 5),
            [Carrier, Cruiser, Destroyer, Destroyer, Unknown]
        );
        assert_eq!(drawn(&[], 2), [Unknown, Unknown]);
        assert_eq!(drawn(&[], 0), []);
        assert_eq!(
            drawn(&[("Capsule", 1), ("Machariel", 1), ("Iteron Mark V", 1)], 3),
            [Battleship, Hauler, Capsule]
        );
    }

    #[test]
    fn a_fleet_shows_every_class() {
        let drawn = drawn(&[("Thanatos", 1), ("Machariel", 40), ("Sabre", 3)], 90);
        assert_eq!(drawn.len(), MOST);
        for class in [
            Class::Carrier,
            Class::Battleship,
            Class::Destroyer,
            Class::Unknown,
        ] {
            assert!(drawn.contains(&class), "{class:?}");
        }
    }

    #[test]
    fn every_ship_has_a_class() {
        // A new class of ships in the game's data needs a line here.
        for name in types().ship_classes() {
            let known = name == "Special Edition Yachts";
            let ship = types().any_ship_of(name).unwrap();
            assert!(
                known || Class::of(ship, types()) != Class::Unknown,
                "{name}"
            );
        }
    }

    #[test]
    fn a_ship_has_the_size_eve_gives_it() {
        use Class::*;
        let of = |name| Class::of(types().ship(name).unwrap().id, types());
        for (class, ships) in [
            (Corvette, &["Ibis", "Zephyr"][..]),
            (MiningFrigate, &["Venture", "Prospect"]),
            (MiningDestroyer, &["Pioneer", "Outrider"]),
            (Miner, &["Retriever", "Hulk"]),
            (CapitalIndustrial, &["Rorqual"]),
            (IndustrialCommand, &["Orca", "Porpoise"]),
            (Battlecruiser, &["Odysseus", "Drake"]),
            (Destroyer, &["Catalyst", "Magus"]),
            (Frigate, &["Rifter", "Astero"]),
        ] {
            for ship in ships {
                assert_eq!(of(ship), class, "{ship}");
            }
        }
    }

    #[test]
    fn more_classes_than_symbols() {
        let of_each = [
            "Avatar", "Nyx", "Naglfar", "Thanatos", "Apostle", "Raven", "Drake", "Loki", "Sabre",
            "Rifter",
        ];
        let drawn = drawn(&of_each.map(|name| (name, 1)), 20);
        assert_eq!(drawn.len(), MOST);
        assert_eq!((drawn[0], drawn[7]), (Class::Titan, Class::Cruiser));
    }

    #[test]
    fn the_legend_names_what_is_drawn() {
        use Class::*;
        let drawn = [
            hostile(&[Cruiser, Unknown, Capsule]),
            hostile(&[Titan, Cruiser]),
        ];
        assert_eq!(
            named(drawn.iter().map(Vec::as_slice)),
            (vec![Titan, Cruiser, Capsule, Unknown], 0)
        );
        assert_eq!(named([].into_iter()), (vec![], 0));
        let many = hostile(&[
            Titan,
            Dreadnought,
            Carrier,
            Battleship,
            Cruiser,
            Destroyer,
            Frigate,
            Unknown,
            Hauler,
            Miner,
        ]);
        let (named, left) = named([&many[..]].into_iter());
        assert_eq!((named.len(), named[7], left), (NAMED, Unknown, 2));
    }

    fn heard(ago: i64, ships: &[Class]) -> Intel {
        Intel {
            time: 1000 - ago,
            crowd: Crowd::default(),
            only_friends: false,
            danger: 1,
            clear: false,
            lines: Vec::new(),
            ships: hostile(ships),
        }
    }

    #[test]
    fn the_nearest_and_freshest_turn() {
        let one = &[Class::Unknown][..];
        let count = TURNING + 1;
        let mut intel: Layer = (1..=count).map(|s| (s, heard(s as i64, one))).collect();
        intel.insert(20, heard(400, one));
        intel.insert(21, heard(0, &[]));
        let mut jumps = HashMap::from([(20, 0), (21, 0)]);
        // The oldest waits; old intel and no ships stand still.
        let all: Vec<usize> = (1..count).collect();
        assert_eq!(turning(&intel, &jumps, 0..30, 1000), all);
        // What isn't seen doesn't count.
        assert_eq!(
            turning(&intel, &jumps, [count, 20].into_iter(), 1000),
            [count]
        );
        assert!(turning(&intel, &jumps, 0..30, 2000).is_empty());
        jumps.insert(count, 3);
        let near = turning(&intel, &jumps, 0..30, 1000);
        assert_eq!((near.len(), near[0], near[1]), (TURNING, count, 1));
    }

    #[test]
    fn they_stop_where_they_are() {
        let mut orbits = Orbits::default();
        let at = |orbits: &Orbits, system| orbits.places(system, 4).next().unwrap();
        let start = Instant::now();
        let mut steps = (1..).map(|i| start + Duration::from_millis(100) * i);
        assert_eq!(at(&orbits, 1), (0.0, -1.0));
        orbits.step(&[1], start);
        for now in steps.by_ref().take(75) {
            orbits.step(&[1], now);
        }
        // A quarter of the way: the first is at the right.
        let (x, y) = at(&orbits, 1);
        assert!((x - 1.0).abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
        assert_eq!(at(&orbits, 2), (0.0, -1.0));
        orbits.step(&[], steps.next().unwrap());
        assert_eq!(at(&orbits, 1), (x, y));
        // After an hour they don't jump.
        orbits.step(&[1], start + Duration::from_secs(3600));
        assert!((at(&orbits, 1).0 - x).abs() < 0.01);
        orbits.keep(&Layer::new());
        assert_eq!(at(&orbits, 1), (0.0, -1.0));
    }
}
