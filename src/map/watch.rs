//! The systems somebody watches, as the map shows them: an eye each.

use crate::intel::own_local::Heres;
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

/// Whether a watcher sees hostiles there now.
pub fn sees_hostiles(sight: &Sight, who: &Standings) -> bool {
    !sight.dark && who.crowd(sight.read.found.iter()).hostiles > 0
}

/// `own`: where the player's own characters see hostiles in Local; one that
/// sees none says nothing, as not all may be in view. `who`: friends are no
/// hostiles, whoever sends them. `intel`: with who was read there, and
/// reported since.
pub fn eyes(sights: &Sights, own: &Heres, who: &Standings, intel: &Layer) -> Eyes {
    let eye = |system: &usize, sight: &Sight| {
        if sight.dark {
            return Eye::Unknown;
        }
        if sees_hostiles(sight, who) {
            return Eye::Hostiles;
        }
        // Nobody was there, but somebody came: until it's read again.
        match intel.get(system).is_some_and(|i| i.crowd.hostiles > 0) {
            true => Eye::Unknown,
            false => Eye::Empty,
        }
    };
    let hostile = |system: &usize| intel.get(system).is_some_and(|i| i.crowd.hostiles > 0);
    let own = own.iter().filter(|(s, here)| here.live && hostile(s));
    (sights.iter().map(|(&s, sight)| (s, eye(&s, sight))))
        .chain(own.map(|(&s, _)| (s, Eye::Hostiles)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::state::Found;
    use crate::intel::state::{with_sights, Dated, Known, Said};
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
        // Where the player's own Local has some too, these say so themselves.
        let seeing = [1, 2, 3, 4].map(|system| sees_hostiles(&sights[&system], &who));
        assert_eq!(seeing, [false, true, false, false]);
        // Somebody was reported in the empty one, before it was read and
        // after.
        let mut known = Known::new();
        let mut see = |time| {
            known.insert(1, vec![Dated::new(time, Found::Others(1))]);
            let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
            let intel = layer(
                &with_sights(&known, &sights, &Said::default()),
                data,
                types,
                &who,
            );
            eyes(&sights, &Heres::new(), &who, &intel)
        };
        assert_eq!(see(110)[&1], Eye::Unknown);
        let eyes = see(90);
        assert_eq!(eyes[&1], Eye::Empty);
        assert_eq!(eyes[&2], Eye::Hostiles);
        assert_eq!((eyes[&3], eyes[&4]), (Eye::Unknown, Eye::Unknown));
    }
}
