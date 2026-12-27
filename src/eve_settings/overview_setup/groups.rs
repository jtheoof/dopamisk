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

/// What EVE's own list has NPCs' groups under, instead of their category. No
/// category has this number.
pub const NPC: u32 = 0;

/// A category, and what a filter has of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub id: u32,
    pub name: String,
    /// By name, those with a mark before it last, as in EVE.
    pub rows: Vec<Row>,
    pub count: Count,
    /// How many rows it has, and how many of them have something in the
    /// filter, whichever are searched for.
    pub rows_all: usize,
    pub rows_on: usize,
}

impl Part {
    pub fn groups(&self) -> impl Iterator<Item = &Listed> + Clone {
        self.rows.iter().flat_map(|r| &r.groups)
    }

    /// Count again what it has, before anything is searched for.
    fn count(&mut self) {
        self.count = Count::default();
        for row in &self.rows {
            self.count.all += row.count.all;
            self.count.on += row.count.on;
        }
        self.rows_all = self.rows.iter().filter(|r| r.count.all > 0).count();
        self.rows_on = self.rows.iter().filter(|r| r.count.on > 0).count();
    }
}

/// How many groups something has, and how many of them are in the filter,
/// whichever are searched for. One that EVE's own list doesn't have only
/// counts while it's in the filter.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub all: usize,
    pub on: usize,
}

impl Count {
    fn of(groups: &[Listed]) -> Count {
        Count {
            all: groups.iter().filter(|g| g.on || !g.unseen).count(),
            on: groups.iter().filter(|g| g.on).count(),
        }
    }

    pub fn is_every(self) -> bool {
        self.on == self.all && self.on > 0
    }

    pub fn is_some(self) -> bool {
        self.on > 0
    }
}

/// A row of EVE's own list: a group, or several under [`NPC`].
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub groups: Vec<Listed>,
    pub count: Count,
    /// Something in it was searched for, not the row itself.
    pub found: bool,
}

impl Row {
    fn of(name: String, groups: Vec<Listed>) -> Row {
        Row {
            name,
            count: Count::of(&groups),
            groups,
            found: false,
        }
    }
}

/// A group, and whether it's in the filter.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: i128,
    pub name: String,
    pub is_new: bool,
    /// EVE's own list doesn't have it.
    pub unseen: bool,
    pub on: bool,
}

/// What a filter can show, by category, and the numbers in it nobody knows.
pub fn parts(filter: &Filter, known: &BTreeMap<i128, Known>) -> (Vec<Part>, Vec<i128>) {
    let own = listed();
    let is = |id: i128, of: &[u32]| of.iter().any(|g| i128::from(*g) == id);
    let mut npc: Vec<Vec<Listed>> = own.npc.iter().map(|_| Vec::new()).collect();
    let mut parts: BTreeMap<u32, Part> = BTreeMap::new();
    for (&id, group) in known {
        let its = Listed {
            id,
            name: group.name.clone(),
            is_new: group.is_new,
            unseen: is(id, &own.unseen),
            on: filter.groups.contains(&id),
        };
        if let Some(row) = own.npc.iter().position(|(_, ids)| is(id, ids)) {
            npc[row].push(its);
            continue;
        }
        let part = parts.entry(group.category).or_insert_with(|| {
            let name = own.categories.get(&group.category);
            Part {
                id: group.category,
                name: name.cloned().unwrap_or_default(),
                rows: Vec::new(),
                ..Part::default()
            }
        });
        part.rows.push(Row::of(its.name.clone(), vec![its]));
    }
    let mut parts: Vec<Part> = parts.into_values().collect();
    let rows = own.npc.iter().zip(npc);
    let rows = rows.filter(|(_, groups)| !groups.is_empty());
    let rows: Vec<Row> = rows
        .map(|((name, _), mut groups)| {
            groups.sort_by(|a, b| a.name.cmp(&b.name));
            Row::of(name.clone(), groups)
        })
        .collect();
    if !rows.is_empty() {
        parts.push(Part {
            id: NPC,
            name: "NPC".into(),
            rows,
            ..Part::default()
        });
    }
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    for part in &mut parts {
        // "♦ Titan" is after every letter by itself.
        part.rows.sort_by(|a, b| a.name.cmp(&b.name));
        part.count();
    }
    let unknown = filter.groups.iter().filter(|id| !known.contains_key(id));
    (parts, unknown.copied().collect())
}

/// Leave what's called so and `listed`: a category or a row that's called so
/// has all that's in it.
pub fn search(parts: &mut Vec<Part>, called: &str, listed: impl Fn(&Listed) -> bool) {
    let called = called.trim().to_lowercase();
    let is = |name: &str| name.to_lowercase().contains(&called);
    for part in parts.iter_mut() {
        let named = is(&part.name);
        for row in &mut part.rows {
            let named = named || is(&row.name);
            row.groups.retain(|g| (named || is(&g.name)) && listed(g));
            row.found = !named;
        }
        part.rows.retain(|r| !r.groups.is_empty());
    }
    parts.retain(|p| !p.rows.is_empty());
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
            for group in part.groups() {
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

    fn of(groups: &[i128]) -> Vec<Part> {
        let known = Groups::open(Path::new("/nowhere")).known();
        let filter = Filter {
            name: "Mine".into(),
            was: None,
            groups: groups.iter().copied().collect(),
            exceptions: BTreeMap::new(),
        };
        parts(&filter, &known).0
    }

    /// As on pictures of EVE's own list, by category.
    #[test]
    fn the_rows_are_those_of_eves_own_list() {
        let mut all = of(&[]);
        search(&mut all, "", |g| !g.unseen);
        let rows: Vec<_> = all.iter().map(|p| (&*p.name, p.rows.len())).collect();
        let eves = [
            ("Asteroid", 46),
            ("Celestial", 54),
            ("Charge", 7),
            ("Deployable", 16),
            ("Drone", 8),
            ("Entity", 275),
            ("Fighter", 6),
            ("NPC", 6),
            ("Orbitals", 3),
            ("Ship", 50),
            ("Sovereignty Structures", 2),
            ("Starbase", 26),
            ("Station", 1),
            ("Structure", 12),
        ];
        assert_eq!(rows, eves);
        for part in ["Entity", "Structure"] {
            let part = all.iter().find(|p| p.name == part).unwrap();
            let marked = |r: &Row| r.name.starts_with('♦');
            let first = part.rows.iter().position(marked).unwrap();
            assert!(first > 0 && part.rows[first..].iter().all(marked));
        }
    }

    #[test]
    fn every_known_group_is_in_one_row() {
        let known = Groups::open(Path::new("/nowhere")).known();
        let all = of(&[]);
        let mut ids: Vec<i128> = all.iter().flat_map(Part::groups).map(|g| g.id).collect();
        ids.sort();
        assert!(ids.iter().eq(known.keys()));
    }

    #[test]
    fn one_that_eve_does_not_list_counts_while_its_in() {
        let group = |on, unseen| Listed {
            id: 1,
            name: "Zombie Entities".into(),
            is_new: false,
            unseen,
            on,
        };
        let count = |groups: &[Listed]| Count::of(groups);
        let all = count(&[group(true, false), group(false, true)]);
        assert!(all.is_every() && all.all == 1);
        assert_eq!(count(&[group(true, false), group(true, true)]).all, 2);
        assert!(!count(&[group(false, true)]).is_every());
    }

    #[test]
    fn what_is_in_a_row_is_found() {
        let shown = |called: &str| {
            let mut all = of(&[]);
            search(&mut all, called, |g| !g.unseen);
            let npc = all.into_iter().find(|p| p.id == NPC);
            let rows = npc.into_iter().flat_map(|p| p.rows);
            rows.map(|r| (r.name, r.groups.len(), r.count.all, r.found))
                .collect::<Vec<_>>()
        };
        let mission = || "Mission NPC".to_string();
        assert_eq!(shown("mission npc"), [(mission(), 18, 18, false)]);
        assert_eq!(shown("Thukker Cruiser"), [(mission(), 1, 18, true)]);
        let mut some = of(&[822, 824, 337]);
        search(&mut some, "Thukker", |_| true);
        let row = &some[0].rows[0];
        assert_eq!((row.groups.len(), row.count), (6, Count { all: 18, on: 3 }));
        // Its category, too, is told of all of it.
        let npc = &some[0];
        assert_eq!((npc.count.on, npc.count.all), (3, 155));
        assert_eq!((npc.rows_on, npc.rows_all), (1, 6));
        assert!(npc.count.is_some() && !npc.count.is_every());
        assert_eq!(shown("NPC").len(), 6);
        assert_eq!(shown("stargate"), []);
    }
}
