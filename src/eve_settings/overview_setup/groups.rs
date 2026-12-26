//! What the groups in a filter are. Dopamisk comes with those that EVE had
//! when it was made; what EVE adds later is asked of ESI, at most once a
//! day, and kept on disk. A group that neither knows stays in the filter,
//! by its number.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use super::Filter;
use crate::eve_api::{in_parallel, Api};
use crate::eve_data::listed;

/// CCP took groups out of ESI for newer dates, as they're in its static
/// data, but goes on answering with this one.
const ESI_DATE: &str = "2026-08-18";
const DAY: i64 = 24 * 3600;
/// ESI has them anew at 11:05 UTC. Some minutes later, for it to be done.
const FRESH: i64 = 11 * 3600 + 15 * 60;
/// Before it's asked again when it didn't answer.
const AGAIN: i64 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub category: u32,
    /// EVE has it since Dopamisk was made.
    pub is_new: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// There's nothing new before then, in seconds since 1970.
    until: i64,
    /// Name and category.
    groups: BTreeMap<u32, (String, u32)>,
}

pub struct Groups {
    path: PathBuf,
    kept: Mutex<Kept>,
}

/// What ESI says.
#[derive(Deserialize)]
struct Category {
    groups: Vec<u32>,
}

#[derive(Deserialize)]
struct Group {
    name: String,
    category_id: u32,
}

impl Groups {
    pub fn shared() -> &'static Groups {
        static GROUPS: OnceLock<Groups> = OnceLock::new();
        GROUPS.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Groups::open(&dir.join("dopamisk").join("overview-groups.json"))
        })
    }

    /// Nothing if the file isn't there or can't be read: it's only a cache.
    fn open(path: &Path) -> Groups {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Groups {
            path: path.to_path_buf(),
            kept: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    /// All that are known, by number.
    pub fn known(&self) -> BTreeMap<i128, Known> {
        let own = listed();
        let kept = self.kept.lock().unwrap();
        let new = kept.groups.iter().map(|(id, (name, category))| {
            let known = Known {
                name: name.clone(),
                category: *category,
                is_new: true,
            };
            (i128::from(*id), known)
        });
        let own = own.groups.values().map(|g| {
            let known = Known {
                name: g.name.clone(),
                category: g.category,
                is_new: false,
            };
            (i128::from(g.id), known)
        });
        // Its own last: they aren't new.
        new.chain(own).collect()
    }

    /// Ask ESI for what's new, if there may be any: call it from a worker
    /// thread. Whether there was.
    pub fn learn(&self) -> bool {
        let api = Api::shared();
        let ask = |what: &str, id: u32| format!("universe/{what}/{id}");
        self.learn_by(
            crate::pilots::now(),
            |id| api.get_of(&ask("categories", id), ESI_DATE),
            |id| api.get_of(&ask("groups", id), ESI_DATE),
        )
    }

    fn learn_by(
        &self,
        now: i64,
        category: impl Fn(u32) -> Option<Category> + Sync,
        group: impl Fn(u32) -> Option<Group> + Sync,
    ) -> bool {
        if now < self.kept.lock().unwrap().until {
            return false;
        }
        let own = listed();
        let categories = in_parallel(&own.whole, |id| category(*id));
        let mut all_there = categories.iter().all(Option::is_some);
        let known = |id: &u32| {
            own.groups.contains_key(id)
                || own.not_listed.contains(id)
                || self.kept.lock().unwrap().groups.contains_key(id)
        };
        let ids: BTreeSet<u32> = (categories.into_iter().flatten())
            .flat_map(|c| c.groups)
            .filter(|id| !known(id))
            .collect();
        let ids: Vec<u32> = ids.into_iter().collect();
        let mut found = Vec::new();
        for (id, group) in ids.iter().zip(in_parallel(&ids, |id| group(*id))) {
            match group {
                Some(g) => found.push((*id, (g.name, g.category_id))),
                None => all_there = false,
            }
        }
        let news = !found.is_empty();
        let mut kept = self.kept.lock().unwrap();
        kept.groups.extend(found);
        kept.until = match all_there {
            true => now + DAY - (now - FRESH).rem_euclid(DAY),
            false => now + AGAIN,
        };
        self.save(&kept);
        news
    }

    fn save(&self, kept: &Kept) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = (self.path).with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, serde_json::to_string(kept)?)?;
            std::fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            eprintln!("Couldn't remember EVE's new groups: {e}");
        }
    }
}

/// A category, and what a filter has of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub id: u32,
    pub name: String,
    /// By name.
    pub groups: Vec<Listed>,
}

/// A group, and whether it's in the filter.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: i128,
    pub name: String,
    pub is_new: bool,
    pub on: bool,
}

/// What a filter can show, by category, and the numbers in it nobody knows.
pub fn parts(filter: &Filter, known: &BTreeMap<i128, Known>) -> (Vec<Part>, Vec<i128>) {
    let mut parts: BTreeMap<u32, Part> = BTreeMap::new();
    for (&id, group) in known {
        let part = parts.entry(group.category).or_insert_with(|| {
            let name = listed().categories.get(&group.category);
            Part {
                id: group.category,
                name: name.cloned().unwrap_or_default(),
                groups: Vec::new(),
            }
        });
        part.groups.push(Listed {
            id,
            name: group.name.clone(),
            is_new: group.is_new,
            on: filter.groups.contains(&id),
        });
    }
    let mut parts: Vec<Part> = parts.into_values().collect();
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    for part in &mut parts {
        part.groups.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let unknown = filter.groups.iter().filter(|id| !known.contains_key(id));
    (parts, unknown.copied().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: i64 = 20_000 * DAY + 12 * 3600;

    fn there(ids: &[u32]) -> impl Fn(u32) -> Option<Category> + Sync + '_ {
        |id| {
            Some(Category {
                groups: if id == 6 { ids.to_vec() } else { Vec::new() },
            })
        }
    }

    fn hovercraft(id: u32) -> Option<Group> {
        (id == 99_001).then(|| Group {
            name: "Hovercraft".into(),
            category_id: 6,
        })
    }

    #[test]
    fn learns_what_eve_adds_once_a_day() {
        let dir = crate::test_dir::TestDir::new();
        let groups = Groups::open(&dir.join("cache/groups.json"));
        assert!(!groups.known()[&25].is_new);
        // 25 is known, and of those left out nothing is said.
        let not_listed = listed().not_listed[0];
        let there_now = [25, not_listed, 99_001];
        assert!(groups.learn_by(NOON, there(&there_now), hovercraft));
        let groups = Groups::open(&groups.path);
        let known = groups.known();
        assert!(known[&99_001].is_new && known[&99_001].name == "Hovercraft");
        assert!(!known.contains_key(&i128::from(not_listed)));
        // Not before ESI has them anew, the next day at 11.
        let never = |_: u32| -> Option<Category> { panic!("asked again") };
        assert!(!groups.learn_by(NOON + DAY - 3600, never, hovercraft));
        let asked = Mutex::new(0);
        let again = |_: u32| -> Option<Category> {
            *asked.lock().unwrap() += 1;
            None
        };
        assert!(!groups.learn_by(NOON + DAY, again, hovercraft));
        assert_eq!(*asked.lock().unwrap(), listed().whole.len());
        // It didn't answer: what's kept stays, and it's asked again soon.
        assert!(groups.known().contains_key(&99_001));
        assert!(!groups.learn_by(NOON + DAY + 60, never, hovercraft));
        assert!(!groups.learn_by(NOON + DAY + AGAIN, there(&there_now), hovercraft));
    }

    #[test]
    fn a_filters_groups_are_told_by_category() {
        let known = |id: i128, name: &str, category| {
            let known = Known {
                name: name.into(),
                category,
                is_new: false,
            };
            (id, known)
        };
        let known = BTreeMap::from([
            known(25, "Frigate", 6),
            known(26, "Cruiser", 6),
            known(10, "Stargate", 2),
        ]);
        let filter = Filter {
            name: "Mine".into(),
            was: None,
            groups: BTreeSet::from([25, 1234]),
            exceptions: BTreeMap::new(),
        };
        let (parts, unknown) = parts(&filter, &known);
        let mut said = Vec::new();
        for part in &parts {
            for group in &part.groups {
                said.push((&*part.name, &*group.name, group.on));
            }
        }
        let all = [
            ("Celestial", "Stargate", false),
            ("Ship", "Cruiser", false),
            ("Ship", "Frigate", true),
        ];
        assert_eq!(said, all);
        assert_eq!(unknown, [1234]);
    }
}
