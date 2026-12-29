//! The projects of the corporations the player's characters are in, as EVE
//! tells each of them: what they're after, how far they are, what they pay
//! and what each character gave.
//!
//! What a corporation is after is nobody else's business. So all of it stays
//! in memory: none of it goes on disk, in a log or to anyone but EVE. What
//! holds it has no `Debug`, for it not to end up in a message by accident,
//! and what goes wrong is told as a [`Step`] and a [`Problem`].

pub mod load;
#[cfg(test)]
mod tests;
pub mod words;

use crate::eve_login::Problem;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum State {
    Active,
    Closed,
    Completed,
    Expired,
    Deleted,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub struct Progress {
    pub current: i64,
    pub desired: i64,
}

/// In ISK.
#[derive(Clone, Copy, PartialEq, Deserialize)]
pub struct Reward {
    pub initial: f64,
    pub remaining: f64,
}

/// A project as the list of them has it.
#[derive(Clone, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub state: State,
    /// Changes with each contribution, too.
    pub last_modified: String,
    pub progress: Progress,
    pub reward: Option<Reward>,
}

/// What one contribution counts for and pays.
#[derive(Clone, Default, PartialEq, Deserialize)]
pub struct Terms {
    /// At most so much from each character.
    pub participation_limit: Option<i64>,
    pub reward_per_contribution: Option<f64>,
    pub submission_multiplier: Option<f64>,
}

#[derive(Clone, Deserialize)]
pub struct About {
    pub career: String,
    pub description: String,
    pub created: String,
    pub expires: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub enum Place {
    #[serde(rename = "solar_system_id")]
    System(u32),
    #[serde(rename = "constellation_id")]
    Constellation(u32),
    #[serde(rename = "region_id")]
    Region(u32),
    #[serde(rename = "station_id")]
    Station(u64),
    #[serde(rename = "structure_id")]
    Structure(u64),
    /// Of a kind that's newer than this.
    #[serde(untagged)]
    Other(serde::de::IgnoredAny),
}

/// A type of item or ship, or a group of them.
#[derive(Clone, Copy, PartialEq, Deserialize)]
pub enum Thing {
    #[serde(rename = "type_id")]
    Type(u32),
    #[serde(rename = "group_id")]
    Group(u32),
    #[serde(untagged)]
    Other(serde::de::IgnoredAny),
}

/// What there is to do, but for its kind.
#[derive(Clone, Default, Deserialize)]
pub struct Task {
    #[serde(default)]
    locations: Vec<Place>,
    #[serde(default)]
    docking_locations: Vec<Place>,
    /// To deliver, to make or to mine.
    #[serde(default, alias = "materials")]
    pub items: Vec<Thing>,
    #[serde(default)]
    pub ships: Vec<Thing>,
    /// Characters, corporations, alliances and factions.
    #[serde(default, deserialize_with = "ids")]
    pub identities: Vec<u64>,
    #[serde(default, deserialize_with = "ids")]
    pub factions: Vec<u64>,
    /// Whose loyalty points.
    #[serde(default, deserialize_with = "ids")]
    pub corporations: Vec<u64>,
    /// "Any", "Corporation" or "Character".
    pub owner: Option<String>,
    /// "Any", "Pvp" or "Pve".
    pub conflict_type: Option<String>,
    pub reimburse_implants: Option<bool>,
}

/// The IDs in a list such as `[{"alliance_id": 5}]`.
fn ids<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<u64>, D::Error> {
    let all: Vec<HashMap<String, serde_json::Value>> = Vec::deserialize(from)?;
    let ids = all.into_iter().flat_map(HashMap::into_values);
    Ok(ids.filter_map(|id| id.as_u64()).collect())
}

/// What only a project's own page has.
#[derive(Clone, Deserialize)]
pub struct Details {
    /// By its kind, such as "mine_material": there's one.
    pub configuration: HashMap<String, Task>,
    #[serde(default)]
    pub contribution: Terms,
    pub details: About,
}

impl Details {
    pub fn kind(&self) -> Option<&str> {
        self.configuration.keys().next().map(String::as_str)
    }

    pub fn task(&self) -> Option<&Task> {
        self.configuration.values().next()
    }

    /// Whose names it takes to say what's to be done.
    fn named(&self) -> impl Iterator<Item = u64> + '_ {
        let tasks = self.configuration.values();
        let who = tasks.flat_map(|t| {
            t.identities
                .iter()
                .chain(&t.factions)
                .chain(&t.corporations)
        });
        let where_to = self.places().filter_map(|place| match place {
            Place::Constellation(id) => Some(u64::from(id)),
            _ => None,
        });
        who.copied().chain(where_to)
    }

    /// Where it's to be done. None: anywhere.
    pub fn places(&self) -> impl Iterator<Item = Place> + '_ {
        let tasks = self.configuration.values();
        tasks.flat_map(|t| t.locations.iter().chain(&t.docking_locations).copied())
    }
}

#[derive(Clone)]
pub struct Project {
    pub listed: Listed,
    /// None until EVE said.
    pub details: Option<Details>,
    /// What each of the player's characters gave, by ID.
    pub given: BTreeMap<u64, i64>,
}

/// What was asked when something went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// Which corporation a character is in.
    Corporation,
    List,
    Details,
    Contribution,
    /// The name of a structure.
    Structure,
    /// Those of corporations, constellations and whom a project is about.
    Names,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub step: Step,
    pub why: Problem,
}
