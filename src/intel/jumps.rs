//! Wormholes the player's characters went through, by the systems they
//! entered. Wormhole space has no gates, so one who goes there from known
//! space, or comes from there, found one.
//!
//! But for whoever lost their capsule: they wake up at their home station,
//! wherever that is, and the logs don't tell that from a jump. So:
//!
//! - From known space into wormhole space there's a wormhole in the system
//!   they left, unless they live where they arrive.
//! - From wormhole space into known space there's one in the system they
//!   come to if one of the characters left from there lately, or if it's
//!   known (from EVE) that they live somewhere else.
//!
//! Thera is like any other system of wormhole space here: whoever has their
//! home in one of its stations is left out as elsewhere. Turnur is known
//! space, with gates: a way there from wormhole space counts, no other.
//!
//! Between two systems of known space there are too many other ways: jump
//! bridges, cynosural fields, filaments and clones.

use super::chat_log::{not_ahead, AHEAD};
use super::finds::SOURCE;
use super::follow::MAX_EXPIRE;
use super::lookback::OfWormhole;
use super::source::Mention;
use super::state::Hole;
use crate::eve_data::universe;
use crate::eve_data::universe::{Region, Space};
use crate::local_scan::systems::Moved;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Jumps {
    /// Where a character left known space, and when.
    left: BTreeMap<usize, i64>,
}

impl Jumps {
    /// The wormholes that those from `since` to `now` tell of, the oldest
    /// first. `first`: they were in the logs before. `home`: the system of a
    /// character's home station, if it's known.
    pub fn wormholes(
        &mut self,
        mut moves: Vec<Moved>,
        since: i64,
        now: i64,
        first: bool,
        home: impl Fn(&str) -> Option<usize>,
    ) -> Vec<OfWormhole> {
        moves.retain(|m| (since..=now.saturating_add(AHEAD)).contains(&m.time));
        moves.sort_by_key(|m| m.time);
        not_ahead(&mut moves, now, first, |m| &mut m.time);
        let mut all = Vec::new();
        for moved in moves {
            let Some((system, into)) = ends(&moved) else {
                continue;
            };
            let home = home(&moved.character);
            let there = match into {
                Some(arrived) => {
                    let jumped = home != Some(arrived);
                    if jumped {
                        self.left.insert(system, moved.time);
                    }
                    jumped
                }
                None => {
                    let left = self.left.get(&system);
                    let lately = |at: &i64| moved.time - at < i64::from(MAX_EXPIRE);
                    left.is_some_and(lately) || home.is_some_and(|home| home != system)
                }
            };
            if there {
                all.push(OfWormhole {
                    system,
                    says: Hole::Open,
                    said: Mention::new(SOURCE, moved.time),
                });
            }
        }
        all
    }
}

/// The end in known space of a way in or out of wormhole space, and where
/// they arrived if it's the way in.
fn ends(moved: &Moved) -> Option<(usize, Option<usize>)> {
    let universe = universe();
    let (from, to) = (universe.find(&moved.from)?, universe.find(&moved.to)?);
    let space = |system: usize| {
        let region = universe.region(universe.systems[system].region);
        region.map(Region::space)
    };
    match (space(from)?, space(to)?) {
        (Space::Known, Space::Wormhole) => Some((from, Some(to))),
        (Space::Wormhole, Space::Known) => Some((to, None)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "Ana Prime";

    fn moved(time: i64, from: &str, to: &str) -> Moved {
        Moved {
            time,
            character: ANA.into(),
            from: from.into(),
            to: to.into(),
        }
    }

    /// Where there are wormholes after these, if their home is there.
    fn found(moves: &[(i64, &str, &str)], home: Option<&str>) -> Vec<(i64, &'static str)> {
        let moves = moves.iter().map(|(time, from, to)| moved(*time, from, to));
        let home = home.map(|name| universe().find(name).unwrap());
        let told = Jumps::default().wormholes(moves.collect(), 100, 1000, true, |_| home);
        let name = |s: usize| universe().systems[s].name.as_str();
        told.iter().map(|w| (w.said.time, name(w.system))).collect()
    }

    #[test]
    fn into_wormhole_space() {
        let way = [(100, "HED-GP", "J105443")];
        assert_eq!(found(&way, None), [(100, "HED-GP")]);
        assert_eq!(found(&way, Some("Jita")), [(100, "HED-GP")]);
        // They live there: it may have been their capsule.
        assert_eq!(found(&way, Some("J105443")), []);
        assert_eq!(found(&[(100, "HED-GP", "Thera")], None), [(100, "HED-GP")]);
        // Too long ago, or no way in at all.
        assert_eq!(found(&[(99, "HED-GP", "J105443")], None), []);
        // Nor in years.
        let never = 1001 + AHEAD;
        assert_eq!(found(&[(never, "HED-GP", "J105443")], None), []);
        assert_eq!(found(&[(100, "HED-GP", "SV5-8N")], None), []);
        assert_eq!(found(&[(100, "HED-GP", "Jita")], None), []);
        assert_eq!(found(&[(100, "J105443", "J105934")], None), []);
        assert_eq!(found(&[(100, "HED-GP", "Nowhere")], None), []);
    }

    /// This computer's clock is behind EVE's.
    #[test]
    fn none_is_in_the_future() {
        let mut jumps = Jumps::default();
        let mut times = |moves: Vec<Moved>, now, first| -> Vec<i64> {
            let told = jumps.wormholes(moves, 0, now, first, |_| None);
            told.iter().map(|w| w.said.time).collect()
        };
        let way = [
            moved(19_000, "HED-GP", "J105443"),
            moved(19_100, "J105443", "HED-GP"),
        ];
        let before = times(way.to_vec(), 1000, true);
        assert!(before[0] < before[1] && before[1] < 1000, "{before:?}");
        let new = moved(19_300, "SV5-8N", "J105443");
        assert_eq!(times(vec![new], 1200, false), [1200]);
    }

    #[test]
    fn and_out_of_it() {
        let through = [(200, "J105443", "SV5-8N"), (100, "HED-GP", "J105443")];
        // It could be their home station, for all that's known.
        assert_eq!(found(&through, None), [(100, "HED-GP")]);
        assert_eq!(found(&through, Some("SV5-8N")), [(100, "HED-GP")]);
        let both = [(100, "HED-GP"), (200, "SV5-8N")];
        assert_eq!(found(&through, Some("Jita")), both);
        // The way back is there still, whoever lives there.
        let back = [(100, "HED-GP", "J105443"), (300, "J105443", "HED-GP")];
        assert_eq!(found(&back, None), [(100, "HED-GP"), (300, "HED-GP")]);
        let turnur = [(100, "J105443", "Turnur")];
        assert_eq!(found(&turnur, Some("Jita")), [(100, "Turnur")]);
        assert_eq!(found(&[(100, "HED-GP", "Turnur")], Some("Jita")), []);
    }
}
