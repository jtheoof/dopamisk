//! What a mining site holds when it's full, for those that's known of, from
//! `assets/eve/contents.json`. It isn't in CCP's data: see
//! `docs/eve-data.md` for where it's from.

use super::sites::{key, Sites};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const JSON: &str = include_str!("../../assets/eve/contents.json");

/// The day of the last patch that changed the ores of many sites, the Catalyst
/// expansion. What was read of a site before it may not be so any more.
const PATCHED: &str = "2025-11-18";

/// From here on it's high security, as it's rounded.
const HIGH: f32 = 0.45;

/// These have other ice in other space. The wiki only knows them in high
/// security, and the last one not at all.
const BELTS: [&str; 4] = [
    "white glaze belt",
    "clear icicle belt",
    "glacial mass belt",
    "blue ice belt",
];

/// So many ores with exactly what a full site has of them are no accident.
pub const FULL: usize = 3;

/// Where it's from what a full site holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// Of `contents.json`.
    Table,
    /// The player scanned that much. There may be more in a full one.
    AtLeast,
    /// The player's scans say that it's all there is.
    Scanned,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Full {
    /// As it's called in the game.
    pub name: String,
    /// The hub upgrade that brings it.
    pub array: Option<String>,
    /// The day somebody last looked at what it holds: "2024-06-30".
    pub looked: String,
    /// Units of each ore, by type.
    pub ores: Vec<(u32, u64)>,
    pub known: Known,
}

#[derive(Deserialize)]
struct File {
    sites: Vec<Row>,
    /// The mineral an array is called after, and the ore it brings.
    arrays: Vec<(String, String)>,
}

/// Its name, its upgrade, the day, and the units of each ore.
type Row = (String, Option<String>, String, Vec<(String, u64)>);

impl Full {
    /// The amounts are from before a patch that changed many.
    pub fn is_old(&self) -> bool {
        self.known == Known::Table && self.looked.as_str() < PATCHED
    }
}

#[derive(Debug)]
pub struct Contents {
    sites: Vec<Arc<Full>>,
    /// By the mineral.
    arrays: HashMap<u32, u32>,
}

impl Contents {
    pub(super) fn load(sites: &Sites) -> Result<Self, String> {
        let file: File = serde_json::from_str(JSON).map_err(|e| e.to_string())?;
        let full = file.sites.into_iter().map(|(name, array, looked, ores)| {
            let ores = ores.into_iter().map(|(ore, units)| {
                let id = sites.ore(&ore);
                Ok((id.ok_or(format!("{ore} isn't an ore"))?, units))
            });
            Ok(Arc::new(Full {
                known: Known::Table,
                name,
                array,
                looked,
                ores: ores.collect::<Result<_, String>>()?,
            }))
        });
        let arrays = file.arrays.iter().map(|(mineral, ore)| {
            let mineral = sites.ores(mineral).first().copied();
            let mineral = mineral.filter(|id| sites.is_mineral(*id));
            let ids = mineral.zip(sites.ore(ore));
            ids.ok_or(format!("{ore} isn't for a mineral"))
        });
        Ok(Contents {
            arrays: arrays.collect::<Result<_, String>>()?,
            sites: full.collect::<Result<_, String>>()?,
        })
    }

    /// Of the site, or the upgrade that brings it, of that name.
    pub fn of(&self, name: &str) -> Option<&Arc<Full>> {
        let name = key(name);
        let is = |is: &str| key(is) == name;
        (self.sites.iter()).find(|s| is(&s.name) || s.array.as_deref().is_some_and(is))
    }

    pub fn is_same_everywhere(name: &str) -> bool {
        !BELTS.contains(&key(name).as_str())
    }

    pub fn space(security: f32) -> &'static str {
        match security {
            s if s >= HIGH => "high security",
            // The game rounds the least there is up, and only there it has
            // one more kind of ice.
            s if s >= 0.15 => "low security",
            s if s > 0.0 => "0.1",
            _ => "null security",
        }
    }

    /// What the site called `name` in a system of that security is called in the
    /// game, where that's known: a website may have the name of the upgrade
    /// that brings it.
    pub fn in_game(&self, name: &str, security: f32) -> Option<&str> {
        let full = self.at(name, security).or_else(|| self.of(name));
        full.map(|full| full.name.as_str())
    }

    /// Whether that's what the upgrade is called that brings a site.
    pub fn is_array(&self, name: &str) -> bool {
        let named = key(name);
        let mut arrays = self.sites.iter().filter_map(|s| s.array.as_deref());
        arrays.any(|array| key(array) == named)
    }

    /// What's mined for a mineral at the site its array brings: "Mexallon
    /// Prospecting Array 3" is of Kylixium. Any other type is itself.
    pub fn mined_for(&self, id: u32) -> u32 {
        self.arrays.get(&id).copied().unwrap_or(id)
    }

    /// The same in a system of that security. In null security a belt of
    /// White Glaze is the Pristine one, also for who leaves that out. The
    /// belts of high security have more kinds of ice elsewhere, and it isn't
    /// known how much.
    pub fn at(&self, name: &str, security: f32) -> Option<&Arc<Full>> {
        let is_null = security <= 0.0;
        match key(name).as_str() {
            "white glaze" | "white glaze belt" if is_null => self.of("Pristine White Glaze Belt"),
            belt if security < HIGH && BELTS.contains(&belt) => None,
            _ => self.of(name),
        }
    }

    /// The only one that `ores`, scanned there, can be of. Some have to be
    /// as in a full one: a small site has the same ores as a large one.
    /// There may be more of others: the scan is right, and the table old.
    pub fn known_by(&self, ores: &BTreeMap<u32, u64>) -> Option<&Arc<Full>> {
        let is = |site: &&Arc<Full>| {
            let full = |ore: &u32| site.ores.iter().find(|(id, _)| id == ore).map(|(_, n)| *n);
            let same = ores.iter().filter(|(ore, n)| full(ore) == Some(**n));
            ores.keys().all(|ore| full(ore).is_some()) && same.count() >= FULL
        };
        let mut found = self.sites.iter().filter(is);
        found.next().filter(|_| found.next().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{contents, sites, types};

    #[test]
    fn all_are_sites_of_the_game() {
        assert_eq!(contents().sites.len(), 79);
        for site in &contents().sites {
            for name in [Some(&site.name), site.array.as_ref()]
                .into_iter()
                .flatten()
            {
                assert!(sites().find(name).is_some_and(|s| s.known), "{name}");
            }
        }
    }

    #[test]
    fn what_a_site_is_called_in_the_game() {
        let named = |name, security| contents().in_game(name, security);
        let large = Some("Large Kylixium Deposit");
        assert_eq!(named("mexallon prospecting array 3", -0.4), large);
        assert_eq!(named("Large Kylixium Deposit", -0.4), large);
        assert_eq!(named("white glaze belt", 0.4), Some("White Glaze Belt"));
        let small = Some("Small Hezorime Deposit");
        assert_eq!(named("Zydrine Prospecting Array 1", -0.4), small);
        assert_eq!(named("Mexallon Prospecting Array 1", -0.4), None, "unknown");
        for site in &contents().sites {
            assert!(!contents().is_array(&site.name));
            let Some(array) = &site.array else { continue };
            assert!(contents().is_array(array));
            assert_eq!(named(array, -0.4), Some(site.name.as_str()));
        }
    }

    /// Their volumes are said in other places as well.
    #[test]
    fn how_much_there_is() {
        let m3 = |name: &str| {
            let site = contents().of(name).unwrap();
            let m3 = (site.ores.iter()).map(|(id, n)| types().get(*id).unwrap().volume * *n as f64);
            (m3.sum::<f64>() / 1e4).round() / 100.
        };
        assert_eq!(m3("Kylixium Deposit"), 3.);
        assert_eq!(m3("mexallon prospecting array 3"), 13.);
        assert_eq!(m3("Hezorime Deposit"), 5.61);
        assert_eq!(m3("Enormous Mercoxit Deposit"), 0.96);
        assert_eq!(m3("Pyerite Prospecting Array 3"), 25.);
        assert_eq!(m3("Small Arkonor and Bistot Deposit"), 0.22);
        assert_eq!(m3("Small Hezorime Deposit"), 0.75);
    }

    #[test]
    fn an_old_look_is_told_from_a_new_one() {
        let old = |name| contents().of(name).unwrap().is_old();
        assert!(old("Small Arkonor and Bistot Deposit"));
        assert!(!old("Large Kylixium Deposit"));
        let day =
            |s: &std::sync::Arc<super::Full>| s.looked.len() == 10 && s.looked.starts_with("202");
        assert!(contents().sites.iter().all(day));
    }

    #[test]
    fn white_glaze_of_null_security_is_pristine() {
        let at = |name, security| contents().at(name, security).map(|s| s.name.as_str());
        let pristine = Some("Pristine White Glaze Belt");
        assert_eq!(at("White Glaze Belt", -0.4), pristine);
        assert_eq!(at("White Glaze", 0.0), pristine);
        assert_eq!(at("White Glaze Belt", 0.1), None);
        assert_eq!(at("White Glaze Belt", 0.5), Some("White Glaze Belt"));
        assert_eq!(at("Pristine White Glaze Belt", -0.4), pristine);
        assert_eq!(at("Blue Ice Belt", -0.4), None);
        let hezorime = Some("Hezorime Deposit");
        assert_eq!(at("Zydrine Prospecting Array 2", -0.4), hezorime);
    }

    #[test]
    fn an_array_brings_an_ore() {
        let ore = |name: &str| {
            let ores = sites().ores(name);
            let ore = types().get(contents().mined_for(ores[0])).unwrap();
            ore.name.as_str()
        };
        assert_eq!(ore("Pyerite Prospecting Array 3"), "Mordunium");
        assert_eq!(ore("Tritanium Prospecting Array 1"), "Veldspar");
        assert_eq!(ore("Griemeer Deposit"), "Griemeer");
        // The arrays agree with the sites they bring.
        for site in &contents().sites {
            let Some(array) = &site.array else { continue };
            let ore = contents().mined_for(sites().ores(array)[0]);
            assert_eq!(sites().ores(&site.name), [ore]);
        }
    }

    #[test]
    fn known_by_what_nobody_touched() {
        let large = contents().of("Large Kylixium Deposit").unwrap();
        let name = |ores: &_| contents().known_by(ores).map(|s| s.name.as_str());
        let mut ores: super::BTreeMap<u32, u64> = large.ores.iter().copied().collect();
        assert_eq!(name(&ores), Some("Large Kylixium Deposit"));
        ores.values_mut().skip(3).for_each(|n| *n /= 2);
        assert_eq!(name(&ores), Some("Large Kylixium Deposit"));
        ores.values_mut().for_each(|n| *n -= 1);
        assert_eq!(name(&ores), None);
        // More of some than the table has: the table is old.
        let mut ores: super::BTreeMap<u32, u64> = large.ores.iter().copied().collect();
        ores.values_mut().take(5).for_each(|n| *n *= 2);
        assert_eq!(name(&ores), Some("Large Kylixium Deposit"));
        // And each is known from all others, but for those with the same in them.
        let all = &contents().sites;
        for site in all.iter().filter(|site| site.ores.len() >= super::FULL) {
            let ores = site.ores.iter().copied().collect();
            let twin = all
                .iter()
                .any(|s| s.name != site.name && super::BTreeMap::from_iter(s.ores.clone()) == ores);
            assert_eq!(name(&ores), (!twin).then_some(site.name.as_str()));
        }
        assert_eq!(name(&Default::default()), None);
    }
}
