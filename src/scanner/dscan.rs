//! A d-scan put in order: ships by class and by type, structures, and the
//! rest by what they are.

use super::parse::Entry;
use crate::eve_data::types::SHIP;
use crate::eve_data::{types, universe};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Categories and groups, as in the game's data.
const CELESTIAL: u32 = 2;
const STATION: u32 = 3;
const DRONE: u32 = 18;
const DEPLOYABLE: u32 = 22;
const STARBASE: u32 = 23;
const SOVEREIGNTY: u32 = 40;
const ORBITAL: u32 = 46;
const STRUCTURE: u32 = 65;
const SUN: u32 = 6;
const PLANET: u32 = 7;
const MOON: u32 = 8;
const BELT: u32 = 9;
const STARGATE: u32 = 10;
const BIOMASS: u32 = 14;
const WRECK: u32 = 186;
const CONTROL_TOWER: u32 = 365;
const WORMHOLE: u32 = 988;

/// As far as a ship can be and still be on the same grid, in metres.
const GRID: f64 = 8_000_000.;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub type_id: u32,
    /// In English where Dopamisk knows the type, else as the game wrote it.
    pub type_name: String,
    pub group: Option<u32>,
    pub group_name: String,
    pub category: Option<u32>,
    pub name: String,
    pub distance: Option<f64>,
    /// In kg, for ships.
    mass: f64,
}

impl Item {
    pub fn on_grid(&self) -> bool {
        self.distance.is_some_and(|d| d < GRID)
    }
}

/// Which items to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Filter {
    #[default]
    All,
    OnGrid,
    OffGrid,
}

/// How many, and how many of those on grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Count {
    pub all: usize,
    pub on_grid: usize,
}

impl Count {
    fn add(&mut self, item: &Item) {
        self.all += 1;
        self.on_grid += usize::from(item.on_grid());
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    /// The class of a ship, the type of a structure...
    pub detail: String,
    /// None for a line that's one thing.
    pub count: Option<Count>,
    /// Of a line that's one thing, where the game gave it.
    pub distance: Option<f64>,
    /// The names given to the things counted, for those that have one.
    pub names: Vec<String>,
}

/// A titled part of the d-scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub count: Count,
    pub lines: Vec<Line>,
    /// The mass of the ships, in kg, for wormholes.
    pub mass: Option<f64>,
}

impl Section {
    /// Its name in config.toml: "ships-by-class".
    pub fn key(&self) -> String {
        self.title.to_lowercase().replace(' ', "-")
    }

    /// Whether only its title shows until it's opened: what's always there,
    /// or adds little, and more of that in a `narrow` window.
    pub fn starts_folded(&self, narrow: bool) -> bool {
        match self.title {
            "Starbase" | "Stations" | "Stargates" | "Celestials" => true,
            "Ships by Class" | "Drones" | "Wrecks" => narrow,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DScan {
    pub items: Vec<Item>,
    /// The system it was made in, if anything tells.
    pub system: Option<&'static str>,
}

impl DScan {
    /// `there`: where the character is who copied it, if that's known.
    pub fn new(entries: Vec<Entry>, there: Option<usize>) -> Self {
        let data = types();
        let items: Vec<Item> = entries
            .into_iter()
            .map(|e| {
                let known = data.get(e.type_id);
                let group = data.group_of(e.type_id);
                Item {
                    type_id: e.type_id,
                    type_name: known.map_or(e.type_name, |t| t.name.clone()),
                    group: group.map(|g| g.id),
                    group_name: group.map_or_else(String::new, |g| g.name.clone()),
                    category: group.map(|g| g.category),
                    name: e.name,
                    distance: e.distance,
                    mass: known.map_or(0., |t| t.mass),
                }
            })
            .collect();
        let mut scan = DScan {
            items,
            system: None,
        };
        scan.be_in(there);
        scan
    }

    /// Work out its system. What's in the scan says it best, then `there`,
    /// where the character is who copied it, unless the scan says otherwise.
    pub fn be_in(&mut self, there: Option<usize>) {
        let system = named(&self.items).or_else(|| match gates(&self.items) {
            None => there,
            Some(fit) => match fit[..] {
                [only] => Some(only),
                _ => there.filter(|t| fit.contains(t)),
            },
        });
        self.system = system.map(|s| universe().systems[s].name.as_str());
    }

    /// Whether there's a wormhole in it: they're on scan like anything else.
    pub fn has_wormhole(&self) -> bool {
        self.items.iter().any(|i| i.group == Some(WORMHOLE))
    }

    /// How many ships there are, on grid or not.
    pub fn ships(&self) -> usize {
        let is_ship = |i: &&Item| i.category == Some(SHIP);
        self.items.iter().filter(is_ship).count()
    }

    /// How many of its ships are of the type `name`, on grid or not.
    pub fn ships_called(&self, name: &str) -> usize {
        let is_one = |i: &&Item| i.category == Some(SHIP) && i.type_name == name;
        self.items.iter().filter(is_one).count()
    }

    /// The parts there's something in, most telling first.
    pub fn sections(&self, filter: Filter) -> Vec<Section> {
        let mut ships = Vec::new();
        let mut structures = Vec::new();
        let mut rest: [(&'static str, Vec<&Item>); 9] = [
            // A tower's guns, hardeners, silos: there may be dozens.
            ("Starbase", vec![]),
            ("Deployables", vec![]),
            ("Drones", vec![]),
            ("Wrecks", vec![]),
            ("Corpses", vec![]),
            ("Stations", vec![]),
            ("Stargates", vec![]),
            ("Celestials", vec![]),
            ("Other", vec![]),
        ];
        let shown = self.items.iter().filter(|i| match filter {
            Filter::All => true,
            Filter::OnGrid => i.on_grid(),
            Filter::OffGrid => !i.on_grid(),
        });
        for item in shown {
            let part = match (item.category, item.group) {
                (Some(SHIP), _) => &mut ships,
                (Some(STRUCTURE | SOVEREIGNTY | ORBITAL), _) | (_, Some(CONTROL_TOWER)) => {
                    &mut structures
                }
                (Some(STARBASE), _) => &mut rest[0].1,
                (Some(DEPLOYABLE), _) => &mut rest[1].1,
                (Some(DRONE), _) => &mut rest[2].1,
                (_, Some(WRECK)) => &mut rest[3].1,
                (_, Some(BIOMASS)) => &mut rest[4].1,
                (Some(STATION), _) => &mut rest[5].1,
                (_, Some(STARGATE)) => &mut rest[6].1,
                (Some(CELESTIAL), _) => &mut rest[7].1,
                _ => &mut rest[8].1,
            };
            part.push(item);
        }
        let mass = ships.iter().map(|i| i.mass).sum();
        let mut sections = vec![
            Section {
                mass: Some(mass),
                ..section(
                    "Ships by Class",
                    &ships,
                    by(&ships, |i| (i.group_name.clone(), String::new())),
                )
            },
            section("Ships", &ships, by_type(&ships)),
            section("Structures", &structures, self.one_each(&structures)),
        ];
        for (title, items) in &rest {
            // Named after what's there, and few: each its own line.
            let lines = match *title {
                "Stations" => self.stations(items),
                "Stargates" => self.one_each(items),
                _ => by_type(items),
            };
            sections.push(section(title, items, lines));
        }
        sections.retain(|s| s.count.all > 0);
        sections
    }

    /// A line for each, nearest first.
    fn one_each(&self, items: &[&Item]) -> Vec<Line> {
        let mut items = items.to_vec();
        let far = |i: &Item| i.distance.unwrap_or(f64::MAX);
        items.sort_by(|a, b| far(a).total_cmp(&far(b)).then_with(|| a.name.cmp(&b.name)));
        items
            .into_iter()
            .map(|i| Line {
                name: self.without_system(&i.name).to_string(),
                detail: i.type_name.clone(),
                count: None,
                distance: i.distance,
                names: Vec::new(),
            })
            .collect()
    }

    /// A station's name ends in what tells it from the others, and a line has
    /// no room for all of it: "Caldari Navy Assembly Plant", then where it is,
    /// "IV - Moon 4".
    fn stations(&self, items: &[&Item]) -> Vec<Line> {
        let mut lines = self.one_each(items);
        for line in &mut lines {
            let Some((place, name)) = line.name.rsplit_once(" - ") else {
                continue;
            };
            let there = self.system.and_then(|s| place.strip_prefix(s));
            let there = there.and_then(|p| p.strip_prefix(' ')).unwrap_or(place);
            (line.detail, line.name) = (there.to_string(), name.to_string());
        }
        lines
    }

    /// A structure's name starts with its system's: said once is enough.
    fn without_system<'a>(&self, name: &'a str) -> &'a str {
        let rest = self.system.and_then(|s| name.strip_prefix(s));
        rest.and_then(|r| r.strip_prefix(" - ").or_else(|| r.strip_prefix(" » ")))
            .unwrap_or(name)
    }
}

fn section(title: &'static str, items: &[&Item], lines: Vec<Line>) -> Section {
    let mut count = Count::default();
    items.iter().for_each(|i| count.add(i));
    Section {
        title,
        count,
        lines,
        mass: None,
    }
}

fn by_type(items: &[&Item]) -> Vec<Line> {
    by(items, |i| {
        // "Wreck · Wreck" says nothing.
        let same = i.type_name.contains(&i.group_name);
        let group = if same { "" } else { i.group_name.as_str() };
        (i.type_name.clone(), group.to_string())
    })
}

/// A line for each name and detail `key` gives, most first.
fn by(items: &[&Item], key: impl Fn(&Item) -> (String, String)) -> Vec<Line> {
    let mut lines: HashMap<(String, String), (Count, Vec<String>)> = HashMap::new();
    for item in items {
        let (count, names) = lines.entry(key(item)).or_default();
        count.add(item);
        // Most ships keep the type's name, or have none.
        if !matches!(item.name.as_str(), "" | "*") && item.name != item.type_name {
            names.push(item.name.clone());
        }
    }
    let mut lines: Vec<Line> = lines
        .into_iter()
        .map(|((name, detail), (count, names))| Line {
            name,
            detail,
            count: Some(count),
            distance: None,
            names,
        })
        .collect();
    let most = |l: &Line| l.count.map_or(1, |c| c.all);
    lines.sort_by(|a, b| most(b).cmp(&most(a)).then_with(|| a.name.cmp(&b.name)));
    lines
}

/// The system most names of planets, moons, belts, stations and structures
/// start with.
fn named(items: &[Item]) -> Option<usize> {
    let mut named: HashMap<usize, usize> = HashMap::new();
    for item in items {
        let name = match (item.category, item.group) {
            // "Jita IV", "Jita IV - Moon 4", "Jita IV - Asteroid Belt 1",
            // "Jita - Star".
            (_, Some(PLANET)) => item.name.rsplit_once(' ').map(|(system, _)| system),
            (_, Some(MOON | BELT)) => item
                .name
                .split_once(" - ")
                .and_then(|(planet, _)| planet.rsplit_once(' '))
                .map(|(system, _)| system),
            (_, Some(SUN)) | (Some(STRUCTURE), _) => item
                .name
                .split_once(" - ")
                .or_else(|| item.name.split_once(" » "))
                .map(|(system, _)| system),
            _ => None,
        };
        // Also of a type that's newer than the game's data.
        let station = || match item.category {
            Some(STATION) | None => universe().station_called(&item.name),
            Some(_) => None,
        };
        let system = name.and_then(|n| universe().find(n)).or_else(station);
        if let Some(system) = system {
            *named.entry(system).or_default() += 1;
        }
    }
    let (system, _) = named.into_iter().max_by_key(|&(s, n)| (n, s))?;
    Some(system)
}

/// The systems with a gate to each of those the scan's gates lead to: a gate
/// is named after the system behind it. None without a gate.
fn gates(items: &[Item]) -> Option<Vec<usize>> {
    let gates = items.iter().filter(|i| i.group == Some(STARGATE));
    let mut behind = gates.filter_map(|i| universe().find(&i.name));
    let mut fit = universe().next_to(behind.next()?).to_vec();
    for system in behind {
        fit.retain(|s| universe().next_to(*s).contains(&system));
    }
    Some(fit)
}

/// "950 m", "1,234 km" or "14.3 AU", as the game writes it.
pub fn distance(metres: f64) -> String {
    const AU: f64 = 149_597_870_700.;
    if metres >= AU / 10. {
        format!("{:.1} AU", metres / AU)
    } else if metres >= 10_000. {
        format!("{} km", super::thousands((metres / 1000.).round() as u64))
    } else {
        format!("{} m", super::thousands(metres.round() as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse::{read, Copied};
    use super::*;

    fn scan(text: &str) -> DScan {
        copied_in(None, text)
    }

    #[test]
    fn what_starts_folded() {
        let folded = |title, narrow| {
            let part = Section {
                title,
                count: Count::default(),
                lines: Vec::new(),
                mass: None,
            };
            part.starts_folded(narrow)
        };
        assert!(!folded("Ships", true) && !folded("Structures", true));
        assert!(!folded("Drones", false) && folded("Drones", true));
        assert!(folded("Celestials", false) && folded("Celestials", true));
    }

    #[test]
    fn a_wormhole() {
        let hole = "30831\tWormhole K162\tWormhole K162\t4.2 AU\n";
        let ship = "587\tRifter\tRifter\t-\n";
        assert!(scan(&format!("{ship}{hole}")).has_wormhole());
        assert!(!scan(ship).has_wormhole());
    }

    /// Copied by a character who's in `there`.
    fn copied_in(there: Option<&str>, text: &str) -> DScan {
        let Some(Copied::DScan(entries)) = read(text) else {
            panic!("not a d-scan")
        };
        let there = there.map(|name| universe().find(name).unwrap());
        DScan::new(entries, there)
    }

    const SCAN: &str = "22456\tone\tSabre\t12 km\n\
        22456\tSabre\tSabre\t-\n\
        587\ttwo\tRifter\t-\n\
        35832\tJita - Home\tAstrahus\t5,000 km\n\
        6\tJita - Star\tSun\t2.0 AU\n\
        13\tJita IV\tPlanet (Gas)\t14.3 AU\n\
        14\tJita IV - Moon 4\tMoon\t14.2 AU\n\
        26468\tWreck\tSome Wreck\t20 km\n\
        99999999\tThing\tNew Thing\t-\n";

    #[test]
    fn in_order() {
        let scan = scan(SCAN);
        assert_eq!(scan.system, Some("Jita"));
        let sections = scan.sections(Filter::All);
        let titles: Vec<&str> = sections.iter().map(|s| s.title).collect();
        assert_eq!(
            titles,
            [
                "Ships by Class",
                "Ships",
                "Structures",
                "Wrecks",
                "Celestials",
                "Other"
            ]
        );
        let classes = &sections[0];
        assert_eq!(classes.count, Count { all: 3, on_grid: 1 });
        assert!(classes.mass.unwrap() > 1e6);
        assert_eq!(classes.lines[0].name, "Interdictor");
        assert_eq!(classes.lines[0].count, Some(Count { all: 2, on_grid: 1 }));
        let sabres = &sections[1].lines[0];
        assert_eq!(
            (sabres.name.as_str(), sabres.detail.as_str()),
            ("Sabre", "Interdictor")
        );
        assert_eq!(sabres.names, ["one"]);
        assert_eq!(sections[2].lines[0].name, "Home");
        assert_eq!(sections[2].lines[0].detail, "Astrahus");
        // A type the game data doesn't have keeps the d-scan's name.
        assert_eq!(sections[5].lines[0].name, "New Thing");
    }

    const SHIPS: &str = "22456\tone\tSabre\t12 km\n587\ttwo\tRifter\t-";

    fn gates_to(systems: &[&str]) -> String {
        let gate = |s: &&str| format!("\n16\t{s}\tStargate (Caldari System)\t5.0 AU");
        SHIPS.to_string() + &systems.iter().map(gate).collect::<String>()
    }

    #[test]
    fn names_tell_the_system() {
        let one = |line: &str| scan(&format!("{SHIPS}\n{line}")).system;
        let belt = "15\tHED-GP II - Asteroid Belt 1\tAsteroid Belt\t3.1 AU";
        assert_eq!(one(belt), Some("HED-GP"));
        let station = "1529\tJita IV - Moon 4 - Caldari Navy Assembly Plant\t\
            Caldari Administrative Station\t100 km";
        assert_eq!(one(station), Some("Jita"));
        let two_words = "15\tKor-Azor Prime IV - Asteroid Belt 1\tAsteroid Belt\t-";
        assert_eq!(one(two_words), Some("Kor-Azor Prime"));
        assert_eq!(scan(SHIPS).system, None);
    }

    #[test]
    fn gates_tell_the_system() {
        assert_eq!(
            scan(&gates_to(&["SV5-8N", "Keberz"])).system,
            Some("HED-GP")
        );
        // Each of Jita's neighbours has a gate to Jita, and others have too.
        assert_eq!(scan(&gates_to(&["Perimeter"])).system, None);
        // HED-GP isn't the only one with a gate to it.
        let several = gates_to(&["SV5-8N"]);
        assert_eq!(scan(&several).system, None);
        assert_eq!(copied_in(Some("HED-GP"), &several).system, Some("HED-GP"));
        // They jumped meanwhile, or it's a scan of somebody else's.
        assert_eq!(copied_in(Some("Jita"), &several).system, None);
        // None has a gate to both.
        let none = gates_to(&["SV5-8N", "Perimeter"]);
        assert_eq!(copied_in(Some("HED-GP"), &none).system, None);
    }

    #[test]
    fn who_copied_it_tells_the_system_last() {
        assert_eq!(copied_in(Some("HED-GP"), SHIPS).system, Some("HED-GP"));
        // What the scan says wins.
        assert_eq!(copied_in(Some("HED-GP"), SCAN).system, Some("Jita"));
        let gates = gates_to(&["SV5-8N", "Keberz"]);
        assert_eq!(copied_in(Some("Jita"), &gates).system, Some("HED-GP"));
        // Pasted first, then copied in the game.
        let mut pasted = scan(SHIPS);
        pasted.be_in(universe().find("Amarr"));
        assert_eq!(pasted.system, Some("Amarr"));
    }

    #[test]
    fn towers_are_structures() {
        let text = "16213\tOurs\tCaldari Control Tower\t20 km\n\
            16692\tGun\tLarge Railgun Battery\t20 km\n\
            16692\tGun\tLarge Railgun Battery\t20 km\n\
            81080\tOrbital Skyhook (Jita IV)\tOrbital Skyhook\t20 km\n\
            32458\tHub\tSovereignty Hub\t20 km";
        let sections = scan(text).sections(Filter::All);
        let counts: Vec<_> = sections.iter().map(|s| (s.title, s.count.all)).collect();
        assert_eq!(counts, [("Structures", 3), ("Starbase", 2)]);
        // The tower on a line of its own, its guns counted.
        let towers = &sections[0].lines;
        assert!(towers.iter().any(|l| l.detail == "Caldari Control Tower"));
        assert_eq!(sections[1].lines.len(), 1);
    }

    #[test]
    fn stations_are_a_part_of_their_own() {
        let text = "1529\tJita IV - Moon 4 - Caldari Navy Assembly Plant\t\
            Caldari Administrative Station\t14.2 AU\n\
            54\tJita IV - Moon 6 - Ytiri Storage\tCaldari Logistics Station\t100 km\n\
            14\tJita IV - Moon 4\tMoon\t14.2 AU\n\
            35832\tJita - Home\tAstrahus\t5,000 km";
        let sections = scan(text).sections(Filter::All);
        let counts: Vec<_> = sections.iter().map(|s| (s.title, s.count.all)).collect();
        assert_eq!(
            counts,
            [("Structures", 1), ("Stations", 2), ("Celestials", 1)]
        );
        // Each on its own line, the nearest first, its own name before the place.
        let lines = sections[1].lines.iter();
        let lines: Vec<_> = lines.map(|l| (&l.name[..], &l.detail[..])).collect();
        assert_eq!(
            lines,
            [
                ("Ytiri Storage", "IV - Moon 6"),
                ("Caldari Navy Assembly Plant", "IV - Moon 4")
            ]
        );
    }

    #[test]
    fn by_grid() {
        let scan = scan(SCAN);
        let ships = |filter| {
            let sections = scan.sections(filter);
            sections.iter().find(|s| s.title == "Ships").unwrap().count
        };
        assert_eq!(ships(Filter::OnGrid).all, 1);
        assert_eq!(ships(Filter::OffGrid).all, 2);
        assert_eq!(scan.ships(), 3);
        assert!(!scan
            .sections(Filter::OnGrid)
            .iter()
            .any(|s| s.title == "Celestials"));
    }

    #[test]
    fn distances() {
        assert_eq!(distance(950.), "950 m");
        assert_eq!(distance(1_234_000.), "1,234 km");
        assert_eq!(distance(2.14e12), "14.3 AU");
    }
}
