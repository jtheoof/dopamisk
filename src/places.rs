//! The places of my characters, by system: where they have something, their
//! home stations and jump clones, and where they're docked. For the map, from
//! what's known already: nothing here asks EVE.

use crate::alerts::docked::Dock;
use crate::assets::load::Spot;
use crate::assets::tree::Tree;
use crate::clones::{Clones, Spot as At};
use crate::eve_data;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A station or a structure that's of interest to some of my characters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub id: u64,
    /// Without its system's name: see [`short`].
    pub name: String,
    /// What's in it, as EVE counts it: not what's in that.
    pub items: usize,
    /// What that's worth, in ISK, and whose it is.
    pub value: f64,
    pub owners: Vec<String>,
    /// The user hid it in Assets.
    pub hidden: bool,
    /// Whose home station it is, and who has a jump clone there.
    pub home: Vec<String>,
    pub clones: Vec<String>,
    /// Who is docked there.
    pub docked: Vec<String>,
}

impl Place {
    /// Why it's listed, in a few words: "380 Items", "Docked".
    pub fn why(&self) -> String {
        let said = |who: &[String], what: &str| (!who.is_empty()).then(|| what.to_string());
        let people = [
            said(&self.home, "Home"),
            said(&self.clones, "Jump Clone"),
            said(&self.docked, "Docked"),
        ];
        let items = match self.items {
            0 => None,
            1 => Some("1 Item".into()),
            n => Some(format!("{} Items", crate::scanner::thousands(n as u64))),
        };
        let why: Vec<String> = people.into_iter().flatten().chain(items).collect();
        why.join(", ")
    }
}

/// By the system's index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places(HashMap<usize, Vec<Place>>);

#[cfg(test)]
impl<const N: usize> From<[(usize, Vec<Place>); N]> for Places {
    fn from(places: [(usize, Vec<Place>); N]) -> Places {
        Places(HashMap::from(places))
    }
}

impl Places {
    /// Those in a system, in no order.
    pub fn known_in(&self, system: usize) -> &[Place] {
        self.0.get(&system).map_or(&[], Vec::as_slice)
    }

    /// Of what's kept of their assets, less those `hidden`, and their clones.
    pub fn new(assets: &Tree, hidden: &BTreeSet<u64>, clones: &[Clones]) -> Places {
        let mut places = Places::default();
        for place in &assets.places {
            let (Spot::Station(id) | Spot::Structure(id)) = place.spot else {
                continue;
            };
            let Some(system) = place.system else { continue };
            // Dopamisk knows the stations' names itself.
            let known = eve_data::universe().station_name(id);
            let there = places.place(system, id, known.unwrap_or(&place.name));
            there.items = place.inside.len();
            there.hidden = hidden.contains(&id);
            for thing in place.inside.iter().filter_map(|i| assets.things.get(*i)) {
                there.value += thing.worth.unwrap_or(0.);
                add(&mut there.owners, &assets.owners[thing.owner]);
            }
        }
        for theirs in clones {
            let mut put = |at: &At, of: fn(&mut Place) -> &mut Vec<String>| {
                if let Some((name, system)) = theirs.place(*at) {
                    add(of(places.place(system, at.id, name)), &theirs.name);
                }
            };
            theirs.home.iter().for_each(|at| put(at, |p| &mut p.home));
            theirs.jump.iter().for_each(|at| put(at, |p| &mut p.clones));
        }
        places
    }

    /// The systems with any, and those in each.
    pub fn all(&self) -> impl Iterator<Item = (usize, &[Place])> {
        self.0.iter().map(|(system, places)| (*system, &places[..]))
    }

    fn place(&mut self, system: usize, id: u64, name: &str) -> &mut Place {
        let there = self.0.entry(system).or_default();
        let at = there.iter().position(|p| p.id == id).unwrap_or_else(|| {
            there.push(Place {
                id,
                name: short(name, &eve_data::universe().systems[system].name),
                ..Place::default()
            });
            there.len() - 1
        });
        &mut there[at]
    }

    /// Those in a system: with who's docked there, as `docks` says of those
    /// who are still in that system. A home station is first, then the one with the most in it.
    pub fn of(
        &self,
        system: usize,
        docks: &BTreeMap<String, Dock>,
        positions: &[(String, usize)],
    ) -> Vec<Place> {
        let mut places = Places(HashMap::new());
        let known = self.0.get(&system).cloned().unwrap_or_default();
        places.0.insert(system, known);
        let still = |name: &str| {
            let there = |p: &(String, usize)| p.0.eq_ignore_ascii_case(name) && p.1 == system;
            positions.iter().any(there)
        };
        let here = docks.iter().filter(|(_, dock)| dock.system == system);
        for (name, dock) in here.filter(|(name, _)| still(name)) {
            let known = places.0[&system].iter().any(|p| p.id == dock.id);
            let station = eve_data::universe().station_name(dock.id);
            // One without a name can't be told from others.
            if known || station.is_some() {
                let place = places.place(system, dock.id, station.unwrap_or_default());
                place.docked.push(name.clone());
            }
        }
        let mut places = places.0.remove(&system).unwrap_or_default();
        places.sort_by(|a, b| {
            let first = |p: &Place| {
                let away = (p.home.is_empty(), p.clones.is_empty(), p.docked.is_empty());
                (away, Reverse(p.items))
            };
            (first(a).cmp(&first(b))).then_with(|| order(&a.name).cmp(&order(&b.name)))
        });
        places
    }
}

fn add(to: &mut Vec<String>, name: &String) {
    if !to.contains(name) {
        to.push(name.clone());
    }
}

/// An amount in a few letters: "1.9b ISK".
pub fn short_isk(value: f64) -> String {
    let (value, unit) = match value {
        v if v >= 999.5e9 => (v / 1e12, "t"),
        v if v >= 999.5e6 => (v / 1e9, "b"),
        v if v >= 999.5e3 => (v / 1e6, "m"),
        v => (v / 1e3, "k"),
    };
    match value {
        v if v < 0.95 => "< 1k ISK".into(),
        v if v < 9.95 => format!("{v:.1}{unit} ISK"),
        v => format!("{v:.0}{unit} ISK"),
    }
}

/// The NPC stations in a system but those `known` already, in the order of
/// its planets and moons: their IDs and names.
pub fn stations(system: usize, known: &[Place]) -> Vec<(u64, String)> {
    let universe = eve_data::universe();
    let name = &universe.systems[system].name;
    let ids = universe.stations_in(system).iter();
    let others = ids.filter(|id| !known.iter().any(|p| p.id == **id));
    let named = others.filter_map(|&id| Some((id, short(universe.station_name(id)?, name))));
    let mut stations: Vec<(u64, String)> = named.collect();
    stations.sort_by_cached_key(|(_, name)| order(name));
    stations
}

/// A place's name after its system's, which it's listed under: "IV - Moon 4 -
/// Caldari Navy Assembly Plant".
pub fn short(name: &str, system: &str) -> String {
    let rest = name.strip_prefix(system).filter(|r| r.starts_with(' '));
    let rest = rest.map(|r| r.trim_start_matches([' ', '-']));
    rest.filter(|r| !r.is_empty()).unwrap_or(name).to_string()
}

/// Sorts "IV - Moon 4 - …" by the planet's and the moon's number.
fn order(name: &str) -> (u32, u32, String) {
    let first = name.split(' ').next().unwrap_or_default();
    let moon = name.split(" - Moon ").nth(1);
    let moon = moon.and_then(|m| m.split(' ').next()?.parse().ok());
    (
        roman(first).unwrap_or(u32::MAX),
        moon.unwrap_or(0),
        name.to_lowercase(),
    )
}

fn roman(said: &str) -> Option<u32> {
    let digit = |c| match c {
        'I' => Some(1),
        'V' => Some(5),
        'X' => Some(10),
        'L' => Some(50),
        _ => None,
    };
    let digits: Vec<u32> = said.chars().map(digit).collect::<Option<_>>()?;
    let of = |(i, &d): (usize, &u32)| match digits.get(i + 1) {
        Some(&next) if next > d => -(d as i32),
        _ => d as i32,
    };
    let sum: i32 = digits.iter().enumerate().map(of).sum();
    u32::try_from(sum).ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::tree::Place as Held;

    const JITA_4_4: u64 = 60003760;

    #[test]
    fn names_are_cut_and_in_the_order_of_the_planets() {
        let full = "Jita IV - Moon 4 - Caldari Navy Assembly Plant";
        assert_eq!(
            short(full, "Jita"),
            "IV - Moon 4 - Caldari Navy Assembly Plant"
        );
        assert_eq!(
            short("Amarr - Example Keepstar", "Amarr"),
            "Example Keepstar"
        );
        // Not of a longer name, nor all of it.
        assert_eq!(short("Amarrian Rest", "Amarr"), "Amarrian Rest");
        assert_eq!(short("Amarr", "Amarr"), "Amarr");
        assert_eq!(
            [roman("IV"), roman("XIX"), roman("Bar")],
            [Some(4), Some(19), None]
        );
        let jita = eve_data::universe().find("Jita").unwrap();
        let all = stations(jita, &[]);
        let planets: Vec<u32> = all.iter().map(|(_, name)| order(name).0).collect();
        assert!(planets.is_sorted() && planets[0] < 10, "{planets:?}");
        let known = Place {
            id: JITA_4_4,
            ..Place::default()
        };
        assert_eq!(stations(jita, &[known]).len(), all.len() - 1);
    }

    #[test]
    fn amounts_are_short() {
        let said = [0., 999., 1500., 999_600., 35.4e6, 1.94e9, 12.2e12].map(short_isk);
        let want = ["< 1k", "1.0k", "1.5k", "1.0m", "35m", "1.9b", "12t"];
        assert_eq!(said, want.map(|w| format!("{w} ISK")));
    }

    #[test]
    fn clones_come_before_what_is_only_stored() {
        let clones: Clones = serde_json::from_value(serde_json::json!({
            "id": 1, "name": "Ana Prime", "asked": 0,
            "home": {"location_id": JITA_4_4, "location_type": "station"},
            "jump": [
                {"location_id": JITA_4_4, "location_type": "station"},
                {"location_id": 7, "location_type": "structure"},
            ],
            "structures": {"7": {"structure": null, "asked": 0}},
        }))
        .unwrap();
        let jita = eve_data::universe().find("Jita");
        let fort = Spot::Structure(8);
        let tree = Tree {
            places: vec![Held::made_up(
                fort,
                "Jita - Example Fort",
                jita,
                vec![0; 40],
            )],
            ..Tree::default()
        };
        let places = Places::new(&tree, &BTreeSet::new(), &[clones]);
        let said = places.of(jita.unwrap(), &BTreeMap::new(), &[]);
        let why: Vec<String> = said.iter().map(Place::why).collect();
        assert_eq!(why, ["Home, Jump Clone", "40 Items"]);
        assert_eq!(places.all().count(), 1, "none that can't be named");
    }

    #[test]
    fn says_why_a_place_is_listed() {
        let universe = eve_data::universe();
        let (jita, amarr) = (universe.find("Jita"), universe.find("Amarr"));
        let fort = Spot::Structure(1_000_000_000_001);
        let tree = Tree {
            places: vec![
                Held::made_up(fort, "Jita - Example Fort", jita, vec![0, 1, 2]),
                Held::made_up(Spot::AssetSafety, "Asset Safety", None, vec![3]),
                Held::made_up(Spot::Structure(7), "Unknown Structure", None, vec![4]),
            ],
            ..Tree::default()
        };
        let (jita, amarr) = (jita.unwrap(), amarr.unwrap());
        let places = Places::new(&tree, &BTreeSet::from([1_000_000_000_001]), &[]);
        assert!(places.all().all(|(_, there)| there[0].hidden));
        let dock = |id, system| Dock { id, system };
        let docks = BTreeMap::from([
            ("Ana Prime".to_string(), dock(JITA_4_4, jita)),
            // In a structure nobody has the name of; and gone since.
            ("Ben Sample".to_string(), dock(1_000_000_000_002, jita)),
            ("Cid Solace".to_string(), dock(1_000_000_000_001, jita)),
        ]);
        let positions = [
            ("Ana Prime".to_string(), jita),
            ("Ben Sample".to_string(), jita),
            ("Cid Solace".to_string(), amarr),
        ];
        let said = places.of(jita, &docks, &positions);
        let said: Vec<(&str, String)> = said.iter().map(|p| (p.name.as_str(), p.why())).collect();
        let want = [
            (
                "IV - Moon 4 - Caldari Navy Assembly Plant",
                "Docked".to_string(),
            ),
            ("Example Fort", "3 Items".to_string()),
        ];
        assert_eq!(said, want);
        assert!(places.of(amarr, &docks, &positions).is_empty());
    }
}
