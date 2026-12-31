//! What the characters have, from ESI, and kept on disk to be shown at
//! once the next time: in the cache folder, for the user's eyes only.
//!
//! ESI has a new list every hour, and isn't asked before: not after a
//! restart either. One character it doesn't answer for leaves the others,
//! and their own last list, as they are.

use crate::clock::ago;
use crate::eve_api::{Api, Listed};
use crate::eve_data::{self, types::SHIP};
use crate::eve_login::{Known, Logins, Problem, Use};
use crate::intel::positions::now;
use crate::notifications::tidy;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// A structure's name is asked for again after that.
const RENAMED: i64 = 7 * DAY;
/// One a character may not see is asked about again after that: they may
/// have been let in.
const LET_IN: i64 = 30 * DAY;
/// IDs per request for the names given to things.
const IDS: usize = 1000;
/// Names are up to other players: this much of one, on one line.
const LONGEST_NAME: usize = 100;

/// A stack of things, or a single one, as ESI has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    #[serde(rename = "item_id")]
    pub id: u64,
    #[serde(rename = "type_id")]
    pub kind: u32,
    pub quantity: u64,
    /// Where it is: a station, a system, or another item. What's in none of
    /// them is in a structure.
    #[serde(rename = "location_id")]
    pub at: u64,
    #[serde(rename = "location_type")]
    pub at_kind: String,
    /// In which part of it, such as "HiSlot0".
    #[serde(rename = "location_flag")]
    pub flag: String,
    /// Assembled.
    #[serde(rename = "is_singleton")]
    pub single: bool,
    #[serde(default, rename = "is_blueprint_copy")]
    pub copy: bool,
}

/// All that a character has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub id: u64,
    pub name: String,
    pub items: Vec<Item>,
    /// The names they gave to ships and containers.
    pub given: HashMap<u64, String>,
    /// Since when it's been so, in Unix time.
    pub modified: i64,
    /// EVE has nothing newer before then.
    pub until: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    pub name: String,
    #[serde(rename = "solar_system_id")]
    pub system: u32,
    #[serde(default, rename = "type_id")]
    pub kind: Option<u32>,
    #[serde(default)]
    asked: i64,
}

/// The names of places, and of the few things that aren't in the game's
/// data here, such as skins.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Names {
    pub structures: BTreeMap<u64, Structure>,
    pub stations: BTreeMap<u64, String>,
    pub types: BTreeMap<u32, String>,
    /// Which character may not see which structure, and when they asked.
    closed: BTreeMap<u64, BTreeMap<u64, i64>>,
}

/// EVE's average prices.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Prices {
    pub each: HashMap<u32, f64>,
    until: i64,
}

impl Prices {
    /// When EVE may have others, in Unix time.
    pub fn until(&self) -> i64 {
        self.until
    }

    /// Whose they are, and how old: "over all regions, updated 41m ago".
    pub fn over(&self, now: i64) -> String {
        let all = "over all regions";
        match now - (self.until - HOUR) {
            // They never came.
            _ if self.until == 0 => all.into(),
            ..60 => format!("{all}, updated just now"),
            secs => format!("{all}, updated {} ago", ago(secs)),
        }
    }
}

/// EVE's average prices, asked for if `kept` and those on disk are too old:
/// the map and Assets share them. The old ones if EVE doesn't answer.
pub fn prices(eve: &impl Eve, disk: &Disk, kept: Arc<Prices>) -> Arc<Prices> {
    // One at a time: the next one finds them on disk.
    static ASKING: Mutex<()> = Mutex::new(());
    let _one = ASKING.lock().unwrap_or_else(PoisonError::into_inner);
    if now() < kept.until {
        return kept;
    }
    let kept = match disk.read::<Prices>("prices") {
        Some(newer) if newer.until > kept.until => Arc::new(newer),
        _ => kept,
    };
    if now() < kept.until {
        return kept;
    }
    let Some(prices) = eve.prices() else {
        return kept;
    };
    let each = prices.into_iter();
    let each = each.filter_map(|p| Some((p.type_id, p.average_price?)));
    let prices = Prices {
        each: each.collect(),
        until: now() + HOUR,
    };
    let _writing = changing();
    disk.write("prices", &prices);
    Arc::new(prices)
}

/// What to order places by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Distance,
    Name,
    Items,
    Value,
}

/// How the user likes the list. Here and not in the config: which places
/// matter to them is as private as what's in them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub sort: Sort,
    /// Whose to show, and who jumps are counted from, by name.
    pub owner: Option<String>,
    pub from: Option<String>,
    /// Places, by their ID.
    pub pinned: BTreeSet<u64>,
    pub hidden: BTreeSet<u64>,
}

/// What's known, cheap to copy.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    pub holdings: Vec<Arc<Holding>>,
    pub names: Arc<Names>,
    pub prices: Arc<Prices>,
    /// Those EVE gave no new list of, by name, and why.
    pub troubles: Vec<(String, Problem)>,
}

impl Kept {
    /// Take over the lists in `other` that are newer, and the names and
    /// prices if any is.
    fn take_newer(&mut self, other: Kept) {
        let mut newer = false;
        for theirs in other.holdings {
            match self.holdings.iter_mut().find(|h| h.id == theirs.id) {
                Some(mine) if mine.until >= theirs.until => continue,
                Some(mine) => *mine = theirs,
                None => self.holdings.push(theirs),
            }
            newer = true;
        }
        if newer {
            sort(&mut self.holdings);
            (self.names, self.prices) = (other.names, other.prices);
        }
    }
}

/// What's asked of EVE.
pub trait Eve: Sync {
    /// Whether they're still logged in: they may log out meanwhile.
    fn logged_in(&self, character: u64) -> bool;
    fn assets(&self, character: u64) -> Result<Listed<Item>, Problem>;
    fn given(&self, character: u64, items: &[u64]) -> Result<Vec<Given>, Problem>;
    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem>;
    /// Of stations and types.
    fn names(&self, ids: &[u64]) -> HashMap<u64, String>;
    fn prices(&self) -> Option<Vec<Price>>;
}

#[derive(Debug, Clone, Deserialize)]
pub struct Given {
    item_id: u64,
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Price {
    type_id: u32,
    average_price: Option<f64>,
}

/// The real one.
pub struct Esi;

impl Eve for Esi {
    fn logged_in(&self, character: u64) -> bool {
        Logins::shared().still_has(character)
    }

    fn assets(&self, character: u64) -> Result<Listed<Item>, Problem> {
        // Said without renewing a token that couldn't be used for it.
        if let Known::Read(logins) = Logins::shared().known() {
            let login = logins.iter().find(|l| l.id == character);
            if login.is_some_and(|l| !l.taken_back && !l.allows(Use::Assets)) {
                return Err(Problem::Lacks(Use::Assets));
            }
        }
        let path = format!("characters/{character}/assets");
        Logins::shared().list(character, Use::Assets, &path)
    }

    fn given(&self, character: u64, items: &[u64]) -> Result<Vec<Given>, Problem> {
        let path = format!("characters/{character}/assets/names");
        Logins::shared().post(character, Use::Assets, &path, &items.into())
    }

    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem> {
        Logins::shared().structure(character, id)
    }

    fn names(&self, ids: &[u64]) -> HashMap<u64, String> {
        Api::shared().names(ids)
    }

    fn prices(&self) -> Option<Vec<Price>> {
        Api::shared().get("markets/prices")
    }
}

/// The folder it's all kept in, if there's one.
pub struct Disk(Option<PathBuf>);

/// One at a time writes there, or deletes: what's deleted stays so.
pub fn changing() -> MutexGuard<'static, ()> {
    static CHANGING: Mutex<()> = Mutex::new(());
    CHANGING.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Disk {
    pub fn shared() -> Disk {
        Disk(dirs::cache_dir().map(|cache| cache.join("dopamisk").join("assets")))
    }

    #[cfg(test)]
    pub fn at(dir: PathBuf) -> Disk {
        Disk(Some(dir))
    }

    fn files(&self) -> Vec<PathBuf> {
        let files = self.0.iter().flat_map(std::fs::read_dir).flatten();
        files.flatten().map(|f| f.path()).collect()
    }

    fn holdings(&self) -> Vec<Arc<Holding>> {
        let files = self.files().into_iter();
        let mut all: Vec<Arc<Holding>> = files
            .filter(|path| character(path).is_some())
            .filter_map(|path| read(&path))
            .collect();
        sort(&mut all);
        all
    }

    fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        read(&self.0.as_ref()?.join(format!("{name}.json")))
    }

    /// What was known last.
    pub fn kept(&self) -> Kept {
        Kept {
            holdings: self.holdings(),
            names: self.read("names").unwrap_or_default(),
            prices: self.read("prices").unwrap_or_default(),
            troubles: Vec::new(),
        }
    }

    pub fn choices(&self) -> Choices {
        self.read("choices").unwrap_or_default()
    }

    pub fn keep_choices(&self, choices: &Choices) {
        let _one = changing();
        self.write("choices", choices);
    }

    /// Delete what's kept of all characters but these: what they have, and
    /// the places that only they have something in. With nobody left, what
    /// the user chose goes as well: it names places, too.
    pub fn keep_only(&self, characters: &[u64]) {
        let _one = changing();
        for path in self.files() {
            let name = path.file_name().and_then(|n| n.to_str());
            let mine = match character(&path) {
                Some(id) => characters.contains(&id),
                None => match name {
                    Some("names.json" | "choices.json") => !characters.is_empty(),
                    Some(name) if name.ends_with(".tmp") => being_written(name),
                    _ => true,
                },
            };
            if !mine {
                if let Err(e) = std::fs::remove_file(path) {
                    eprintln!("Couldn't delete a character's assets: {e}");
                }
            }
        }
        let mut choices = self.choices();
        let there = |name: &String| self.holdings().iter().any(|h| h.name == *name);
        if choices.owner.take_if(|owner| !there(owner)).is_some() {
            self.write("choices", &choices);
        }
        if let Some(names) = self.read::<Names>("names") {
            let mut left = names.clone();
            left.keep_only(&self.holdings());
            if left != names {
                self.write("names", &left);
            }
        }
    }

    /// Call it with [`changing`] held.
    fn write(&self, name: &str, what: &impl Serialize) {
        let Some(dir) = &self.0 else { return };
        if let Err(e) = write(dir, name, what) {
            eprintln!("Couldn't keep assets on disk: {e}");
        }
    }
}

/// Whose file it is.
pub fn character(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    name.strip_suffix(".json")?.parse().ok()
}

/// Whether another Dopamisk may be writing "names.123.tmp". This one isn't:
/// it would have [`changing`].
pub fn being_written(name: &str) -> bool {
    let by = name.strip_suffix(".tmp").and_then(|n| n.rsplit('.').next());
    let by = by.and_then(|pid| pid.parse::<u32>().ok());
    by.is_some_and(|pid| {
        pid != std::process::id() && Path::new("/proc").join(pid.to_string()).exists()
    })
}

fn sort(holdings: &mut [Arc<Holding>]) {
    holdings.sort_by_key(|h| h.name.to_lowercase());
}

/// None if it isn't there or can't be read: it's only a cache.
pub fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Only the user may read it, or see whose it is.
pub fn write(dir: &Path, name: &str, what: &impl Serialize) -> std::io::Result<()> {
    write_text(dir, name, &serde_json::to_vec(what)?)
}

/// The same, of what's JSON already.
pub fn write_text(dir: &Path, name: &str, written: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        file.mode(0o600);
    }
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    // One from a process that had the same ID.
    let _ = std::fs::remove_file(&tmp);
    let done = file
        .open(&tmp)
        .and_then(|mut f| f.write_all(written))
        .and_then(|()| std::fs::rename(&tmp, dir.join(format!("{name}.json"))));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Ask for what may be newer, for `characters` (ID and name), all of those
/// logged in. `tell` is given what's known each time there's more.
pub fn refresh(
    eve: &impl Eve,
    disk: &Disk,
    mut kept: Kept,
    characters: &[(u64, String)],
    tell: impl Fn(Kept),
) -> Kept {
    // One at a time: the Assets window and the map both do it. What the
    // other had asked since is on disk.
    static REFRESHING: Mutex<()> = Mutex::new(());
    let _one = REFRESHING.lock().unwrap_or_else(PoisonError::into_inner);
    let ids: Vec<u64> = characters.iter().map(|(id, _)| *id).collect();
    disk.keep_only(&ids);
    kept.holdings.retain(|h| ids.contains(&h.id));
    kept.take_newer(disk.kept());
    kept.troubles.clear();
    if !characters.is_empty() {
        kept.prices = prices(eve, disk, kept.prices);
    }
    for (id, name) in characters {
        let last = kept.holdings.iter().position(|h| h.id == *id);
        if last.is_some_and(|i| now() < kept.holdings[i].until) {
            continue;
        }
        let before = last.map(|i| kept.holdings[i].clone());
        match holding(eve, *id, name, before.as_deref()) {
            Ok(new) => {
                if let Some(i) = last {
                    kept.holdings.remove(i);
                }
                let _one = changing();
                if !eve.logged_in(*id) {
                    continue;
                }
                disk.write(&id.to_string(), &new);
                kept.holdings.push(Arc::new(new));
                sort(&mut kept.holdings);
            }
            Err(problem) => kept.troubles.push((name.clone(), problem)),
        }
        learn_names(eve, disk, &mut kept);
        tell(kept.clone());
    }
    // Those that couldn't be asked about the last time.
    learn_names(eve, disk, &mut kept);
    kept
}

fn holding(
    eve: &impl Eve,
    id: u64,
    name: &str,
    before: Option<&Holding>,
) -> Result<Holding, Problem> {
    let listed = eve.assets(id)?;
    let left = listed.until.saturating_duration_since(Instant::now());
    let modified = listed.modified.unwrap_or_else(now);
    let mut new = Holding {
        id,
        name: name.to_string(),
        items: listed.items,
        given: HashMap::new(),
        modified,
        until: now() + left.as_secs() as i64,
    };
    if let Some(before) = before.filter(|b| b.modified == modified) {
        new.given.clone_from(&before.given);
        return Ok(new);
    }
    let named = new.items.iter().filter(|i| can_have_a_name(i));
    let named: Vec<u64> = named.map(|i| i.id).collect();
    for ids in named.chunks(IDS) {
        match eve.given(id, ids) {
            Ok(given) => {
                // What ESI says for one without.
                let given = given.into_iter().filter(|g| g.name != "None");
                let given = given.map(|g| (g.item_id, tidy(&g.name, LONGEST_NAME)));
                new.given.extend(given.filter(|(_, name)| !name.is_empty()));
            }
            // The last names are better than none.
            Err(_) => {
                let before = before.map(|b| &b.given).into_iter().flatten();
                let these = before.filter(|(id, _)| ids.contains(id));
                new.given.extend(these.map(|(id, n)| (*id, n.clone())));
            }
        }
    }
    Ok(new)
}

/// Groups of containers, wrecks and the like, and categories of deployables
/// and structures, besides ships.
fn can_have_a_name(item: &Item) -> bool {
    const GROUPS: [u32; 6] = [12, 14, 186, 340, 448, 649];
    const CATEGORIES: [u32; 3] = [SHIP, 22, 65];
    let group = eve_data::types().group_of(item.kind);
    item.single && group.is_some_and(|g| GROUPS.contains(&g.id) || CATEGORIES.contains(&g.category))
}

/// Where an item is, when that's no other item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Spot {
    Station(u64),
    /// 0 for one EVE can't mean.
    System(u32),
    AssetSafety,
    /// A structure, or a customs office: ESI doesn't say which.
    Structure(u64),
}

impl Spot {
    /// None for an item that's in one of `items`.
    pub fn of(item: &Item, items: &HashSet<u64>) -> Option<Spot> {
        const ASSET_SAFETY: u64 = 2004;
        match item.at_kind.as_str() {
            _ if item.at == ASSET_SAFETY => Some(Spot::AssetSafety),
            "station" => Some(Spot::Station(item.at)),
            "solar_system" => Some(Spot::System(u32::try_from(item.at).unwrap_or(0))),
            _ if items.contains(&item.at) => None,
            _ => Some(Spot::Structure(item.at)),
        }
    }
}

/// Ask for the names that aren't known.
fn learn_names(eve: &impl Eve, disk: &Disk, kept: &mut Kept) {
    let mut names = (*kept.names).clone();
    let now = now();
    let data = eve_data::types();
    let mut plain: HashSet<u64> = HashSet::new();
    let mut structures: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for holding in &kept.holdings {
        let ids: HashSet<u64> = holding.items.iter().map(|i| i.id).collect();
        for item in &holding.items {
            if data.get(item.kind).is_none() && !names.types.contains_key(&item.kind) {
                plain.insert(item.kind.into());
            }
            match Spot::of(item, &ids) {
                Some(Spot::Station(id)) if !names.stations.contains_key(&id) => {
                    plain.insert(id);
                }
                Some(Spot::Structure(id)) => {
                    let of = structures.entry(id).or_default();
                    if of.last() != Some(&holding.id) {
                        of.push(holding.id);
                    }
                }
                _ => {}
            }
        }
    }
    if !plain.is_empty() {
        let plain: Vec<u64> = plain.into_iter().collect();
        for (id, name) in eve.names(&plain) {
            let name = tidy(&name, LONGEST_NAME);
            // Types have small IDs, and stations start at 60 million.
            match u32::try_from(id) {
                Ok(kind) if id < 60_000_000 => names.types.insert(kind, name),
                _ => names.stations.insert(id, name),
            };
        }
    }
    for (id, characters) in structures {
        let known = names.structures.get(&id);
        if known.is_some_and(|s| now - s.asked < RENAMED) {
            continue;
        }
        for character in characters {
            let closed = names.closed.entry(character).or_default();
            if closed.get(&id).is_some_and(|asked| now - asked < LET_IN) {
                continue;
            }
            match eve.structure(character, id) {
                Ok(found) => {
                    closed.remove(&id);
                    let found = Structure {
                        name: tidy(&found.name, LONGEST_NAME),
                        asked: now,
                        ..found
                    };
                    names.structures.insert(id, found);
                    break;
                }
                // Or it's gone.
                Err(Problem::Forbidden | Problem::Nothing) => {
                    closed.insert(id, now);
                }
                Err(_) => {}
            }
        }
    }
    names.keep_only(&kept.holdings);
    if names != *kept.names {
        kept.names = Arc::new(names);
        let _one = changing();
        // Where someone who logged out meanwhile has things isn't kept.
        if kept.holdings.iter().all(|h| eve.logged_in(h.id)) {
            disk.write("names", &*kept.names);
        }
    }
}

impl Names {
    /// Forget those that nothing of these is in, or is.
    fn keep_only(&mut self, holdings: &[Arc<Holding>]) {
        let mut places: HashSet<u64> = HashSet::new();
        let mut kinds: HashSet<u32> = HashSet::new();
        for holding in holdings {
            places.extend(holding.items.iter().map(|i| i.at));
            kinds.extend(holding.items.iter().map(|i| i.kind));
        }
        self.structures.retain(|id, _| places.contains(id));
        self.stations.retain(|id, _| places.contains(id));
        self.types.retain(|id, _| kinds.contains(id));
        self.closed.retain(|character, closed| {
            closed.retain(|id, _| places.contains(id));
            holdings.iter().any(|h| h.id == *character) && !closed.is_empty()
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    pub fn item(id: u64, kind: u32, quantity: u64, at: u64, at_kind: &str, flag: &str) -> Item {
        Item {
            id,
            kind,
            quantity,
            at,
            at_kind: at_kind.into(),
            flag: flag.into(),
            single: quantity == 1,
            copy: false,
        }
    }

    const RIFTER: u32 = 587;
    const JITA: u64 = 60003760;
    const FORT: u64 = 1_000_000_000_001;

    /// A made-up EVE, that counts what it's asked.
    #[derive(Default)]
    struct Fake {
        asked: Mutex<Vec<String>>,
        down: Option<u64>,
        /// Logs out while their assets are being asked for.
        leaves: Option<u64>,
        closed: bool,
        gone: bool,
        good_for: u64,
    }

    impl Fake {
        fn asked(&self, what: &str) -> usize {
            let asked = self.asked.lock().unwrap();
            asked.iter().filter(|a| a.starts_with(what)).count()
        }
        fn ask(&self, what: String) {
            self.asked.lock().unwrap().push(what);
        }
    }

    impl Eve for Fake {
        fn logged_in(&self, character: u64) -> bool {
            self.leaves != Some(character)
        }
        fn assets(&self, character: u64) -> Result<Listed<Item>, Problem> {
            self.ask(format!("assets {character}"));
            if self.down == Some(character) {
                return Err(Problem::NoAnswer);
            }
            Ok(Listed {
                items: vec![
                    item(character * 10, RIFTER, 1, JITA, "station", "Hangar"),
                    item(character * 10 + 1, 34, 500, FORT, "item", "Hangar"),
                    item(
                        character * 10 + 2,
                        4_000_000,
                        1,
                        character * 10,
                        "item",
                        "Cargo",
                    ),
                ],
                modified: Some(1_797_588_000),
                until: Instant::now() + Duration::from_secs(self.good_for),
            })
        }
        fn given(&self, character: u64, items: &[u64]) -> Result<Vec<Given>, Problem> {
            self.ask(format!("given {character} {items:?}"));
            let given = |(i, id): (usize, &u64)| Given {
                item_id: *id,
                name: if i == 0 { "Lucky" } else { "None" }.into(),
            };
            Ok(items.iter().enumerate().map(given).collect())
        }
        fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem> {
            self.ask(format!("structure {character} {id}"));
            if self.gone {
                return Err(Problem::Nothing);
            }
            // Only the second may see it.
            if self.closed || character != 2 {
                return Err(Problem::Forbidden);
            }
            let structure =
                r#"{"name":"Perimeter - Fort","solar_system_id":30000144,"owner_id":1}"#;
            Ok(serde_json::from_str(structure).unwrap())
        }
        fn names(&self, ids: &[u64]) -> HashMap<u64, String> {
            self.ask("names".into());
            ids.iter()
                .map(|id| (*id, format!("name of {id}")))
                .collect()
        }
        fn prices(&self) -> Option<Vec<Price>> {
            self.ask("prices".into());
            let price = |type_id, average_price| Price {
                type_id,
                average_price,
            };
            Some(vec![price(34, Some(4.)), price(RIFTER, None)])
        }
    }

    fn folder(name: &str) -> (Disk, PathBuf) {
        let name = format!("dopamisk-assets-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        (Disk::at(dir.clone()), dir)
    }

    fn two() -> Vec<(u64, String)> {
        vec![(1, "Ana".into()), (2, "Ben".into())]
    }

    #[test]
    fn asks_once_an_hour_and_keeps_it_for_the_next_run() {
        let (disk, dir) = folder("keeps");
        let eve = Fake {
            good_for: 3600,
            ..Fake::default()
        };
        let told = Mutex::new(0);
        let tell = |_| *told.lock().unwrap() += 1;
        let kept = refresh(&eve, &disk, disk.kept(), &two(), tell);
        assert_eq!(*told.lock().unwrap(), 2, "after each character");
        assert_eq!(kept.holdings.len(), 2);
        assert_eq!(kept.holdings[0].given[&10], "Lucky");
        assert_eq!(eve.asked("given 1 [10]"), 1, "only ships and containers");
        let fort = &kept.names.structures[&FORT];
        assert_eq!(
            (fort.name.as_str(), fort.system),
            ("Perimeter - Fort", 30000144)
        );
        assert_eq!(kept.names.stations[&JITA], "name of 60003760");
        assert_eq!(kept.names.types[&4_000_000], "name of 4000000");
        assert_eq!(kept.prices.each, HashMap::from([(34, 4.)]));
        #[cfg(unix)]
        for file in std::fs::read_dir(&dir).unwrap() {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = file.unwrap().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        // The next run.
        let asked = eve.asked("");
        let again = refresh(&eve, &disk, disk.kept(), &two(), |_| {});
        assert_eq!(eve.asked(""), asked, "nothing is asked");
        assert_eq!(again.holdings, kept.holdings);
        assert_eq!(again.names, kept.names);
        let choices = Choices {
            sort: Sort::Value,
            pinned: BTreeSet::from([JITA]),
            owner: Some("Ana".into()),
            ..Choices::default()
        };
        disk.keep_choices(&choices);
        // Ben logged out.
        let kept = refresh(&eve, &disk, again, &two()[..1], |_| {});
        assert_eq!(kept.holdings.len(), 1);
        assert_eq!(disk.kept().holdings.len(), 1);
        assert_eq!(disk.choices(), choices, "not a character's");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prices_are_asked_for_once_an_hour_by_whoever_needs_them() {
        let (disk, dir) = folder("prices");
        let eve = Fake::default();
        let first = prices(&eve, &disk, Arc::default());
        assert_eq!(first.each[&34], 4.);
        assert!(first.until() > now() + HOUR - 60);
        let over = |secs| first.over(first.until() - HOUR + secs);
        assert_eq!(over(5), "over all regions, updated just now");
        assert_eq!(over(2_500), "over all regions, updated 41m ago");
        assert_eq!(Prices::default().over(now()), "over all regions");
        // Kept, on disk for the next run, and for the assets.
        prices(&eve, &disk, first.clone());
        assert_eq!(prices(&eve, &disk, Arc::default()), first);
        refresh(&eve, &disk, Kept::default(), &two(), |_| {});
        assert_eq!(eve.asked("prices"), 1);
        // Too old.
        let old = Prices {
            until: 1,
            ..(*first).clone()
        };
        disk.write("prices", &old);
        prices(&eve, &disk, Arc::new(old));
        assert_eq!(eve.asked("prices"), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_is_left_of_someone_who_logged_out() {
        let (disk, dir) = folder("leaves");
        let names = |dir: &Path| {
            let files = std::fs::read_dir(dir).unwrap().flatten();
            let names = files.map(|f| f.file_name().into_string().unwrap());
            let mut names: Vec<String> = names.collect();
            names.sort();
            names
        };
        let mut eve = Fake {
            leaves: Some(2),
            ..Fake::default()
        };
        // While it's being asked what they have.
        let kept = refresh(&eve, &disk, Kept::default(), &two(), |_| {});
        assert_eq!(kept.holdings.len(), 1);
        assert_eq!(names(&dir), ["1.json", "names.json", "prices.json"]);
        eve.leaves = None;
        refresh(&eve, &disk, kept, &two(), |_| {});
        assert!(disk.kept().names.structures.contains_key(&FORT));
        // Only Ben had something there, and what a killed Dopamisk left.
        let mut ana = (*disk.kept().holdings[0]).clone();
        ana.items.retain(|i| i.at != FORT);
        disk.write("1", &ana);
        std::fs::write(dir.join("2.0.tmp"), "half of it").unwrap();
        disk.keep_choices(&Choices {
            sort: Sort::Value,
            owner: Some("Ben".into()),
            ..Choices::default()
        });
        disk.keep_only(&[1]);
        let left = disk.choices();
        assert_eq!((left.sort, left.owner), (Sort::Value, None));
        let left = ["1.json", "choices.json", "names.json", "prices.json"];
        assert_eq!(names(&dir), left);
        let known = disk.kept().names;
        assert!(known.structures.is_empty() && known.stations.contains_key(&JITA));
        disk.keep_only(&[]);
        assert_eq!(names(&dir), ["prices.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_without_an_answer_keeps_the_last_list() {
        let (disk, dir) = folder("trouble");
        let mut eve = Fake::default();
        let kept = refresh(&eve, &disk, Kept::default(), &two(), |_| {});
        eve.down = Some(1);
        let kept = refresh(&eve, &disk, kept, &two(), |_| {});
        assert_eq!(kept.holdings.len(), 2);
        assert_eq!(kept.troubles, [("Ana".to_string(), Problem::NoAnswer)]);
        // The same list as before: the names in it are known.
        assert_eq!(eve.asked("given 2"), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_structure_that_is_closed_or_gone_is_not_asked_about_again() {
        for gone in [false, true] {
            let (disk, dir) = folder("closed");
            let eve = Fake {
                closed: !gone,
                gone,
                ..Fake::default()
            };
            let kept = refresh(&eve, &disk, Kept::default(), &two(), |_| {});
            assert!(kept.names.structures.is_empty());
            refresh(&eve, &disk, disk.kept(), &two(), |_| {});
            assert_eq!(eve.asked("structure"), 2, "once for each");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
