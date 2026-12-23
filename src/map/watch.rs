//! The systems somebody watches, as the map shows them: an eye each.

use crate::intel::watched::{Sight, Sights};
use crate::map::intel::Layer;
use crate::standings::Standings;
use std::collections::HashMap;

/// What an eye says. They differ in shape: colour alone doesn't tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eye {
    /// No hostile is in Local now.
    Empty,
    /// Hostiles are, now.
    Hostiles,
    /// Not read for a while: who's there isn't known.
    Unknown,
}

/// By the systems' index in the universe.
pub type Eyes = HashMap<usize, Eye>;

/// `who`: friends are no hostiles, whoever sends them. `intel`: with who was
/// read there, and reported since.
pub fn eyes(sights: &Sights, who: &Standings, intel: &Layer) -> Eyes {
    let eye = |system: &usize, sight: &Sight| {
        if sight.dark {
            return Eye::Unknown;
        }
        if who.crowd(sight.read.found.iter()).hostiles > 0 {
            return Eye::Hostiles;
        }
        // Nobody was there, but somebody came: until it's read again.
        match intel.get(system).is_some_and(|i| i.crowd.hostiles > 0) {
            true => Eye::Unknown,
            false => Eye::Empty,
        }
    };
    sights
        .iter()
        .map(|(&s, sight)| (s, eye(&s, sight)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::state::Found;
    use crate::intel::state::{with_sights, Dated, Known};
    use crate::intel::watched::Read;
    use crate::map::intel::layer;

    #[test]
    fn unknown_is_never_empty() {
        let sight = |dark, found: Vec<Found>| Sight {
            source: "a".into(),
            name: "a".into(),
            read: Read { read: 100, found },
            dark,
        };
        let sights: Sights = [
            (1, sight(false, vec![])),
            (2, sight(false, vec![Found::Others(2)])),
            (3, sight(true, vec![])),
            (4, sight(true, vec![Found::Others(2)])),
        ]
        .into();
        let who = Standings::default();
        // Somebody was reported in the empty one, before it was read and
        // after.
        let mut known = Known::new();
        let mut see = |time| {
            known.insert(1, vec![Dated::new(time, Found::Others(1))]);
            let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
            let intel = layer(&with_sights(&known, &sights), data, types, &who);
            eyes(&sights, &who, &intel)
        };
        assert_eq!(see(110)[&1], Eye::Unknown);
        let eyes = see(90);
        assert_eq!(eyes[&1], Eye::Empty);
        assert_eq!(eyes[&2], Eye::Hostiles);
        assert_eq!((eyes[&3], eyes[&4]), (Eye::Unknown, Eye::Unknown));
    }
}
