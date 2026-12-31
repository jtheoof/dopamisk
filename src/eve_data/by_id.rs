//! A system in a file: by its EVE ID, as its index may be another in the next
//! Dopamisk.

use super::universe;
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};

pub fn serialize<S: Serializer>(system: &usize, to: S) -> Result<S::Ok, S::Error> {
    let system = universe().systems.get(*system);
    let system = system.ok_or_else(|| S::Error::custom("no such system"))?;
    system.id.serialize(to)
}

pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<usize, D::Error> {
    let id = u32::deserialize(from)?;
    let system = universe().with_id(id);
    system.ok_or_else(|| D::Error::custom("no such system"))
}

/// The same, of one that may not be known.
pub mod maybe {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct One(#[serde(with = "super")] usize);

    pub fn serialize<S: Serializer>(system: &Option<usize>, to: S) -> Result<S::Ok, S::Error> {
        system.map(One).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<usize>, D::Error> {
        Ok(Option::<One>::deserialize(from)?.map(|one| one.0))
    }
}
