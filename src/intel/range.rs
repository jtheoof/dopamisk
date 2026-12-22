//! How near intel is to count: the range chosen in an Intel window, or for
//! the lists beside the dock and over the map, which the map's popups follow.

use std::collections::{HashMap, HashSet};

use crate::config::{Config, Near};
use crate::eve_data::{self, universe::Region};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Range {
    pub near: Near,
    /// How many jumps at most, where it's jumps that count.
    pub jumps: u32,
    /// The regions, by ID, where it's those.
    regions: HashSet<u32>,
}

impl Range {
    /// The dock's and the map's lists', with the characters where they are
    /// now.
    pub fn new(config: &Config, positions: &[(String, usize)]) -> Range {
        let feed = &config.intel.feed;
        Range::of(feed.near, feed.jumps, config, positions)
    }

    /// So near, or so many jumps away.
    pub fn of(near: Near, jumps: u32, config: &Config, positions: &[(String, usize)]) -> Range {
        let universe = eve_data::universe();
        let region = |&(_, system): &(String, usize)| universe.systems[system].region;
        let regions = match near {
            Near::Jumps | Near::Everywhere | Near::Alerts => HashSet::new(),
            Near::Regions => positions.iter().map(region).collect(),
            Near::Map => {
                // The map follows the main, or the first who's there.
                let main = config.main_character.as_ref();
                let main = positions.iter().find(|(name, _)| Some(name) == main);
                let open = |r: &&Region| config.map.regions.contains(&r.name);
                (universe.regions.iter().filter(open).map(|r| r.id))
                    .chain(main.or_else(|| positions.first()).map(region))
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

/// What a range is called.
pub fn label(near: Near, jumps: u32) -> String {
    match (near, jumps) {
        (Near::Alerts, _) => "Only My Alerts".into(),
        (Near::Everywhere, _) => "All of New Eden".into(),
        (Near::Regions, _) => "My Characters' Regions".into(),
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
            config.intel.feed.near = near;
            let range = Range::new(&config, &alts);
            ["Perimeter", "Amarr", "HED-GP"].map(|name| range.has(system(name), &jumps))
        };
        assert_eq!(has(Near::Jumps), [true, false, false]);
        assert_eq!(has(Near::Regions), [true, true, false]);
        assert_eq!(has(Near::Map), [true, false, true]);
        assert_eq!(has(Near::Everywhere), [true, true, true]);
        // Nobody's location is known.
        assert!(!Range::default().has(system("Jita"), &HashMap::new()));
    }
}
