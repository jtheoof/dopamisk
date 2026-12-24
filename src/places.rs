//! The places of my characters, by system: where they have something, and
//! where they're docked. For the map, from what's known already: nothing
//! here asks EVE.

use crate::alerts::docked::Dock;
use crate::assets::load::Spot;
use crate::assets::tree::Tree;
use crate::eve_data;
use std::collections::{BTreeMap, HashMap};

/// A station or a structure that's of interest to some of my characters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub id: u64,
    /// Without its system's name: see [`short`].
    pub name: String,
    /// What's in it, as EVE counts it: not what's in that.
    pub items: usize,
    /// Who is docked there.
    pub docked: Vec<String>,
}

impl Place {
    /// Why it's listed, in a few words: "380 Items", "Docked".
    pub fn why(&self) -> String {
        let docked = (!self.docked.is_empty()).then(|| "Docked".to_string());
        let items = match self.items {
            0 => None,
            1 => Some("1 Item".into()),
            n => Some(format!("{} Items", crate::scanner::thousands(n as u64))),
        };
        let why: Vec<String> = docked.into_iter().chain(items).collect();
        why.join(", ")
    }
}

/// By the system's index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places(HashMap<usize, Vec<Place>>);

impl Places {
    /// Of what's kept of their assets.
    pub fn new(assets: &Tree) -> Places {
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
        }
        places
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
    /// who are still in that system. The one with the most in it is first.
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
            let first = |p: &Place| (p.docked.is_empty(), std::cmp::Reverse(p.items));
            (first(a).cmp(&first(b))).then_with(|| order(&a.name).cmp(&order(&b.name)))
        });
        places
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
        let places = Places::new(&tree);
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
