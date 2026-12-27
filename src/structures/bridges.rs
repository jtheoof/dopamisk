//! The Ansiblexes my characters may see, as links between systems. ESI has no
//! list of them, but EVE names each "HED-GP » SV5-8N - ", with what its owner
//! typed after that, so a search for the arrows finds them all. Only the
//! links are kept, not what was typed.

use super::kept::{Kept, Seen};
use crate::eve_data::{self, universe::Universe};
use std::collections::{BTreeMap, BTreeSet};

/// The type of an Ansiblex Jump Bridge.
pub(super) const ANSIBLEX: u32 = 35841;
/// What the names of all of them have in them, and EVE's search needs three
/// letters.
pub(super) const ARROWS: &str = " » ";

/// Where one in the system `from` (an index) leads, by its name. None if it
/// isn't named as EVE does: other players type the rest.
fn leads_to(data: &Universe, from: usize, name: &str) -> Option<usize> {
    let (start, rest) = name.split_once(ARROWS)?;
    let end = rest.split_once(" - ").map_or(rest, |(end, _)| end);
    let to = data.find(end)?;
    (data.find(start) == Some(from) && to != from).then_some(to)
}

/// All that's kept of the name of one in a system, by that one's ID, if it's
/// a bridge.
pub(super) fn kept_name(system: u32, kind: Option<u32>, name: &str) -> Option<String> {
    let data = eve_data::universe();
    let from = data.with_id(system).filter(|_| kind == Some(ANSIBLEX))?;
    let to = leads_to(data, from, name)?;
    let name = |system: usize| data.systems[system].name.as_str();
    Some(format!("{}{ARROWS}{}", name(from), name(to)))
}

impl Kept {
    /// The systems (indexes) that the bridges link which any of these
    /// characters may see, each pair once: one way is enough, as whoever may
    /// see that end may not see the other. A system has only one bridge, so
    /// of two the newer counts: the other was taken down.
    pub fn bridges(&self, able: &[u64]) -> Vec<(usize, usize)> {
        let data = eve_data::universe();
        // By ID, so that the newest is the last.
        let link = |s: &Seen| {
            let from = data.with_id(s.system?)?;
            Some((from, leads_to(data, from, &s.name)?))
        };
        let seen = self.seen.values().filter(|s| s.is_open_to(able));
        let newest: BTreeMap<usize, usize> = seen.filter_map(link).collect();
        let pairs = newest.into_iter().map(|(a, b)| (a.min(b), a.max(b)));
        pairs.collect::<BTreeSet<_>>().into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bridge_between_two_systems_is_kept() {
        let data = eve_data::universe();
        let hed = data.systems[data.find("HED-GP").unwrap()].id;
        let kept = |kind, name| kept_name(hed, kind, name);
        let bridge = |name| kept(Some(ANSIBLEX), name);
        let want = Some("HED-GP » SV5-8N".to_string());
        assert_eq!(bridge("HED-GP » SV5-8N - Example - Bridge » Jita"), want);
        assert_eq!(bridge("HED-GP » SV5-8N"), want);
        assert_eq!(bridge("HED-GP » Nowhere At All - Example"), None);
        assert_eq!(bridge("HED-GP » HED-GP - Example"), None);
        assert_eq!(bridge("SV5-8N » HED-GP - Example"), None, "it's in HED-GP");
        assert_eq!(bridge("HED-GP - Example"), None);
        // What the owner typed may be anything.
        assert_eq!(bridge("HED-GP » SV5-8N - SV5-8N » Jita - Amarr"), want);
        assert_eq!(bridge("HED-GP » SV5-8N » Jita"), None);
        assert_eq!(bridge("HED-GP » "), None);
        assert_eq!(bridge(" » "), None);
        assert_eq!(bridge("HED-GP - Example » SV5-8N"), None);
        assert_eq!(bridge(""), None);
        assert_eq!(kept(Some(35834), "HED-GP » SV5-8N - A Keepstar"), None);
        assert_eq!(kept(None, "HED-GP » SV5-8N - Example"), None);
        assert_eq!(kept_name(1, Some(ANSIBLEX), "HED-GP » SV5-8N"), None);
    }

    #[test]
    fn a_pair_is_one_link_and_the_newest_of_a_system_counts() {
        let data = eve_data::universe();
        let find = |name: &str| data.find(name).unwrap();
        let one = |id: u64, from: &str, to: &str, who: u64| {
            let seen = Seen {
                name: format!("{from}{ARROWS}{to}"),
                system: Some(data.systems[find(from)].id),
                who: BTreeSet::from([who]),
                told: Some(who),
                ..Seen::default()
            };
            (id, seen)
        };
        let mut kept = Kept {
            seen: BTreeMap::from([
                one(5, "HED-GP", "Jita", 1),
                one(7, "HED-GP", "SV5-8N", 1),
                one(8, "SV5-8N", "HED-GP", 1),
                // Its way back isn't seen.
                one(9, "V-3YG7", "GE-8JV", 2),
            ]),
            ..Kept::default()
        };
        let pair = |a, b| (find(a).min(find(b)), find(a).max(find(b)));
        let (first, second) = (pair("HED-GP", "SV5-8N"), pair("V-3YG7", "GE-8JV"));
        assert_eq!(kept.bridges(&[1]), [first]);
        assert_eq!(kept.bridges(&[2]), [second]);
        let mut both = vec![first, second];
        both.sort_unstable();
        assert_eq!(kept.bridges(&[1, 2]), both);
        assert!(kept.bridges(&[3]).is_empty());
        // The first logs out.
        kept.keep_only(|id| id == 2);
        assert_eq!(kept.bridges(&[1, 2]), [second]);
    }
}
