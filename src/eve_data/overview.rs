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
    npc: Vec<(String, Vec<u32>)>,
    unseen: Vec<u32>,
    types: Vec<(u32, usize, Vec<String>)>,
}

pub struct Listed {
    pub categories: BTreeMap<u32, String>,
    /// The categories whose new groups are listed too.
    pub whole: Vec<u32>,
    pub groups: BTreeMap<u32, Group>,
    /// Groups of these categories that no overview has.
    pub not_listed: Vec<u32>,
    /// The rows of EVE's own list that are several groups, and those groups.
    pub npc: Vec<(String, Vec<u32>)>,
    /// Groups that filters can have, but EVE's own list doesn't show.
    pub unseen: Vec<u32>,
    /// How many types each group has, and the names of the first ones.
    types: BTreeMap<u32, (usize, Vec<String>)>,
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
            npc: file.npc,
            unseen: file.unseen,
            types: (file.types.into_iter())
                .map(|(group, count, names)| (group, (count, names)))
                .collect(),
        })
    }

    /// What's in a group, to say what it is: "Bantam, Condor, Griffin and 48
    /// more". Nothing if that's not known, or only says its name again.
    pub fn examples(&self, group: u32) -> Option<String> {
        let (count, names) = self.types.get(&group)?;
        let same = |g: &Group| *names == [g.name.as_str()];
        if self.groups.get(&group).is_some_and(same) {
            return None;
        }
        Some(match (count - names.len(), names.split_last()?) {
            (0, (only, [])) => only.clone(),
            (0, (last, first)) => format!("{} and {last}", first.join(", ")),
            (more, _) => format!("{} and {more} more", names.join(", ")),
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
    fn a_group_is_told_by_its_types() {
        let listed = listed();
        let of = |name: &str| {
            let group = listed.groups.values().find(|g| g.name == name).unwrap();
            listed.examples(group.id)
        };
        let frigates = of("Frigate").unwrap();
        assert!(
            frigates.starts_with("Bantam, Condor, Griffin and "),
            "{frigates}"
        );
        assert_eq!(of("Asteroid Belt").unwrap(), "Asteroid Belt and Ice Field");
        assert_eq!(of("Capital Industrial Ship").unwrap(), "Rorqual");
        // It would say Moon again.
        assert_eq!(of("Moon"), None);
        // Nothing is in it, and one EVE added since.
        assert_eq!(of("Flashpoint"), None);
        assert_eq!(listed.examples(99_001), None);
    }

    /// As many as EVE's own list had when its rows were compared.
    #[test]
    fn eves_npc_rows_have_what_its_list_leaves_out() {
        let listed = listed();
        let npc: Vec<u32> = listed.npc.iter().flat_map(|(_, g)| g.clone()).collect();
        let mut apart = npc.clone();
        apart.extend(&listed.unseen);
        apart.sort();
        apart.dedup();
        assert_eq!(apart.len(), npc.len() + listed.unseen.len());
        for id in &apart {
            assert!(listed.groups.contains_key(id), "{id}");
        }
        for (name, groups) in &listed.npc {
            assert!(name.ends_with(" NPC") && !groups.is_empty(), "{name}");
            for id in groups {
                let category = listed.groups[id].category;
                assert_eq!(listed.categories[&category], "Entity");
            }
        }
        assert_eq!(listed.npc.len(), 6);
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
