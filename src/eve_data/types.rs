//! Item types, from `assets/eve/types.json`: ships by the names players
//! give them, and what a d-scan shows.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

const JSON: &str = include_str!("../../assets/eve/types.json");

/// Category IDs, as in the game's data.
pub const SHIP: u32 = 6;
/// The categories of what players have in space, and of what's there anyway.
const NOT_NPCS: [&str; 10] = [
    "Ship",
    "Drone",
    "Fighter",
    "Deployable",
    "Starbase",
    "Structure",
    "Sovereignty Structures",
    "Orbitals",
    "Station",
    "Celestial",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    pub id: u32,
    pub name: String,
    pub group: u32,
    /// In m3, assembled.
    pub volume: f64,
    /// In m3, as it's moved and sold: the same for most.
    pub packaged: f64,
    /// In kg, for ships.
    pub mass: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub category: u32,
}

/// ID, name, group and volume, then the volume when packaged if it's
/// another, and the mass of a ship.
#[derive(Deserialize)]
struct Row(
    u32,
    String,
    u32,
    f64,
    #[serde(default)] Option<f64>,
    #[serde(default)] f64,
);

#[derive(Deserialize)]
struct File {
    categories: Vec<(u32, String)>,
    groups: Vec<Group>,
    types: Vec<Row>,
    ship_names: Vec<(String, u32)>,
    unnamed: Vec<(u32, u32)>,
    npcs: HashSet<String>,
    mining_holds: Vec<(u32, f64, f64)>,
}

pub struct Types {
    categories: HashMap<u32, String>,
    groups: HashMap<u32, Group>,
    types: HashMap<u32, Type>,
    /// Types the file has no name for, and their group.
    unnamed: HashMap<u32, u32>,
    names: HashSet<String>,
    npcs: HashSet<String>,
    mining_holds: HashMap<u32, (f64, f64)>,
    /// Lowercase name to type.
    ships: HashMap<String, u32>,
}

/// Short names and usual misspellings, lowercase.
const NICKNAMES: &[(&str, &str)] = &[
    ("kiki", "Kikimora"),
    ("iki", "Ikitursa"),
    ("stileto", "Stiletto"),
    ("stilleto", "Stiletto"),
    ("stilletto", "Stiletto"),
    ("pod", "Capsule"),
    ("execuror", "Exequror"),
    ("exequoror", "Exequror"),
    ("exeq", "Exequror"),
    ("incursis", "Incursus"),
    ("cerb", "Cerberus"),
    ("orthus", "Orthrus"),
    ("retri", "Retribution"),
    ("sythe", "Scythe"),
    ("trasher", "Thrasher"),
    ("auguror", "Augoror"),
    ("porp", "Porpoise"),
    ("bni", "Brutix Navy Issue"),
    ("eni", "Exequror Navy Issue"),
    // Any of the four empires' shuttles.
    ("shuttle", "Caldari Shuttle"),
];

impl Types {
    pub(super) fn load() -> Result<Self, String> {
        let file: File =
            serde_json::from_str(JSON).map_err(|e| format!("type data doesn't parse: {e}"))?;
        let types: HashMap<u32, Type> = file
            .types
            .into_iter()
            .map(|Row(id, name, group, volume, packaged, mass)| {
                let t = Type {
                    id,
                    name,
                    group,
                    volume,
                    packaged: packaged.unwrap_or(volume),
                    mass,
                };
                (id, t)
            })
            .collect();
        let groups: HashMap<u32, Group> = file.groups.into_iter().map(|g| (g.id, g)).collect();
        let mut ships: HashMap<String, u32> = HashMap::new();
        for t in types.values().filter(|t| groups[&t.group].category == SHIP) {
            let id = ships.entry(t.name.to_lowercase()).or_insert(t.id);
            *id = t.id.min(*id);
        }
        let by_name = |name: &str| ships.get(&name.to_lowercase()).copied();
        let short: Vec<(String, u32)> = NICKNAMES
            .iter()
            .filter_map(|&(short, name)| Some((short.to_string(), by_name(name)?)))
            .collect();
        ships.extend(short);
        for (name, id) in file.ship_names {
            // Chinese names end in "class", which is left out in talk.
            if let Some(short) = name.strip_suffix('级') {
                ships.entry(short.to_string()).or_insert(id);
            }
            ships.entry(name.to_lowercase()).or_insert(id);
        }
        Ok(Types {
            names: types.values().map(|t| t.name.clone()).collect(),
            categories: file.categories.into_iter().collect(),
            unnamed: file.unnamed.into_iter().collect(),
            npcs: file.npcs,
            mining_holds: (file.mining_holds.into_iter())
                .map(|(ship, least, most)| (ship, (least, most)))
                .collect(),
            groups,
            types,
            ships,
        })
    }

    pub fn get(&self, id: u32) -> Option<&Type> {
        self.types.get(&id)
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Type> {
        self.types.values()
    }

    /// The classes there are ships of, such as Interdictor, by name.
    pub fn ship_classes(&self) -> Vec<&str> {
        let ships = self.types.values().map(|t| &self.groups[&t.group]);
        let ships = ships.filter(|g| g.category == SHIP);
        let classes: BTreeSet<&str> = ships.map(|g| g.name.as_str()).collect();
        classes.into_iter().collect()
    }

    /// A ship of a class.
    #[cfg(test)]
    pub fn any_ship_of(&self, class: &str) -> Option<u32> {
        let of_it = |t: &&Type| self.groups[&t.group].name == class;
        self.types.values().find(of_it).map(|t| t.id)
    }

    /// The group of a type, such as Frigate, also of one `get` has no
    /// name for.
    pub fn group_of(&self, id: u32) -> Option<&Group> {
        let group = self.types.get(&id).map(|t| t.group);
        self.groups
            .get(&group.or_else(|| self.unnamed.get(&id).copied())?)
    }

    fn kinds(&self) -> BTreeMap<&str, BTreeSet<&str>> {
        let mut kinds = BTreeMap::<_, BTreeSet<_>>::new();
        for group in self.types.values().map(|t| &self.groups[&t.group]) {
            if let Some(category) = self.category_name(group.category) {
                kinds.entry(category).or_default().insert(&*group.name);
            }
        }
        kinds
    }

    /// What a group is called.
    pub fn group_called(&self, id: u32) -> Option<&str> {
        self.groups.get(&id).map(|g| g.name.as_str())
    }

    pub fn category_name(&self, id: u32) -> Option<&str> {
        self.categories.get(&id).map(String::as_str)
    }

    pub fn is_ship(&self, id: u32) -> bool {
        let category = self.group_of(id).map(|g| g.category);
        category.and_then(|c| self.category_name(c)) == Some("Ship")
    }

    /// The ships whose name, as EVE writes it in English, begins with this.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn ships_from(&self, start: &str) -> Vec<&Type> {
        let ships = self.types.values().filter(|t| self.is_ship(t.id));
        ships.filter(|t| t.name.starts_with(start)).collect()
    }

    /// Whether an NPC is called exactly that, in English.
    pub fn is_npc(&self, name: &str) -> bool {
        self.npcs.contains(name)
    }

    /// Whether what has such a type on the overview, or one that starts like
    /// this, is an NPC for sure.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn is_npcs_only(&self, start: &str) -> bool {
        let category = |t: &Type| self.categories[&self.groups[&t.group].category].as_str();
        let mut alike = (self.types.values()).filter(|t| t.name.starts_with(start));
        start.len() >= 3
            && self.npcs.iter().any(|name| name.starts_with(start))
            && !alike.any(|t| NOT_NPCS.contains(&category(t)))
    }

    /// How many m³ a ship's mining hold takes: without skills, and with all of
    /// them.
    pub fn mining_hold(&self, ship: u32) -> Option<(f64, f64)> {
        self.mining_holds.get(&ship).copied()
    }

    /// The item that's called exactly that. Looks through all of them.
    pub fn called(&self, name: &str) -> Option<&Type> {
        let all = self.types.values().filter(|t| t.name == name);
        all.min_by_key(|t| t.id)
    }

    /// Whether an item is called exactly that.
    pub fn is_type_name(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// The ship a player means: its name in any case and language, a
    /// short name, or "navy drake", "drake navy", "fleet hurricane".
    pub fn ship(&self, name: &str) -> Option<&Type> {
        let name = name.to_lowercase();
        let full = |n: &str| self.ships.get(n).and_then(|id| self.types.get(id));
        let variant = |base: &str, kinds: [&str; 3]| {
            let base = full(base).map_or_else(|| base.to_string(), |t| t.name.to_lowercase());
            kinds
                .iter()
                .find_map(|k| full(&k.replace("{}", &base)))
                .filter(|t| t.name.to_lowercase() != base)
        };
        let navy = match (name.strip_prefix("navy "), name.strip_suffix(" navy")) {
            (Some(base), None) | (None, Some(base)) => Some(base),
            _ => None,
        };
        if let Some(base) = navy {
            let kinds = ["{} navy issue", "caldari navy {}", "imperial navy {}"];
            return variant(base.trim(), kinds)
                .or_else(|| variant(base.trim(), ["federation navy {}"; 3]));
        }
        if let Some(base) = name.strip_prefix("fleet ") {
            let kinds = ["{} fleet issue", "republic fleet {}", "republic fleet {}"];
            return variant(base.trim(), kinds);
        }
        full(&name)
    }
}

/// The names of all categories, each with those of its groups. Going
/// through all the types takes a moment, so it's done once.
pub fn kinds() -> &'static BTreeMap<&'static str, BTreeSet<&'static str>> {
    static KINDS: OnceLock<BTreeMap<&str, BTreeSet<&str>>> = OnceLock::new();
    KINDS.get_or_init(|| super::types().kinds())
}

#[cfg(test)]
mod tests {
    use crate::eve_data::{kinds, types};

    fn ship(name: &str) -> Option<&'static str> {
        types().ship(name).map(|t| t.name.as_str())
    }

    #[test]
    fn groups_under_their_category() {
        let kinds = kinds();
        assert!(kinds["Ship"].contains("Frigate") && kinds["Asteroid"].contains("Ice"));
        assert!(kinds.len() > 20 && !kinds["Ship"].contains("Ice"));
    }

    #[test]
    fn ships_by_the_start_of_their_name() {
        let named = |start| types().ships_from(start).len();
        assert_eq!(named("Maledic"), 1);
        assert!(named("Vexor") > 1 && named("Caldari Navy H") == 1);
        // Not an item, nor another case.
        assert_eq!(named("Tritanium") + named("sabre"), 0);
    }

    #[test]
    fn ships_by_what_players_call_them() {
        for (said, name) in [
            ("sabre", "Sabre"),
            ("KIKI", "Kikimora"),
            ("pod", "Capsule"),
            ("navy drake", "Drake Navy Issue"),
            ("cerb", "Cerberus"),
            ("exeq navy", "Exequror Navy Issue"),
            ("navy hookbill", "Caldari Navy Hookbill"),
            ("Navy Slicer", "Imperial Navy Slicer"),
            ("navy comet", "Federation Navy Comet"),
            ("fleet hurricane", "Hurricane Fleet Issue"),
            ("fleet firetail", "Republic Fleet Firetail"),
            ("剑齿虎级", "Sabre"),
            ("剑齿虎", "Sabre"),
            ("セイバー", "Sabre"),
        ] {
            assert_eq!(ship(said), Some(name), "{said}");
        }
        for not in ["jita", "navy", "navy sabre", "navy navy drake", "fleet", ""] {
            assert_eq!(ship(not), None, "{not}");
        }
        // Every nickname names a ship there is.
        for (short, name) in super::NICKNAMES {
            assert_eq!(ship(short), Some(*name));
        }
    }

    #[test]
    fn volumes() {
        let of = |id: u32| {
            let t = types().get(id).unwrap();
            (t.name.as_str(), t.volume, t.packaged)
        };
        assert_eq!(of(34), ("Tritanium", 0.01, 0.01));
        assert_eq!(of(587), ("Rifter", 27289., 2500.));
        assert_eq!(of(11489), ("Giant Secure Container", 3000., 300.));
        assert_eq!(of(691), ("Rifter Blueprint", 0.01, 0.01));
    }

    #[test]
    fn groups_and_categories() {
        let t = types();
        let sabre = t.ship("Sabre").unwrap();
        let group = t.group_of(sabre.id).unwrap();
        assert_eq!(group.name, "Interdictor");
        let classes = t.ship_classes();
        assert!(classes.contains(&"Interdictor") && !classes.contains(&"Wreck"));
        assert_eq!(t.category_name(group.category), Some("Ship"));
        assert!(sabre.mass > 1e6);
        assert!(t.is_type_name("Veldspar") && !t.is_type_name("veldspar"));
        // A wreck: not published, but known on a d-scan.
        assert_eq!(t.group_of(26468).unwrap().name, "Wreck");
        // An NPC station, neither.
        let station = t.group_of(1529).unwrap();
        assert_eq!(t.category_name(station.category), Some("Station"));
        assert!(t.get(1529).is_none() && !super::kinds().contains_key("Station"));
    }
}
