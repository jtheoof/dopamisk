//! Searching the windows showing intel by who the pilots fly for: the names
//! and tickers of corporations and alliances.
//!
//! Who each pilot reported flies for is known without the search:
//! `shared.standings` asks for all of them together, for their flags. Only
//! names are missing then, one request each: they're asked for once
//! something is searched for, a few at a time and alliances first, and kept
//! for a month (`crate::pilots::groups`).

use std::collections::HashSet;

use gpui::App;

use super::Shared;
use crate::panel::pilots::Viewer;
use crate::pilots::groups::{Group, GroupId};
use crate::standings::Standings;

/// Said when nothing is found while names are asked for.
pub const STILL_ASKING: &str = "Nothing matches so far. Asking EVE who the pilots fly for…";

/// Who flies for what's searched for.
#[derive(Default)]
pub struct Flying {
    pilots: HashSet<u64>,
    /// Some names aren't there yet: there may be more.
    pub waits: bool,
}

impl Flying {
    /// Those of `pilots` who fly for `term` (lowercase), asking for the names
    /// that aren't known, of the first of them first. It has to be looked at
    /// again when `shared.pilots` or `shared.standings` changes.
    pub fn find(
        viewer: Viewer,
        term: &str,
        pilots: impl IntoIterator<Item = u64>,
        shared: &Shared,
        cx: &mut App,
    ) -> Flying {
        if term.is_empty() {
            // Nothing is asked for any more.
            shared.pilots.update(cx, |known, _| known.close(viewer));
            return Flying::default();
        }
        let who = shared.standings.read(cx).known();
        let mut seen = HashSet::new();
        let mut pilots: Vec<u64> = pilots.into_iter().collect();
        pilots.retain(|pilot| seen.insert(*pilot));
        let groups = groups(&pilots, &who);
        shared.pilots.update(cx, |known, cx| {
            if let Some(missing) = known.missing_groups(viewer, groups.iter().copied()) {
                known.open(viewer, cx);
                known.want(viewer, missing, cx);
            }
            let named = |id: &GroupId| known.group(*id).is_some_and(|g| is_called(g, term));
            let meant: HashSet<GroupId> = groups.iter().copied().filter(named).collect();
            pilots.retain(|pilot| of(*pilot, &who).any(|group| meant.contains(&group)));
            Flying {
                pilots: pilots.into_iter().collect(),
                waits: !groups.iter().all(|id| known.is_answered(*id)),
            }
        })
    }

    /// The same among names already known, asking for none.
    pub fn known(
        term: &str,
        pilots: impl IntoIterator<Item = u64>,
        shared: &Shared,
        cx: &App,
    ) -> Flying {
        let who = shared.standings.read(cx).known();
        let known = shared.pilots.read(cx);
        let named = |id: GroupId| known.group(id).is_some_and(|g| is_called(g, term));
        let pilots = pilots.into_iter();
        Flying {
            pilots: pilots.filter(|p| of(*p, &who).any(named)).collect(),
            waits: false,
        }
    }

    pub fn has(&self, pilot: u64) -> bool {
        self.pilots.contains(&pilot)
    }

    #[cfg(test)]
    pub fn of(pilots: impl IntoIterator<Item = u64>) -> Flying {
        Flying {
            pilots: pilots.into_iter().collect(),
            waits: false,
        }
    }
}

/// The alliance a pilot flies for, and the corporation.
fn of(pilot: u64, who: &Standings) -> impl Iterator<Item = GroupId> {
    let flies_for = who.flies_for(pilot);
    let alliance = flies_for.and_then(|f| f.alliance).map(GroupId::Alliance);
    let corporation = flies_for.map(|f| GroupId::Corporation(f.corporation));
    alliance.into_iter().chain(corporation)
}

/// All that `pilots` fly for: alliances first, there are fewer of them and
/// they're searched for more.
fn groups(pilots: &[u64], who: &Standings) -> Vec<GroupId> {
    let mut seen = HashSet::new();
    let all = pilots.iter().flat_map(|pilot| of(*pilot, who));
    let mut all: Vec<GroupId> = all.filter(|group| seen.insert(*group)).collect();
    all.sort_by_key(|group| matches!(group, GroupId::Corporation(_)));
    all
}

/// Whether a word of its name, or its ticker, begins with `term`. Not
/// anywhere in it: "hed" is for HED-GP, and who flies for "Unleashed" would
/// be there without a reason one can see.
fn is_called(group: &Group, term: &str) -> bool {
    let begins = |text: &str| {
        let text = text.to_lowercase();
        let mut places = text.match_indices(term);
        places.any(|(at, _)| {
            let before = text[..at].chars().next_back();
            before.is_none_or(|c| !c.is_alphanumeric())
        })
    };
    begins(&group.name) || begins(&group.ticker)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::Affiliation;

    #[test]
    fn by_name_or_ticker_from_the_start_of_a_word() {
        let group = Group {
            name: "Prime Federation".into(),
            ticker: "-PRF-".into(),
        };
        for term in ["prime", "pri", "federation", "prime fed", "prf", "-prf"] {
            assert!(is_called(&group, term), "{term}");
        }
        for term in ["rime", "eration", "rf", "testpilot"] {
            assert!(!is_called(&group, term), "{term}");
        }
    }

    #[test]
    fn asks_for_each_once_and_alliances_first() {
        let mut who = Standings::default();
        let flies = |pilot, corporation, alliance| Affiliation {
            pilot,
            corporation,
            alliance,
            faction: None,
        };
        let known = [flies(1, 70, None), flies(2, 71, Some(80))];
        who.learn(known.into_iter().chain([flies(3, 71, Some(80))]), 100);
        // 4 isn't looked up yet.
        let want = [
            GroupId::Alliance(80),
            GroupId::Corporation(70),
            GroupId::Corporation(71),
        ];
        assert_eq!(groups(&[1, 2, 3, 4], &who), want);
    }
}
