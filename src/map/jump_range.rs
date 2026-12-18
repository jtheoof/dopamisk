//! Where a ship can jump to from a system, in light years.

use crate::eve_data::universe::{Space, Universe};
use std::collections::HashMap;

/// Ships with a jump drive that have the same range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ship {
    Supercapital,
    Capital,
    BlackOps,
    Lancer,
    JumpFreighter,
    Rorqual,
}

impl Ship {
    pub const ALL: [Ship; 6] = [
        Ship::Capital,
        Ship::Supercapital,
        Ship::Lancer,
        Ship::BlackOps,
        Ship::JumpFreighter,
        Ship::Rorqual,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Ship::Capital => "Carriers, Dreadnoughts, FAXes",
            Ship::Supercapital => "Supercarriers, Titans",
            Ship::Lancer => "Lancer Dreadnoughts",
            Ship::BlackOps => "Black Ops",
            Ship::JumpFreighter => "Jump Freighters",
            Ship::Rorqual => "Rorqual",
        }
    }

    /// In config.toml.
    pub fn key(self) -> &'static str {
        match self {
            Ship::Capital => "capital",
            Ship::Supercapital => "supercapital",
            Ship::Lancer => "lancer",
            Ship::BlackOps => "black-ops",
            Ship::JumpFreighter => "jump-freighter",
            Ship::Rorqual => "rorqual",
        }
    }

    pub fn from_key(key: &str) -> Option<Ship> {
        Ship::ALL.into_iter().find(|s| s.key() == key)
    }

    /// The ship's own range, without skills: its `jumpDriveRange`.
    fn base(self) -> f32 {
        match self {
            Ship::Supercapital => 3.0,
            Ship::Capital => 3.5,
            Ship::BlackOps | Ship::Lancer => 4.0,
            Ship::JumpFreighter | Ship::Rorqual => 5.0,
        }
    }

    /// With Jump Drive Calibration at `level`: 20% more per level.
    pub fn range(self, level: u8) -> f32 {
        self.base() * (1.0 + 0.2 * f32::from(level.min(5)))
    }
}

/// Pochven, and Zarzakh's region.
const CLOSED_REGIONS: [u32; 2] = [10000070, 10001000];
/// The Jove regions, which nobody can reach.
const JOVE_REGIONS: [u32; 3] = [10000004, 10000017, 10000019];

/// Whether a cynosural field can be lit there at all.
pub fn can_jump_to(data: &Universe, system: usize) -> bool {
    let s = &data.systems[system];
    let known = data
        .region(s.region)
        .is_some_and(|r| r.space() == Space::Known);
    known
        && super::colors::rounded_security(s.security) < 0.5
        && !CLOSED_REGIONS.contains(&s.region)
        && !JOVE_REGIONS.contains(&s.region)
}

/// The systems `range` light years from `from` or nearer that can be
/// jumped to, and how far they are. `from` isn't one of them.
pub fn reach(data: &Universe, from: usize, range: f32) -> HashMap<usize, f32> {
    let start = &data.systems[from];
    if start.map.is_none() {
        return HashMap::new();
    }
    (data.systems.iter().enumerate())
        .filter(|(i, s)| *i != from && s.map.is_some())
        .map(|(i, s)| (i, start.light_years(s)))
        .filter(|&(i, far)| far <= range && can_jump_to(data, i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_with_skills() {
        let at = |ship: Ship, level| (ship.range(level) * 10.0).round() / 10.0;
        assert_eq!(at(Ship::Supercapital, 5), 6.0);
        assert_eq!(at(Ship::Capital, 5), 7.0);
        assert_eq!(at(Ship::Capital, 4), 6.3);
        assert_eq!(at(Ship::BlackOps, 5), 8.0);
        assert_eq!(at(Ship::JumpFreighter, 5), 10.0);
        assert_eq!(at(Ship::JumpFreighter, 0), 5.0);
        for ship in Ship::ALL {
            assert_eq!(Ship::from_key(ship.key()), Some(ship));
        }
    }

    #[test]
    fn reaches_low_and_null_security_only() {
        let data = crate::eve_data::universe();
        let find = |name: &str| data.find(name).unwrap();
        let jita = find("Jita");
        let near = reach(data, jita, 7.0);
        assert!(!near.is_empty() && !near.contains_key(&jita));
        assert!(!near.contains_key(&find("Perimeter")), "high security");
        for (&system, &far) in &near {
            assert!(far <= 7.0 && can_jump_to(data, system));
        }
        assert!(near.len() < reach(data, jita, 10.0).len());
        assert!(!can_jump_to(data, find("Zarzakh")));
        assert!(!can_jump_to(data, find("Thera")));
        assert!(reach(data, find("Thera"), 10.0).is_empty());
    }
}
