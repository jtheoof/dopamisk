//! The assets as a tree: places, what's in them, and what's in that, at any
//! depth. And what of it a search finds.

use super::filter::Sieve;
use super::load::{Item, Kept, Spot};
use crate::eve_data;
use crate::eve_login::Problem;
use crate::pilots::pictures::Picture;
use std::collections::{HashMap, HashSet};

/// Things in things in things: deeper than it ever gets in the game. What's
/// deeper isn't shown.
const DEEPEST: usize = 32;

/// A stack of things, or a ship or a container with what's in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Thing {
    /// EVE's ID: it stays the same from one list to the next.
    pub id: u64,
    /// Whose it is, an index in [`Tree::owners`].
    pub owner: usize,
    /// What the owner called it.
    pub given: Option<String>,
    pub name: String,
    /// Such as Frigate, in the category Ship. Empty if it isn't known.
    pub group: &'static str,
    pub category: &'static str,
    /// Where in what it's in, such as "High Slot 1".
    pub slot: String,
    pub quantity: u64,
    /// In m3, all of them, without what's in it: a container is as big full.
    pub volume: f64,
    /// In ISK, all of them, without what's in it. None if EVE has no price,
    /// as for a blueprint's copy.
    pub value: Option<f64>,
    /// The same of a single one.
    pub each: Option<f64>,
    /// The same of all of them, with what's in it.
    pub worth: Option<f64>,
    pub packaged: bool,
    pub blueprint: Option<Blueprint>,
    /// None if EVE has none of it.
    pub picture: Option<Picture>,
    pub is_ship: bool,
    /// Indices in [`Tree::things`].
    pub inside: Vec<usize>,
    /// What a search looks in, lowercase: a line each for what its owner
    /// called it, its name, its group and its category.
    words: String,
}

impl Thing {
    /// What its owner called it and its name, lowercase.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.words.split('\n').take(2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blueprint {
    Original,
    Copy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub spot: Spot,
    pub name: String,
    /// The index of the system it's in, if that's known.
    pub system: Option<usize>,
    /// A structure's type, if it's known.
    pub kind: Option<u32>,
    /// What's right in it: indices in [`Tree::things`].
    pub inside: Vec<usize>,
    words: String,
}

impl Place {
    #[cfg(test)]
    pub fn made_up(spot: Spot, name: &str, system: Option<usize>, inside: Vec<usize>) -> Place {
        Place {
            spot,
            name: name.into(),
            system,
            kind: None,
            inside,
            words: name.to_lowercase(),
        }
    }

    /// Tells it from the others, also the next time.
    pub fn id(&self) -> u64 {
        match self.spot {
            Spot::Station(id) | Spot::Structure(id) => id,
            Spot::System(id) => id.into(),
            Spot::AssetSafety => 0,
        }
    }

    /// Where to set a destination to. None if EVE couldn't know: one in
    /// asset safety, or a customs office.
    pub fn destination(&self) -> Option<u64> {
        match self.spot {
            Spot::Station(id) => Some(id),
            Spot::System(id) => Some(id.into()),
            Spot::Structure(id) => self.system.map(|_| id),
            Spot::AssetSafety => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tree {
    pub places: Vec<Place>,
    pub things: Vec<Thing>,
    /// The characters' names.
    pub owners: Vec<String>,
    /// Their IDs, in the same order.
    pub owner_ids: Vec<u64>,
}

/// How much there is of something.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sum {
    /// As EVE counts them: what's right in a place, not what's in that.
    pub items: usize,
    pub volume: f64,
    pub value: f64,
}

impl std::ops::AddAssign for Sum {
    fn add_assign(&mut self, other: Sum) {
        self.items += other.items;
        self.volume += other.volume;
        self.value += other.value;
    }
}

impl Tree {
    pub fn of(kept: &Kept) -> Tree {
        let mut tree = Tree::default();
        let mut places: HashMap<Spot, usize> = HashMap::new();
        for holding in &kept.holdings {
            let owner = tree.owners.len();
            tree.owners.push(holding.name.clone());
            tree.owner_ids.push(holding.id);
            let first = tree.things.len();
            let ids: HashSet<u64> = holding.items.iter().map(|i| i.id).collect();
            let index: HashMap<u64, usize> = (holding.items.iter().enumerate())
                .map(|(i, item)| (item.id, first + i))
                .collect();
            for item in &holding.items {
                let given = holding.given.get(&item.id).cloned();
                tree.things.push(thing(item, owner, given, kept));
            }
            for (i, item) in holding.items.iter().enumerate() {
                match Spot::of(item, &ids) {
                    Some(spot) => {
                        let place = *places.entry(spot).or_insert_with(|| {
                            tree.places.push(place(spot, kept));
                            tree.places.len() - 1
                        });
                        tree.places[place].inside.push(first + i);
                    }
                    None if item.at != item.id => {
                        tree.things[index[&item.at]].inside.push(first + i)
                    }
                    None => {}
                }
            }
        }
        tree.guess_customs_offices(kept);
        tree.sort();
        for i in 0..tree.places.len() {
            for thing in tree.places[i].inside.clone() {
                tree.weigh(thing, 0);
            }
        }
        tree
    }

    /// What a thing is worth with what's in it.
    fn weigh(&mut self, thing: usize, depth: usize) -> Option<f64> {
        let mut worth = self.things[thing].value;
        if depth < DEEPEST {
            for inside in self.things[thing].inside.clone() {
                if let Some(more) = self.weigh(inside, depth + 1) {
                    worth = Some(worth.unwrap_or(0.) + more);
                }
            }
        }
        self.things[thing].worth = worth;
        worth
    }

    /// A place without a name that has only planets' goods is most likely a
    /// customs office or a skyhook.
    fn guess_customs_offices(&mut self, kept: &Kept) {
        let data = eve_data::types();
        let kinds: HashMap<u64, u32> = (kept.holdings.iter())
            .flat_map(|h| h.items.iter().map(|i| (i.id, i.kind)))
            .collect();
        for place in &mut self.places {
            let Spot::Structure(_) = place.spot else {
                continue;
            };
            // Planetary Resources and Commodities.
            let planets = |i: &usize| {
                let group = data.group_of(kinds[&self.things[*i].id]);
                group.is_some_and(|g| [42, 43].contains(&g.category))
            };
            if place.system.is_none() && place.inside.iter().all(planets) {
                place.name = "Customs Office or Skyhook".into();
                place.words = place.name.to_lowercase();
            }
        }
    }

    /// In each ship, container and place: what has something in it first,
    /// then by where it is and its name.
    fn sort(&mut self) {
        let keys: Vec<(bool, String, String)> = (self.things.iter())
            .map(|t| {
                let name = t.given.as_ref().unwrap_or(&t.name);
                (t.inside.is_empty(), t.slot.clone(), name.to_lowercase())
            })
            .collect();
        let by = |a: &usize, b: &usize| keys[*a].cmp(&keys[*b]);
        for thing in &mut self.things {
            thing.inside.sort_by(by);
        }
        for place in &mut self.places {
            place.inside.sort_by(by);
        }
    }

    /// What's found of `term`, in what `owner` has, or everyone, of what
    /// `sieve` lets through.
    pub fn find(&self, term: &str, owner: Option<usize>, sieve: &Sieve) -> Found {
        let terms: Vec<String> = term.split_whitespace().map(str::to_lowercase).collect();
        let mut found = Found {
            searched: !terms.is_empty() || !sieve.is_open(),
            shown: vec![false; self.things.len()],
            opened: vec![false; self.things.len()],
            around: vec![false; self.things.len()],
            volume: vec![0.; self.things.len()],
            worth: vec![None; self.things.len()],
            ..Found::default()
        };
        for (i, place) in self.places.iter().enumerate() {
            if !sieve.has(place) {
                found.left_out += place.inside.len();
                continue;
            }
            let mut sum = Sum::default();
            for &thing in &place.inside {
                let others = owner.is_some_and(|o| self.things[thing].owner != o);
                let look = Look {
                    around: &place.words,
                    terms: &terms,
                    through: false,
                    depth: 0,
                };
                if others || !self.look(thing, place, sieve, look, &mut found) {
                    found.left_out += 1;
                    continue;
                }
                sum += Sum {
                    items: 1,
                    volume: found.volume[thing],
                    value: found.worth[thing].unwrap_or(0.),
                };
            }
            if sum.items > 0 {
                found.places.push((i, sum));
                found.all += sum;
            }
        }
        found
    }

    /// Mark a thing as found if it has all of the terms, in its own words or
    /// those around it, and the filters let it or something around it
    /// through, and then with all in it; or if something in it is found.
    fn look(
        &self,
        thing: usize,
        place: &Place,
        sieve: &Sieve,
        look: Look,
        found: &mut Found,
    ) -> bool {
        if look.depth > DEEPEST {
            return false;
        }
        let t = &self.things[thing];
        let left: Vec<String> = (look.terms.iter())
            .filter(|term| !look.around.contains(*term) && !t.words.contains(*term))
            .cloned()
            .collect();
        let through = look.through || sieve.lets_through(t, place, self);
        let matches = left.is_empty() && through;
        // What's only there for what's in it doesn't count itself.
        let (mut volume, mut worth) = match matches {
            true => (t.volume, t.value),
            false => (0., None),
        };
        let mut inside_is = false;
        for &inside in &t.inside {
            // What's said of the box counts for what's in it.
            let look = Look {
                around: "",
                terms: &left,
                through,
                depth: look.depth + 1,
            };
            if self.look(inside, place, sieve, look, found) {
                inside_is = true;
                if !matches {
                    volume += found.volume[inside];
                }
                if let Some(more) = found.worth[inside] {
                    worth = Some(worth.unwrap_or(0.) + more);
                }
            }
        }
        let is = matches || inside_is;
        found.shown[thing] = is;
        found.opened[thing] = !matches && inside_is;
        found.around[thing] = !matches && inside_is;
        found.volume[thing] = volume;
        found.worth[thing] = worth;
        is
    }
}

/// What's left to find on the way into a thing.
#[derive(Clone, Copy)]
struct Look<'a> {
    around: &'a str,
    terms: &'a [String],
    /// The filters let something it's in through.
    through: bool,
    depth: usize,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// Whether anything was searched for, or a filter is on.
    pub searched: bool,
    /// Indices in [`Tree::places`], and how much was found there.
    pub places: Vec<(usize, Sum)>,
    /// For each of [`Tree::things`].
    pub shown: Vec<bool>,
    /// Those with something in them that the search is about.
    pub opened: Vec<bool>,
    /// Those that are only there for what's in them.
    pub around: Vec<bool>,
    /// How big each is, without what's in it, or if it's only there for that,
    /// what was found in it.
    pub volume: Vec<f64>,
    /// What each is worth, with what's in it, or if it's only there for that,
    /// what was found in it. None if EVE has no price for any of it.
    pub worth: Vec<Option<f64>>,
    pub all: Sum,
    /// How many items, counted as in `all`, aren't shown: not what's looked
    /// for, or someone else's.
    pub left_out: usize,
}

fn place(spot: Spot, kept: &Kept) -> Place {
    let universe = eve_data::universe();
    let (name, system) = match spot {
        Spot::Station(id) => {
            let name = kept.names.stations.get(&id).cloned();
            (
                name.unwrap_or_else(|| "Unknown Station".into()),
                universe.of_station(id),
            )
        }
        Spot::System(id) => {
            let system = universe.with_id(id);
            let name = system.map(|i| universe.systems[i].name.clone());
            (name.unwrap_or_else(|| "Unknown System".into()), system)
        }
        Spot::AssetSafety => ("Asset Safety".into(), None),
        Spot::Structure(id) => match kept.names.structures.get(&id) {
            Some(s) => (s.name.clone(), universe.with_id(s.system)),
            None => ("Unknown Structure".into(), None),
        },
    };
    let kind = match spot {
        Spot::Structure(id) => kept.names.structures.get(&id).and_then(|s| s.kind),
        _ => None,
    };
    let mut words = name.to_lowercase();
    if let Some(system) = system.map(|i| &universe.systems[i]) {
        let region = universe.region(system.region).map(|r| r.name.as_str());
        for more in [system.name.as_str(), region.unwrap_or_default()] {
            words.push('\n');
            words.push_str(&more.to_lowercase());
        }
    }
    Place {
        spot,
        name,
        system,
        kind,
        inside: Vec::new(),
        words,
    }
}

fn thing(item: &Item, owner: usize, given: Option<String>, kept: &Kept) -> Thing {
    const BLUEPRINT: u32 = 9;
    const RELIC: u32 = 34;
    let data = eve_data::types();
    let kind = data.get(item.kind);
    let name = match (kind, kept.names.types.get(&item.kind)) {
        (Some(kind), _) => kind.name.clone(),
        (None, Some(name)) => name.clone(),
        (None, None) => format!("Unknown Item {}", item.kind),
    };
    let group = data.group_of(item.kind);
    let category = group.and_then(|g| data.category_name(g.category));
    let blueprint = group.filter(|g| g.category == BLUEPRINT).map(|_| {
        if item.copy {
            Blueprint::Copy
        } else {
            Blueprint::Original
        }
    });
    let picture = match (blueprint, group) {
        (Some(Blueprint::Copy), _) => Some(Picture::BlueprintCopy(item.kind)),
        (Some(Blueprint::Original), _) => Some(Picture::Blueprint(item.kind)),
        (_, Some(group)) if group.category == RELIC => Some(Picture::Relic(item.kind)),
        // EVE's server has none of these. Rift knows them by their name, too.
        (_, None) if name.contains("SKIN") => None,
        _ => Some(Picture::Item(item.kind)),
    };
    let group = group.map_or("", |g| g.name.as_str());
    let each = kind.map_or(0., |k| if item.single { k.volume } else { k.packaged });
    let price = kept
        .prices
        .each
        .get(&item.kind)
        .filter(|_| !item.copy)
        .copied();
    let words = [
        given.as_deref().unwrap_or_default(),
        &name,
        group,
        category.unwrap_or_default(),
    ];
    let words = words.join("\n").to_lowercase();
    Thing {
        id: item.id,
        owner,
        given,
        name,
        group,
        category: category.unwrap_or_default(),
        slot: slot(&item.flag),
        quantity: item.quantity,
        volume: each * item.quantity as f64,
        value: price.map(|p| p * item.quantity as f64),
        each: price,
        worth: None,
        packaged: !item.single,
        blueprint,
        picture,
        is_ship: data.is_ship(item.kind),
        inside: Vec::new(),
        words,
    }
}

/// Where in a ship or a station, in EVE's words. Empty for a hangar or a
/// container, as it's no news.
fn slot(flag: &str) -> String {
    let numbered = [
        ("HiSlot", "High Slot"),
        ("MedSlot", "Medium Slot"),
        ("LoSlot", "Low Slot"),
        ("RigSlot", "Rig Slot"),
        ("SubSystemSlot", "Subsystem"),
        ("ServiceSlot", "Service Slot"),
        ("FighterTube", "Fighter Tube"),
    ];
    for (start, says) in numbered {
        let number = flag.strip_prefix(start).and_then(|n| n.parse::<u32>().ok());
        if let Some(number) = number {
            return format!("{says} {}", number.saturating_add(1));
        }
    }
    let says = match flag {
        "AssetSafety" | "AutoFit" | "Hangar" | "HangarAll" | "Unlocked" => "",
        "BoosterBay" => "Booster Hold",
        "CapsuleerDeliveries" | "Deliveries" => "Deliveries",
        "CorpseBay" => "Corpse Hold",
        "MoonMaterialBay" => "Moon Materials Hold",
        "QuafeBay" => "Quafe Hold",
        "SubSystemBay" => "Subsystem Hold",
        "SpecializedFuelBay" => "Fuel Hold",
        "SpecializedMaterialBay" => "Material Hold",
        // "SpecializedOreHold", "DroneBay", "FleetHangar": as they are.
        other => return spaced(other.strip_prefix("Specialized").unwrap_or(other)),
    };
    says.into()
}

/// "Fleet Hangar" for "FleetHangar".
fn spaced(flag: &str) -> String {
    let mut says = String::new();
    for c in flag.chars() {
        if c.is_ascii_uppercase() && !says.is_empty() {
            says.push(' ');
        }
        says.push(c);
    }
    says
}

/// Whose lists couldn't be had, by why.
pub fn troubles(kept: &Kept) -> Vec<(Problem, Vec<String>)> {
    let mut all: Vec<(Problem, Vec<String>)> = Vec::new();
    for (name, problem) in &kept.troubles {
        match all.iter_mut().find(|(p, _)| p == problem) {
            Some((_, names)) => names.push(name.clone()),
            None => all.push((problem.clone(), vec![name.clone()])),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::super::load::tests::item;
    use super::super::load::{Holding, Names, Prices};
    use super::*;
    use std::sync::Arc;

    const JITA: u64 = 60003760;
    const FORT: u64 = 1_000_000_000_001;

    fn kept() -> Kept {
        let holding = |id: u64, name: &str, items: Vec<Item>| {
            Arc::new(Holding {
                id,
                name: name.into(),
                items,
                given: HashMap::from([(10, "Lucky".to_string())]),
                ..Holding::default()
            })
        };
        let copy = Item {
            copy: true,
            ..item(14, 691, 1, 13, "item", "Unlocked")
        };
        let ana = vec![
            // A Rifter with a module and ammunition in its hold.
            item(10, 587, 1, JITA, "station", "Hangar"),
            item(11, 2048, 1, 10, "item", "LoSlot0"),
            item(12, 34, 1000, 10, "item", "Cargo"),
            // A container with a blueprint's copy.
            item(13, 11489, 1, JITA, "station", "Hangar"),
            copy,
            item(15, 34, 5, FORT, "item", "Hangar"),
        ];
        let ben = vec![
            item(20, 587, 2, JITA, "station", "Hangar"),
            // Oxygen, somewhere without a name.
            item(21, 3683, 100, 77, "other", "Hangar"),
            item(22, 60, 1, 2004, "other", "AssetSafety"),
        ];
        let prices = r#"{"each":{"34":4.0,"587":500000.0,"691":1.0},"until":0}"#;
        let names = r#"{"structures":{"1000000000001":{"name":"Perimeter - Fort",
            "solar_system_id":30000144}},"stations":{"60003760":"Jita IV - Moon 4"},
            "types":{},"closed":{}}"#;
        Kept {
            holdings: vec![holding(1, "Ana", ana), holding(2, "Ben", ben)],
            names: Arc::new(serde_json::from_str::<Names>(names).unwrap()),
            prices: Arc::new(serde_json::from_str::<Prices>(prices).unwrap()),
            troubles: Vec::new(),
        }
    }

    fn named<'a>(tree: &'a Tree, name: &str) -> &'a Place {
        tree.places.iter().find(|p| p.name == name).unwrap()
    }

    #[test]
    fn things_are_in_what_they_are_in() {
        let tree = Tree::of(&kept());
        let jita = named(&tree, "Jita IV - Moon 4");
        let name = |i: &usize| tree.things[*i].name.as_str();
        let in_jita: Vec<&str> = jita.inside.iter().map(name).collect();
        assert_eq!(in_jita, ["Giant Secure Container", "Rifter", "Rifter"]);
        let rifter = &tree.things[jita.inside[1]];
        assert_eq!(rifter.given.as_deref(), Some("Lucky"));
        let inside = rifter.inside.iter().map(|i| {
            let t = &tree.things[*i];
            (t.name.as_str(), t.slot.as_str(), t.quantity)
        });
        let inside: Vec<_> = inside.collect();
        assert_eq!(
            inside,
            [
                ("Tritanium", "Cargo", 1000),
                ("Damage Control II", "Low Slot 1", 1)
            ]
        );
        // Assembled, and two packaged ones.
        assert_eq!(rifter.volume, 27289.);
        assert_eq!(tree.things[jita.inside[2]].volume, 5000.);
        let worth = tree.find("", None, &Sieve::default()).worth;
        assert_eq!(worth[jita.inside[1]], Some(504_000.));
        assert_eq!(worth[jita.inside[0]], None);
        // A copy has no price.
        let copy = &tree.things[tree.things[jita.inside[0]].inside[0]];
        assert_eq!((copy.blueprint, copy.value), (Some(Blueprint::Copy), None));
    }

    #[test]
    fn places_by_what_is_known_of_them() {
        let tree = Tree::of(&kept());
        let universe = eve_data::universe();
        let fort = named(&tree, "Perimeter - Fort");
        assert_eq!(fort.system, universe.find("Perimeter"));
        assert_eq!(fort.destination(), Some(FORT));
        assert_eq!(named(&tree, "Asset Safety").destination(), None);
        let office = named(&tree, "Customs Office or Skyhook");
        assert_eq!((office.system, office.destination()), (None, None));
        let jita = named(&tree, "Jita IV - Moon 4");
        assert_eq!(jita.system, universe.find("Jita"));
    }

    #[test]
    fn finds_by_name_group_and_place_with_what_it_is_in() {
        let tree = Tree::of(&kept());
        let found = |term: &str| {
            let found = tree.find(term, None, &Sieve::default());
            let places = found.places.iter();
            let names = places.map(|(i, _)| tree.places[*i].name.clone());
            let shown = (tree.things.iter().zip(&found.shown)).filter(|(_, s)| **s);
            let ids: Vec<u64> = shown.map(|(t, _)| t.id).collect();
            (names.collect::<Vec<_>>(), ids)
        };
        // In a ship's hold, with the ship and not its modules.
        let (places, ids) = found("tritanium");
        assert_eq!(places.len(), 2);
        assert_eq!(ids, [10, 12, 15]);
        // What's found has all that's in it.
        assert_eq!(found("lucky").1, [10, 11, 12]);
        // The blueprint is one of a frigate, by its group.
        assert_eq!(found("frigate").1, [10, 11, 12, 13, 14, 20]);
        assert_eq!(found("blueprint").1, [13, 14]);
        // By system, and by region; words from both sides.
        assert_eq!(found("perimeter").1, [15]);
        assert_eq!(found("the forge").0.len(), 2);
        assert_eq!(found("jita tritanium").1, [10, 12]);
        assert_eq!(found("rifter tritanium").1, [10, 12]);
        assert!(found("nothing so called").0.is_empty());
        let all = tree.find("", None, &Sieve::default());
        assert!(!all.searched && all.shown.iter().all(|s| *s));
        assert_eq!((all.places.len(), all.all.items, all.left_out), (4, 6, 0));
    }

    #[test]
    fn counts_what_is_left_out_and_whose_it_is() {
        let tree = Tree::of(&kept());
        let found = tree.find("tritanium", None, &Sieve::default());
        assert_eq!((found.all.items, found.left_out), (2, 4));
        // Only the ship is open: what's looked for is in it.
        let opened: Vec<u64> = (tree.things.iter().zip(&found.opened))
            .filter_map(|(t, opened)| opened.then_some(t.id))
            .collect();
        assert_eq!(opened, [10]);
        // The ore alone, not the ship it's in, nor the ship's volume.
        assert_eq!(found.all.value, 4000. + 20.);
        assert_eq!(found.all.volume, 10. + 0.05);
        let around = |id| tree.things.iter().position(|t| t.id == id).unwrap();
        assert!(found.around[around(10)] && !found.around[around(12)]);
        assert_eq!(found.worth[around(10)], Some(4000.));
        // A ship that's looked for counts, with all that's in it.
        let jita = eve_data::universe().find("Jita");
        let there = tree.find("", None, &Sieve::default().within(jita));
        assert!(!there.places.is_empty() && !there.searched);
        let all = there.places.iter();
        assert!(all.clone().all(|(i, _)| tree.places[*i].system == jita));
        assert!(there.left_out > 0);
        let ship = tree.find("lucky", None, &Sieve::default());
        assert_eq!((ship.all.value, ship.all.volume), (504_000., 27289.));
        assert!(!ship.around[around(10)]);
        let ben = tree.find("", Some(1), &Sieve::default());
        assert_eq!((ben.all.items, ben.left_out), (3, 3));
        assert_eq!(ben.places.len(), 3);
    }

    #[test]
    fn a_broken_answer_is_not_followed_for_ever() {
        let mut items = vec![item(100_001, 587, 1, JITA, "station", "Hangar")];
        items.extend((100_002..150_000).map(|id| item(id, 34, 1, id - 1, "item", "Cargo")));
        // Two that are in each other are nowhere.
        items.push(item(200_000, 34, 1, 200_001, "item", "Cargo"));
        items.push(item(200_001, 34, 1, 200_000, "item", "Cargo"));
        let holding = Holding {
            items,
            ..Holding::default()
        };
        let kept = Kept {
            holdings: vec![Arc::new(holding)],
            ..Kept::default()
        };
        let found = Tree::of(&kept).find("", None, &Sieve::default());
        let shown = found.shown.iter().filter(|s| **s).count();
        assert_eq!((found.all.items, shown), (1, DEEPEST + 1));
    }

    #[test]
    fn slots_in_words() {
        for (flag, says) in [
            ("HiSlot0", "High Slot 1"),
            ("SubSystemSlot3", "Subsystem 4"),
            ("Hangar", ""),
            ("Unlocked", ""),
            ("DroneBay", "Drone Bay"),
            ("SpecializedOreHold", "Ore Hold"),
            ("SpecializedFuelBay", "Fuel Hold"),
            ("FrigateEscapeBay", "Frigate Escape Bay"),
        ] {
            assert_eq!(slot(flag), says);
        }
    }
}
