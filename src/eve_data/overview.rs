//! The groups that a filter of EVE's overview can show, such as Assault
//! Frigate or Stargate, from `assets/eve/overview.json`.

use serde::Deserialize;
use std::collections::BTreeMap;

use super::types::Group;

const JSON: &str = include_str!("../../assets/eve/overview.json");

#[derive(Deserialize)]
struct File {
    categories: Vec<(u32, String)>,
    whole: Vec<u32>,
    groups: Vec<Group>,
    not_listed: Vec<u32>,
}

pub struct Listed {
    pub categories: BTreeMap<u32, String>,
    /// The categories whose new groups are listed too.
    pub whole: Vec<u32>,
    pub groups: BTreeMap<u32, Group>,
    /// Groups of these categories that no overview has.
    pub not_listed: Vec<u32>,
}

impl Listed {
    pub(super) fn load() -> Result<Self, String> {
        let file: File = serde_json::from_str(JSON)
            .map_err(|e| format!("the overview's groups don't parse: {e}"))?;
        Ok(Listed {
            categories: file.categories.into_iter().collect(),
            whole: file.whole,
            groups: file.groups.into_iter().map(|g| (g.id, g)).collect(),
            not_listed: file.not_listed,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::eve_data::{listed, types};

    #[test]
    fn every_ship_is_in_a_listed_group() {
        let listed = listed();
        for class in types().ship_classes() {
            assert!(listed.groups.values().any(|g| g.name == class), "{class}");
        }
        let of = |category: &str| {
            let of_it = |c: &u32| listed.categories[c] == category;
            let groups = listed.groups.values();
            groups.filter(|g| of_it(&g.category)).count()
        };
        assert!((45..80).contains(&of("Ship")), "{}", of("Ship"));
        assert!(of("Entity") > 400);
        // Bombs and probes, not every kind of ammunition.
        assert!((5..20).contains(&of("Charge")));
    }

    #[test]
    fn what_is_left_out_is_in_no_list() {
        let listed = listed();
        assert!(!listed.not_listed.is_empty());
        for id in &listed.not_listed {
            assert!(!listed.groups.contains_key(id), "{id}");
        }
        for group in listed.groups.values() {
            assert!(listed.categories.contains_key(&group.category));
        }
    }
}
