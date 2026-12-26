//! Drone groups: the groups of the Drones window that a player makes, kept
//! by account (`ui.droneBlah2` in `core_user`), so all of its characters
//! share them. Which one a kind of ship uses is kept there too
//! (`ui.drones_favoriteGroupID_<ship type>`), by the group's ID.
//!
//! A group holds the item IDs of drones, the same that ESI lists, all of
//! one category. A drone is in one group at most. The groups may have
//! drones that no list has any more: they stay.
//!
//! Inspired by EVE Wrench, whose list of drones this uses
//! (`assets/eve/drones.json`) to suggest names.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::marshal::{self, Key, Node};

/// Of the Tech II one, for a player with every skill.
#[derive(Debug, Default, Deserialize)]
struct Stats {
    damage: Option<String>,
    /// Of five, or as many as can fly.
    dps: Option<f64>,
    /// What it repairs, mines or jams.
    effect: Option<String>,
}

/// A kind of drone, in all its versions.
#[derive(Debug, Deserialize)]
struct Drone {
    name: String,
    members: Vec<String>,
    stats: Stats,
}

fn all() -> &'static [Drone] {
    #[derive(Deserialize)]
    struct File {
        presets: Vec<Drone>,
    }
    static ALL: LazyLock<Vec<Drone>> = LazyLock::new(|| {
        let file: File = serde_json::from_str(include_str!("../../assets/eve/drones.json"))
            .expect("drones.json is ours");
        file.presets
    });
    &ALL
}

/// What a group of the drones so called could be called: "Hammerhead II" is
/// one of the Hammerheads, that do thermal damage.
pub fn suggest(drone: &str) -> String {
    let Some(kind) = kind(drone) else {
        return drone.to_string();
    };
    let stats = &kind.stats;
    let dps = stats.dps.map(|n| format!("{n:.0}dps"));
    let parts = [Some(kind.name.clone()), stats.damage.clone(), dps];
    let parts = parts.into_iter().chain([stats.effect.clone()]).flatten();
    parts.collect::<Vec<_>>().join(" | ")
}

/// The kind of a drone, by its name. The longest one counts, as a whole word.
fn kind(label: &str) -> Option<&'static Drone> {
    let names = all().iter().flat_map(|d| {
        let names = std::iter::once(&d.name).chain(&d.members);
        names.map(move |n| (n, d))
    });
    let is_of = |name: &str| {
        let rest = label.strip_prefix(name);
        rest.is_some_and(|r| !r.starts_with(char::is_alphanumeric))
    };
    let of = names.filter(|(name, _)| is_of(name));
    of.max_by_key(|(name, _)| name.len()).map(|(_, d)| d)
}

/// A group of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Tells it from the account's others, here only.
    pub key: usize,
    pub name: String,
    /// EVE's group of the types that may be in it. None until a new one has
    /// a drone.
    category: Option<u32>,
    pub drones: BTreeSet<u64>,
    /// What a ship that uses it has: its name and when it was made, or only
    /// the latter in old ones. None if it isn't in the file yet.
    id: Option<Node>,
}

impl Group {
    /// Whether drones of `category` may be in it.
    pub fn takes(&self, category: u32) -> bool {
        let fresh = self.id.is_none() && self.drones.is_empty();
        fresh || self.category.is_none_or(|c| c == category)
    }
}

/// What a kind of ship uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    None,
    /// A group, by its key.
    Group(usize),
    /// One that isn't there any more.
    Gone,
}

/// What an account has. It's changed here first, then in its file by
/// [`save`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    /// By name, those in the file.
    pub groups: Vec<Group>,
    /// By the ship's type.
    pub ships: BTreeMap<u32, Use>,
}

impl Account {
    pub fn group(&self, key: usize) -> Option<&Group> {
        self.groups.iter().find(|g| g.key == key)
    }

    /// The group a drone is in.
    pub fn of(&self, drone: u64) -> Option<usize> {
        let group = self.groups.iter().find(|g| g.drones.contains(&drone));
        group.map(|g| g.key)
    }

    /// Move drones to a group, or out of theirs. False if it's for others.
    pub fn put(&mut self, drones: &[u64], category: u32, to: Option<usize>) -> bool {
        if to.is_some_and(|key| !self.group(key).is_some_and(|g| g.takes(category))) {
            return false;
        }
        for group in &mut self.groups {
            if Some(group.key) == to {
                group.category = Some(category);
                group.drones.extend(drones);
            } else {
                group.drones.retain(|d| !drones.contains(d));
            }
        }
        true
    }

    /// `name`, with a number if a group has it already.
    pub fn free_name(&self, name: &str) -> String {
        let numbered = (2..).map(|n| format!("{name} {n}"));
        let mut names = std::iter::once(name.to_string()).chain(numbered);
        names.find(|n| self.is_free(n, None)).unwrap_or_default()
    }

    fn is_free(&self, name: &str, but: Option<usize>) -> bool {
        let others = self.groups.iter().filter(|g| Some(g.key) != but);
        !others.into_iter().any(|g| g.name == name)
    }

    fn check(&self, name: &str, but: Option<usize>) -> Result<String, String> {
        let name = name.trim();
        match name {
            "" => Err("A group needs a name.".into()),
            _ if !self.is_free(name, but) => Err(format!("There is a group {name} already.")),
            _ => Ok(name.into()),
        }
    }

    /// Add a group without drones. Its key.
    pub fn add(&mut self, name: &str) -> Result<usize, String> {
        let name = self.check(name, None)?;
        let key = self.groups.iter().map(|g| g.key + 1).max().unwrap_or(0);
        self.groups.push(Group {
            key,
            name,
            category: None,
            drones: BTreeSet::new(),
            id: None,
        });
        Ok(key)
    }

    pub fn rename(&mut self, key: usize, name: &str) -> Result<(), String> {
        let name = self.check(name, Some(key))?;
        if let Some(group) = self.groups.iter_mut().find(|g| g.key == key) {
            group.name = name;
        }
        Ok(())
    }

    /// Its drones are in no group then, and its ships use none.
    pub fn remove(&mut self, key: usize) {
        self.groups.retain(|g| g.key != key);
        let its = self.ships.values_mut().filter(|u| **u == Use::Group(key));
        its.for_each(|u| *u = Use::None);
    }

    /// The groups [`save`] keeps: EVE has none without a drone, but for those
    /// that were so in `before`.
    fn kept(&self, before: &Account) -> Vec<&Group> {
        let was_empty = |g: &Group| {
            let mut old = before.groups.iter();
            old.any(|b| b.id == g.id && b.drones.is_empty())
        };
        let groups = self.groups.iter();
        groups
            .filter(|g| !g.drones.is_empty() || was_empty(g))
            .collect()
    }

    /// How many groups and ships [`save`] would change in a file that has
    /// `before`. The ships of a group that goes count with it.
    pub fn changes(&self, before: &Account) -> usize {
        let kept = self.kept(before);
        let goes = |g: &&Group| !kept.iter().any(|k| k.id == g.id);
        let changed = kept.iter().filter(|g| !before.groups.contains(g)).count();
        let gone: Vec<usize> = before.groups.iter().filter(goes).map(|g| g.key).collect();
        let ships = self.ships.iter().filter(|(ship, uses)| {
            let now = match uses {
                Use::Group(key) if !kept.iter().any(|g| g.key == *key) => Use::None,
                uses => **uses,
            };
            let old = before.ships.get(ship).copied().unwrap_or(Use::None);
            let with_it = matches!(old, Use::Group(key) if gone.contains(&key));
            now != old && !(with_it && now == Use::None)
        });
        changed + gone.len() + ships.count()
    }

    /// Whether a file that had `before` has these changes: `file` is what's
    /// in it now, where new groups have an ID.
    pub fn is_saved(&self, before: &Account, file: &Account) -> bool {
        fn content<'a>(a: &'a Account, kept: &[&'a Group]) -> impl PartialEq + use<'a> {
            let groups: BTreeMap<_, _> = kept.iter().map(|g| (&g.name, &g.drones)).collect();
            let of = |(ship, uses): (&u32, &Use)| {
                let Use::Group(key) = uses else { return None };
                let group = kept.iter().find(|g| g.key == *key)?;
                Some((*ship, &group.name))
            };
            let ships: BTreeMap<_, _> = a.ships.iter().filter_map(of).collect();
            (groups, ships)
        }
        content(self, &self.kept(before)) == content(file, &file.groups.iter().collect::<Vec<_>>())
    }
}

/// The start of the key a ship type's group is kept under.
const SHIP: &str = "drones_favoriteGroupID_";
const GROUPS: &str = "droneBlah2";
/// EVE's None.
const NONE: u8 = 0x01;

pub fn read(root: &Node) -> Account {
    let Some(Node::Dict(ui)) = root.get("ui") else {
        return Account::default();
    };
    let stored = root.get("ui").and_then(|ui| ui.get(GROUPS));
    let mut groups: Vec<Group> = match stored.map(Node::value) {
        Some(Node::Dict(all)) => all.iter().filter_map(|(_, g)| group(g)).collect(),
        _ => Vec::new(),
    };
    groups.sort_by_cached_key(|g| (g.name.to_lowercase(), g.name.clone()));
    for (key, group) in groups.iter_mut().enumerate() {
        group.key = key;
    }
    let of = |(key, value): &(Node, Node)| {
        let ship = key.key_str()?.strip_prefix(SHIP)?.parse().ok()?;
        let its = value.value();
        let group = groups.iter().find(|g| g.id.as_ref() == Some(its));
        let uses = match group {
            Some(group) => Use::Group(group.key),
            None if its.op() == Some(NONE) => Use::None,
            None => Use::Gone,
        };
        Some((ship, uses))
    };
    let ships = ui.iter().filter_map(of).collect();
    Account { groups, ships }
}

/// One in the file. None if it isn't as expected: it's left alone then.
fn group(group: &Node) -> Option<Group> {
    let Node::Seq { items, .. } = group.get("droneIDs")? else {
        return None;
    };
    Some(Group {
        key: 0,
        name: group.get("label")?.key_str()?.to_string(),
        category: Some(group.get("droneGroupID")?.number()? as u32),
        drones: items.iter().map(drone).collect::<Option<_>>()?,
        id: Some(group.get("id")?.clone()),
    })
}

/// The item ID of a drone in a group.
fn drone(id: &Node) -> Option<u64> {
    match id.key()? {
        Key::Int(id) => u64::try_from(*id).ok(),
        _ => None,
    }
}

pub(super) fn raw(op: u8, payload: &[u8], key: Key) -> Node {
    let mut bytes = vec![op];
    bytes.extend(payload);
    let key = Some(key);
    Node::Raw { bytes, key }
}

/// A string with its size: 0x13 as bytes, 0x2E as UTF-8.
pub(super) fn string(op: u8, text: &str) -> Node {
    let mut sized = Vec::new();
    marshal::size(text.len(), &mut sized);
    sized.extend(text.bytes());
    raw(op, &sized, Key::Str(text.into()))
}

pub(super) fn setting(value: Node, now: i64) -> Node {
    let mut time = vec![8];
    time.extend(now.to_le_bytes());
    Node::Seq {
        op: 0x2C,
        items: vec![raw(0x2F, &time, Key::Int(now.into())), value],
    }
}

/// Now, as Windows and EVE count: in 100 ns since 1601.
pub(super) fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let since = since.unwrap_or_default().as_nanos() / 100;
    since as i64 + 116_444_736_000_000_000
}

/// A number as EVE writes it: in as few bytes as it can, with the sign.
fn long(n: u64) -> Node {
    let bytes = n.to_le_bytes();
    let used = (64 - n.leading_zeros() as usize) / 8 + 1;
    let mut sized = vec![used as u8];
    sized.extend(bytes.iter().chain(&[0]).take(used));
    raw(0x2F, &sized, Key::Int(n.into()))
}

fn category(id: u32) -> Node {
    match i8::try_from(id) {
        Ok(n) => raw(0x06, &n.to_le_bytes(), Key::Int(id.into())),
        Err(_) => raw(0x05, &(id as i16).to_le_bytes(), Key::Int(id.into())),
    }
}

fn list(items: Vec<Node>) -> Node {
    let op = match items.len() {
        0 => 0x26,
        1 => 0x27,
        _ => 0x15,
    };
    Node::Seq { op, items }
}

/// Make the groups in `root` those of `now`, that was `before` when read. A
/// group that's new, or that has lost its last drone, isn't kept without one.
pub fn save(root: &mut Node, before: &Account, now: &Account) -> Result<(), String> {
    if read(root) != *before {
        return Err("The drone groups have changed since: look at them again.".into());
    }
    let time = self::now();
    let ui = root.get_mut("ui").ok_or("no UI settings in the file")?;
    let kept = now.kept(before);
    let mut ids: BTreeMap<usize, Node> = BTreeMap::new();

    if ui.get(GROUPS).is_none() && !kept.is_empty() {
        let Node::Dict(all) = &mut *ui else {
            return Err("the UI settings aren't as expected".into());
        };
        all.push((string(0x13, GROUPS), setting(Node::Dict(Vec::new()), time)));
    }
    if let Some(stored) = ui.get_mut(GROUPS) {
        let Node::Dict(old) = stored.value() else {
            return Err("the drone groups aren't as expected".into());
        };
        let mut groups = Vec::new();
        for (key, node) in old {
            let id = node.get("id").cloned();
            // Those that weren't understood stay.
            if !before.groups.iter().any(|g| g.id == id) {
                groups.push((key.clone(), node.clone()));
            } else if let Some(group) = kept.iter().find(|g| g.id == id) {
                let (key, node, id) = changed(key, node, group)?;
                ids.insert(group.key, id);
                groups.push((key, node));
            }
        }
        for (i, group) in kept.iter().filter(|g| g.id.is_none()).enumerate() {
            // Told apart by when they were made.
            let made = (time + i as i64).to_string();
            let id = named(&group.name, string(0x13, &made));
            let new = Node::Dict(vec![
                (
                    string(0x13, "droneGroupID"),
                    category(group.category.unwrap_or_default()),
                ),
                (
                    string(0x13, "droneIDs"),
                    list(group.drones.iter().map(|d| long(*d)).collect()),
                ),
                (string(0x13, "id"), id.clone()),
                (string(0x13, "label"), string(0x2E, &group.name)),
            ]);
            ids.insert(group.key, id);
            groups.push((string(0x2E, &group.name), new));
        }
        if groups != *old {
            *stored = setting(Node::Dict(groups), time);
        }
    }

    for (ship, uses) in &now.ships {
        let none = || raw_none();
        let its = match uses {
            Use::Gone => continue,
            Use::None => none(),
            Use::Group(key) => ids.get(key).cloned().unwrap_or_else(none),
        };
        let key = format!("{SHIP}{ship}");
        match ui.get_mut(&key) {
            Some(old) if *old.value() == its => {}
            Some(old) => *old = setting(its, time),
            None if its.op() == Some(NONE) => {}
            None => {
                if let Node::Dict(all) = &mut *ui {
                    all.push((string(0x13, &key), setting(its, time)));
                }
            }
        }
    }
    Ok(())
}

fn raw_none() -> Node {
    Node::Raw {
        bytes: vec![NONE],
        key: None,
    }
}

fn named(name: &str, made: Node) -> Node {
    Node::Seq {
        op: 0x2C,
        items: vec![string(0x2E, name), made],
    }
}

/// A group in the file with the name and the drones it has now: its key,
/// itself and its ID, which has its name too.
fn changed(key: &Node, node: &Node, group: &Group) -> Result<(Node, Node, Node), String> {
    let (mut key, mut node) = (key.clone(), node.clone());
    let odd = || format!("the drone group {} isn't as expected", group.name);
    if node.get("label").and_then(Node::key_str) != Some(&group.name) {
        key = string(0x2E, &group.name);
        *node.get_mut("label").ok_or_else(odd)? = key.clone();
        if let Some(Node::Seq { items, .. }) = node.get_mut("id") {
            *items.first_mut().ok_or_else(odd)? = key.clone();
        }
    }
    let Some(Node::Seq { items, .. }) = node.get("droneIDs") else {
        return Err(odd());
    };
    // In the order they were, the new ones last.
    let old: Vec<u64> = items.iter().filter_map(drone).collect();
    if old.iter().copied().collect::<BTreeSet<_>>() != group.drones {
        let stay = items
            .iter()
            .filter(|i| drone(i).is_some_and(|d| group.drones.contains(&d)));
        let new = group.drones.iter().filter(|d| !old.contains(d));
        let drones = stay.cloned().chain(new.map(|d| long(*d))).collect();
        *node.get_mut("droneIDs").ok_or_else(odd)? = list(drones);
    }
    let id = node.get("id").ok_or_else(odd)?.clone();
    Ok((key, node, id))
}

#[cfg(test)]
mod tests {
    use super::super::marshal::test_util::*;
    use super::{setting, *};

    const LIGHT: [u64; 3] = [1_040_000_000_001, 1_040_000_000_002, 1_050_000_000_003];
    /// One that no list has.
    const LOST: u64 = 1_030_000_000_009;

    fn own(name: &str, category: i32, drones: &[u64], made: &str) -> (Node, Node) {
        let fields = vec![
            (s("droneGroupID"), i(category)),
            (
                s("droneIDs"),
                list(drones.iter().map(|d| long(*d)).collect()),
            ),
            (s("id"), named(name, s(made))),
            (s("label"), u(name)),
        ];
        (u(name), dict(fields))
    }

    fn file() -> Node {
        let groups = dict(vec![
            own("Thermal", 100, &[LOST, LIGHT[0]], "11"),
            own("Mining", 101, &[7], "12"),
        ]);
        let uses = |name, made| setting(named(name, s(made)), 1);
        let ui = dict(vec![
            (s("droneBlah2"), setting(groups, 1)),
            (s("drones_favoriteGroupID_24"), uses("Thermal", "11")),
            (s("drones_favoriteGroupID_25"), uses("Lost", "9")),
        ]);
        dict(vec![(s("ui"), ui)])
    }

    /// Save what `change` does, and read it back from the bytes.
    fn after(root: &Node, change: impl FnOnce(&mut Account)) -> (Node, Account) {
        let (before, mut root) = (read(root), root.clone());
        let mut now = before.clone();
        change(&mut now);
        save(&mut root, &before, &now).unwrap();
        let data = marshal::dump_checked(&root, "test").unwrap();
        let again = marshal::load(&data).unwrap();
        let account = read(&again);
        (again, account)
    }

    fn key(a: &Account, name: &str) -> usize {
        a.groups.iter().find(|g| g.name == name).unwrap().key
    }

    #[test]
    fn suggests_a_name() {
        assert_eq!(suggest("Hobgoblin II"), "Hobgoblin | Therm | 99dps");
        assert_eq!(suggest("Something Else"), "Something Else");
    }

    #[test]
    fn saving_without_changes_changes_nothing() {
        let root = file();
        assert_eq!(after(&root, |_| {}).0, root);
    }

    #[test]
    fn moves_drones_and_keeps_those_that_arent_known() {
        let (_, a) = after(&file(), |a| {
            let (thermal, mining) = (key(a, "Thermal"), key(a, "Mining"));
            assert!(a.put(&LIGHT[1..], 100, Some(thermal)));
            assert!(!a.put(&LIGHT[1..], 100, Some(mining)));
            assert!(a.put(&LIGHT[..1], 100, None));
        });
        let thermal = a.group(key(&a, "Thermal")).unwrap();
        assert_eq!(thermal.drones, BTreeSet::from([LOST, LIGHT[1], LIGHT[2]]));
    }

    #[test]
    fn a_new_group_is_kept_once_it_has_a_drone() {
        let bare = dict(vec![(s("ui"), dict(vec![]))]);
        let (root, a) = after(&bare, |a| {
            a.add("Nothing").unwrap();
            let one = a.add("One").unwrap();
            assert!(a.add("One").is_err());
            a.put(&LIGHT[..1], 100, Some(one));
            a.ships.insert(24, Use::Group(one));
        });
        assert_eq!(a.groups.len(), 1);
        assert_eq!(a.ships[&24], Use::Group(0));
        assert!(!a.groups[0].takes(101));
        let (_, a) = after(&root, |a| {
            a.put(&LIGHT[..1], 100, None);
        });
        assert!(a.groups.is_empty());
        assert_eq!(a.ships[&24], Use::None);
    }

    #[test]
    fn ships_follow_a_group_renamed_but_not_one_removed() {
        let root = file();
        let (_, a) = after(&root, |a| a.rename(key(a, "Thermal"), "Heat").unwrap());
        assert_eq!(a.ships[&24], Use::Group(key(&a, "Heat")));
        assert_eq!(a.ships[&25], Use::Gone);
        let (_, a) = after(&root, |a| a.remove(key(a, "Thermal")));
        assert_eq!((a.groups.len(), a.ships[&24]), (1, Use::None));
    }

    #[test]
    fn counts_what_saving_would_change() {
        let root = file();
        let before = read(&root);
        let mut now = before.clone();
        now.add("Nothing").unwrap();
        now.ships.insert(26, Use::None);
        assert_eq!(now.changes(&before), 0);
        // Its ship isn't another change.
        now.remove(key(&now, "Thermal"));
        assert_eq!(now.changes(&before), 1);
        let new = now.add("New").unwrap();
        now.put(&LIGHT[1..], 100, Some(new));
        now.ships.insert(26, Use::Group(new));
        assert_eq!(now.changes(&before), 3);

        assert!(!now.is_saved(&before, &before));
        let (_, file) = after(&root, |a| *a = now.clone());
        assert!(now.is_saved(&before, &file));
    }

    #[test]
    fn refuses_a_file_that_changed_since() {
        let before = read(&file());
        let (mut root, _) = after(&file(), |a| a.remove(0));
        assert!(save(&mut root, &before, &before).is_err());
    }
}
