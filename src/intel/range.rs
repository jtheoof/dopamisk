//! How near intel is to count: the range chosen in an Intel window. The
//! map's cards follow the main one's.

use std::collections::{HashMap, HashSet};

use crate::config::{Config, Following, Near};
use crate::eve_data::{self, universe::Region};
use crate::eve_focus;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Range {
    pub near: Near,
    /// How many jumps at most, where it's jumps that count.
    pub jumps: u32,
    /// The regions, by ID, where it's those.
    regions: HashSet<u32>,
}

impl Range {
    /// The main Intel window's, with the characters where they are now.
    pub fn main(config: &Config, positions: &[(String, usize)]) -> Range {
        let main = config.intel.main();
        Range::of(main.near, main.jumps, config, positions)
    }

    /// So near, or so many jumps away.
    pub fn of(near: Near, jumps: u32, config: &Config, positions: &[(String, usize)]) -> Range {
        let universe = eve_data::universe();
        let region = |&(_, system): &(String, usize)| universe.systems[system].region;
        let regions = match near {
            Near::Jumps | Near::Everywhere | Near::Alerts => HashSet::new(),
            Near::Regions => positions.iter().map(region).collect(),
            Near::Map => {
                // The main's, or that of the first who's there, and that of
                // whoever the map follows: it isn't among those it was left
                // with.
                let find = |who: Option<&str>| {
                    let who = who?;
                    positions.iter().find(|(name, _)| name == who)
                };
                let main = find(config.main_character.as_deref());
                let followed = find(followed(config, flown().as_deref()));
                let open = |r: &&Region| config.map.regions.contains(&r.name);
                (universe.regions.iter().filter(open).map(|r| r.id))
                    .chain(main.or_else(|| positions.first()).map(region))
                    .chain(followed.map(region))
                    .collect()
            }
        };
        Range {
            near,
            jumps,
            regions,
        }
    }

    /// Whether a system is in it, with the jumps from the nearest
    /// character to each.
    pub fn has(&self, system: usize, jumps: &HashMap<usize, u32>) -> bool {
        match self.near {
            Near::Everywhere => true,
            Near::Alerts => false,
            Near::Regions | Near::Map => {
                let region = eve_data::universe().systems[system].region;
                self.regions.contains(&region)
            }
            Near::Jumps => jumps.get(&system).is_some_and(|&n| n <= self.jumps),
        }
    }
}

/// Whom the map follows, if not the main. `flown`: who has the focus.
fn followed<'a>(config: &'a Config, flown: Option<&'a str>) -> Option<&'a str> {
    match &config.map.following {
        _ if !config.map.follow => None,
        Following::Main => None,
        Following::Flying => flown,
        Following::Character(name) => Some(name),
    }
}

/// The character of the EVE client that had the focus last, while it's told.
fn flown() -> Option<String> {
    eve_focus::last().filter(|_| eve_focus::is_told())
}

/// What a range is called.
pub fn label(near: Near, jumps: u32) -> String {
    match (near, jumps) {
        (Near::Alerts, _) => "Only Alerts".into(),
        (Near::Everywhere, _) => "All of New Eden".into(),
        (Near::Regions, _) => "Characters' Regions".into(),
        (Near::Map, _) => "Regions Open on the Map".into(),
        (Near::Jumps, 1) => "Within 1 Jump".into(),
        (Near::Jumps, n) => format!("Within {n} Jumps"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(name: &str) -> usize {
        eve_data::universe().find(name).unwrap()
    }

    #[test]
    fn follows_the_characters_and_the_map() {
        let jumps = eve_data::universe().jumps([system("Jita")], u32::MAX);
        let alts = [
            ("Alt".to_string(), system("Amarr")),
            ("Main".to_string(), system("Jita")),
        ];
        let mut config = Config::build_default(1920, 1080);
        config.main_character = Some("Main".into());
        config.map.regions = vec!["Catch".into()];
        let mut has = |near| {
            config.intel.windows[0].near = near;
            let range = Range::main(&config, &alts);
            ["Perimeter", "Amarr", "HED-GP"].map(|name| range.has(system(name), &jumps))
        };
        assert_eq!(has(Near::Jumps), [true, false, false]);
        assert_eq!(has(Near::Regions), [true, true, false]);
        assert_eq!(has(Near::Map), [true, false, true]);
        assert_eq!(has(Near::Everywhere), [true, true, true]);
        // The map follows another: their region's open there, and the main's
        // stays in it.
        config.map.regions.clear();
        config.map.following = Following::Character("Alt".into());
        let mut has = |follow| {
            config.map.follow = follow;
            config.intel.windows[0].near = Near::Map;
            let range = Range::main(&config, &alts);
            ["Perimeter", "Amarr", "HED-GP"].map(|name| range.has(system(name), &jumps))
        };
        assert_eq!(has(true), [true, true, false]);
        assert_eq!(has(false), [true, false, false]);
        config.map.following = Following::Flying;
        assert_eq!(followed(&config, Some("Alt")), None, "it doesn't follow");
        config.map.follow = true;
        assert_eq!(followed(&config, Some("Alt")), Some("Alt"));
        assert_eq!(followed(&config, None), None);
        // Nobody's location is known.
        assert!(!Range::default().has(system("Jita"), &HashMap::new()));
    }
}
