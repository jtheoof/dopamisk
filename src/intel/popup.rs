//! What's said of a system with intel, a row for each thing: for the map's
//! popup and details, and for a notification's card. How it's drawn is in
//! `panel::screens::intel_card`.

use crate::eve_data::types::Types;
use crate::intel::source::Source;
use crate::intel::state::{Dated, Flown, Found};
use crate::pilots::stats::Stats;
use crate::pilots::tags::Mark;
use crate::standings::sides::{Crowd, Whose};
use crate::standings::Standings;

/// What's said of a system, a row each.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// When the last of it was said, Unix time.
    pub time: i64,
    /// Said to be clear, of all there was.
    pub clear: bool,
    /// How many there are; nobody when nobody said.
    pub crowd: Crowd,
    pub rows: Vec<Row>,
    /// Every pilot named but the friends, also those there's no row for.
    pub pilots: Vec<u64>,
    pub friends: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// When it was said.
    pub time: i64,
    /// Who said it last, unless that's told elsewhere.
    pub from: Option<Source>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Camps, bubbles and the like, which ask for attention.
    Alert(Vec<&'static str>),
    Pilot {
        id: u64,
        name: String,
        /// What they fly, which has no row of its own then.
        ship: Option<Flies>,
    },
    /// Those there's no row for, named or not, and how many more friends.
    MorePilots(u32, u32),
    Ship {
        ship: u32,
        count: u32,
        whose: Whose,
    },
    MoreShips(u32),
    /// They're at the gate, or Ansiblex, to this system.
    Gate {
        to: usize,
        ansiblex: bool,
    },
    Said(&'static str),
    Lost {
        kill: u64,
        ship: u32,
        /// Their ID and name.
        victim: Option<(u64, String)>,
    },
    /// How many more, and how many of those friends lost.
    MoreLost(u32, u32),
    /// All there's no room for.
    More(Left),
}

/// The ship a pilot flies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flies {
    pub ship: u32,
    /// Only remembered from elsewhere, or from before: when and where it
    /// was last seen. It's no more than a hint of what they fly now.
    pub last_seen: Option<(i64, Option<usize>)>,
}

/// How many of each had no room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Left {
    pub pilots: u32,
    pub friends: u32,
    pub ships: u32,
    pub others: u32,
}

/// The most rows of each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Most {
    pub pilots: usize,
    pub ships: usize,
    pub lost: usize,
}

impl Popup {
    /// `stats`: what zKillboard makes of a pilot, when that's known.
    pub fn new<'a>(
        found: &[Dated],
        most: Most,
        types: &Types,
        who: &Standings,
        stats: impl Fn(u64) -> Option<&'a Stats>,
    ) -> Popup {
        Popup::with(found, &[], most, types, who, stats)
    }

    /// The same, with the pilots and ships in `first` before the others of
    /// their kind.
    pub fn with<'a>(
        found: &[Dated],
        first: &[Found],
        most: Most,
        types: &Types,
        who: &Standings,
        stats: impl Fn(u64) -> Option<&'a Stats>,
    ) -> Popup {
        let there = || found.iter().filter(|d| d.cleared.is_none());
        // For what's said of several at once, the last who said it.
        let row = |of: &[&Dated], what| {
            let last = of.iter().max_by_key(|d| d.time);
            let by = last.and_then(|d| d.mentions.iter().max_by_key(|m| m.time));
            Row {
                time: last.map_or(0, |d| d.time),
                from: by.map(|m| m.by.clone()),
                what,
            }
        };
        let mut pilots: Vec<(&Dated, u64, &str)> = Vec::new();
        let mut ships: Vec<(&Dated, u32, u32)> = Vec::new();
        let mut lost: Vec<&Dated> = Vec::new();
        let (mut others, mut others_said) = (0, Vec::new());
        let (mut alerts, mut alerts_said) = (Vec::new(), Vec::new());
        let mut rest = Vec::new();
        for dated in there() {
            let mut alert = |said| {
                alerts.push(said);
                alerts_said.push(dated);
            };
            let mut say = |what| rest.push(row(&[dated], what));
            match &dated.found {
                Found::Pilot { id, name, .. } => pilots.push((dated, *id, name)),
                Found::Others(n) => {
                    others += n;
                    others_said.push(dated);
                }
                Found::Ship { ship, count } => {
                    let count = (*count).max(1);
                    // Two may have told of the same type.
                    match ships.iter_mut().find(|s| s.1 == *ship) {
                        Some(same) => same.2 += count,
                        None => ships.push((dated, *ship, count)),
                    }
                }
                Found::GateCamp => alert("Gate camp"),
                Found::Bubbles => alert("Bubbles"),
                Found::Spike => alert("Spike"),
                Found::CombatProbes => alert("Combat probes"),
                Found::Gate { to, ansiblex } => say(What::Gate {
                    to: *to,
                    ansiblex: *ansiblex,
                }),
                Found::NoVisual => say(What::Said("No visual")),
                Found::Wormhole => say(What::Said("Wormhole")),
                Found::Ess => say(What::Said("ESS")),
                Found::Skyhook => say(What::Said("Skyhook")),
                Found::Kill { .. } => lost.push(dated),
            }
        }
        let named = pilots.len() as u32;
        let crowd = who.crowd(there().map(|d| &d.found));
        // The worst first, and friends last; the last seen, of those alike.
        let is_first =
            |id| (first.iter()).any(|f| matches!(f, Found::Pilot { id: i, .. } if *i == id));
        pilots.sort_by_key(|&(dated, id, _)| {
            let worst = threat(stats(id));
            std::cmp::Reverse((is_first(id), !who.is_friend(id), worst, dated.time))
        });
        let mass = |ship| types.get(ship).map_or(0, |t| t.mass as u64);
        let is_first =
            |id| (first.iter()).any(|f| matches!(f, Found::Ship { ship, .. } if *ship == id));
        ships.sort_by_key(|&(_, ship, _)| std::cmp::Reverse((is_first(ship), mass(ship))));
        lost.sort_by_key(|d| std::cmp::Reverse(d.time));

        let mut rows = Vec::new();
        if !alerts.is_empty() {
            rows.push(row(&alerts_said, What::Alert(alerts)));
        }
        let shown = room(pilots.len(), most.pilots);
        // A pilot with a row has theirs on it, and it has none of its own.
        let mut theirs: Vec<u64> = Vec::new();
        for &(dated, id, name) in &pilots[..shown] {
            let flown = dated.found.flown();
            let one = flown.and_then(|f| ships.iter().position(|s| s.1 == f && s.2 > 0));
            if let Some(i) = one {
                ships[i].2 -= 1;
                theirs.push(id);
            }
            let ship = one.and(flown).map(|ship| Flies {
                ship,
                last_seen: None,
            });
            let name = name.to_string();
            rows.push(row(&[dated], What::Pilot { id, name, ship }));
        }
        ships.retain(|s| s.2 > 0);
        // Whose the others are, without those.
        let not_theirs = || {
            let theirs = |f: &&Found| matches!(f, Found::Pilot { id, .. } if theirs.contains(id));
            there().map(|d| &d.found).filter(move |f| !theirs(f))
        };
        let more = others + named - shown as u32;
        if more > 0 {
            let friends = pilots[shown..].iter().filter(|p| who.is_friend(p.1));
            let friends = friends.count() as u32;
            let left: Vec<&Dated> = (pilots[shown..].iter().map(|p| p.0))
                .chain(others_said)
                .collect();
            rows.push(row(&left, What::MorePilots(more - friends, friends)));
        }
        let shown = room(ships.len(), most.ships);
        rows.extend(ships[..shown].iter().map(|&(dated, ship, count)| {
            let whose = who.whose(not_theirs(), ship, count);
            row(&[dated], What::Ship { ship, count, whose })
        }));
        if shown < ships.len() {
            let left: Vec<&Dated> = ships[shown..].iter().map(|s| s.0).collect();
            let count = ships[shown..].iter().map(|s| s.2).sum();
            rows.push(row(&left, What::MoreShips(count)));
        }
        rows.extend(rest);
        let shown = room(lost.len(), most.lost);
        rows.extend(lost[..shown].iter().filter_map(|&dated| {
            let Found::Kill { id, lost, victim } = &dated.found else {
                return None;
            };
            let what = What::Lost {
                kill: *id,
                ship: *lost,
                victim: victim.clone(),
            };
            Some(row(&[dated], what))
        }));
        if shown < lost.len() {
            let left = &lost[shown..];
            let ours = left.iter().filter(|d| {
                matches!(&d.found, Found::Kill { victim: Some((id, _)), .. } if who.is_friend(*id))
            });
            let ours = ours.count() as u32;
            rows.push(row(left, What::MoreLost(left.len() as u32 - ours, ours)));
        }
        let pilots = pilots.iter().map(|p| p.1);
        let (friends, hostile) = pilots.partition(|&id| who.is_friend(id));
        Popup {
            time: (found.iter().map(|d| d.cleared.unwrap_or(d.time)))
                .max()
                .unwrap_or(0),
            clear: there().next().is_none(),
            crowd,
            rows,
            pilots: hostile,
            friends,
        }
    }

    /// A pilot with a row and no ship known there is shown in the last
    /// they were seen in, if that's `flown`: as only a hint.
    pub fn hint(&mut self, flown: &Flown) {
        for row in &mut self.rows {
            if let What::Pilot {
                id,
                ship: ship @ None,
                ..
            } = &mut row.what
            {
                *ship = flown.get(id).map(|flew| Flies {
                    ship: flew.ship,
                    last_seen: Some((flew.time, flew.system)),
                });
            }
        }
    }

    /// The pilots with a row.
    pub fn shown(&self) -> impl Iterator<Item = u64> + '_ {
        self.rows.iter().filter_map(|row| match row.what {
            What::Pilot { id, .. } => Some(id),
            _ => None,
        })
    }
}

/// The worst tag of all these pilots, and how many of them have it.
pub fn worst<'a>(pilots: &[u64], stats: impl Fn(u64) -> Option<&'a Stats>) -> Option<(Mark, u32)> {
    let first = |id: &u64| stats(*id)?.marks().first().copied();
    let marks: Vec<Mark> = pilots.iter().filter_map(first).collect();
    let worst = *marks.iter().max_by_key(|m| (m.tag.threat(), m.count))?;
    let same = marks.iter().filter(|m| m.tag == worst.tag).count();
    worst.tag.is_news().then_some((worst, same as u32))
}

/// Rows for `count` of them, at most `most`: no row to say that there's
/// one more, which would take the one's place.
fn room(count: usize, most: usize) -> usize {
    if count <= most + 1 {
        count
    } else {
        most
    }
}

/// What to fear of a pilot, to put the worst first. One not known is
/// between the dangerous and the harmless.
fn threat(stats: Option<&Stats>) -> (u32, u32) {
    let Some(stats) = stats else { return (0, 50) };
    let tag = stats.marks().first().map_or(0, |m| m.tag.threat());
    // zKillboard has never seen them fight: not known either.
    (tag, stats.danger.unwrap_or(50))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;
    use crate::intel::source::Mention;
    use crate::intel::state::Flew;
    use crate::pilots::tags::Tag;
    use std::collections::HashMap;

    const MOST: Most = Most {
        pilots: 3,
        ships: 2,
        lost: 1,
    };

    fn said(time: i64, found: Found) -> Dated {
        Dated::new(time, found)
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        }
    }

    fn with_danger(danger: u32) -> Stats {
        Stats {
            danger: Some(danger),
            ..Default::default()
        }
    }

    fn cyno(count: u32) -> Stats {
        Stats {
            danger: Some(5),
            tags: vec![Mark {
                tag: Tag::Cyno,
                count,
                level: None,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_row_is_from_who_said_it_last() {
        let by = |time, found, names: &[(&str, i64)]| {
            let mention = |&(name, time): &(&str, i64)| Mention::new(Source::channel(name), time);
            Dated {
                mentions: names.iter().map(mention).collect(),
                ..said(time, found)
            }
        };
        let found = [
            by(12, Found::GateCamp, &[("north.intel", 12)]),
            by(
                14,
                Found::Bubbles,
                &[("south.intel", 14), ("north.intel", 9)],
            ),
            by(20, pilot(1), &[("south.intel", 11), ("north.intel", 20)]),
            said(21, Found::Wormhole),
        ];
        let popup = Popup::new(&found, MOST, types(), &Standings::default(), |_| None);
        let from = |row: &Row| row.from.as_ref().map(|s| s.name().to_string());
        let from: Vec<_> = popup.rows.iter().map(from).collect();
        let (north, south) = ("north.intel".to_string(), "south.intel".to_string());
        assert_eq!(from, [Some(south), Some(north), None]);
    }

    #[test]
    fn a_row_for_each_thing_said() {
        let ship = |name| types().ship(name).unwrap().id;
        let (sabre, loki) = (ship("Sabre"), ship("Loki"));
        let found = [
            said(10, pilot(1)),
            said(
                12,
                Found::Ship {
                    ship: sabre,
                    count: 2,
                },
            ),
            said(
                12,
                Found::Ship {
                    ship: loki,
                    count: 1,
                },
            ),
            said(14, Found::GateCamp),
            said(11, Found::Bubbles),
            said(13, Found::NoVisual),
            said(9, Found::Others(4)),
            said(
                8,
                Found::Kill {
                    id: 77,
                    lost: loki,
                    victim: None,
                },
            ),
        ];
        let popup = Popup::new(&found, MOST, types(), &Standings::default(), |_| None);
        assert_eq!(
            (popup.time, popup.crowd.hostiles, popup.clear),
            (14, 5, false)
        );
        let rows: Vec<(i64, &What)> = popup.rows.iter().map(|r| (r.time, &r.what)).collect();
        assert_eq!(
            rows,
            [
                (14, &What::Alert(vec!["Gate camp", "Bubbles"])),
                (
                    10,
                    &What::Pilot {
                        id: 1,
                        name: "Pilot 1".into(),
                        ship: None,
                    }
                ),
                (9, &What::MorePilots(4, 0)),
                // The bigger first.
                (
                    12,
                    &What::Ship {
                        ship: loki,
                        count: 1,
                        whose: Whose::default()
                    }
                ),
                (
                    12,
                    &What::Ship {
                        ship: sabre,
                        count: 2,
                        whose: Whose::default()
                    }
                ),
                (13, &What::Said("No visual")),
                (
                    8,
                    &What::Lost {
                        kill: 77,
                        ship: loki,
                        victim: None
                    }
                ),
            ]
        );
    }

    #[test]
    fn the_worst_pilots_first() {
        let stats: HashMap<u64, Stats> = [
            (1, with_danger(3)),
            (2, with_danger(90)),
            (4, cyno(1)),
            (5, with_danger(60)),
        ]
        .into();
        let found: Vec<Dated> = (1..=8).map(|id| said(id as i64, pilot(id))).collect();
        let popup = Popup::new(&found, MOST, types(), &Standings::default(), |id| {
            stats.get(&id)
        });
        assert_eq!(popup.shown().collect::<Vec<_>>(), [4, 2, 5]);
        assert_eq!(popup.rows[3].what, What::MorePilots(5, 0));
        assert_eq!(popup.rows[3].time, 8);
        // The harmless one after those nobody knows.
        assert_eq!(popup.pilots, [4, 2, 5, 8, 7, 6, 3, 1]);
        let (mark, how_many) = worst(&popup.pilots, |id| stats.get(&id)).unwrap();
        assert_eq!((mark.tag, how_many), (Tag::Cyno, 1));
        assert_eq!(worst(&popup.pilots, |_| None), None);
        // One more than there's room for is shown, not counted.
        let popup = Popup::new(&found[..4], MOST, types(), &Standings::default(), |_| None);
        assert_eq!(popup.shown().count(), 4);
        assert_eq!(popup.rows.len(), 4);
    }

    #[test]
    fn friends_come_last_and_are_no_threat() {
        use crate::standings::tests::{ana_and, FOE, FRIEND, STRANGER};
        let who = ana_and();
        let found = [FRIEND, FOE, STRANGER].map(|id| said(10, pilot(id)));
        // The friend is the worst of them, and nobody's threat.
        let stats = cyno(1);
        let of = |id| (id == FRIEND).then_some(&stats);
        let popup = Popup::new(&found, MOST, types(), &who, of);
        assert_eq!(popup.shown().last(), Some(FRIEND));
        assert_eq!((popup.crowd.hostiles, popup.crowd.friends), (2, 1));
        assert_eq!(popup.friends, [FRIEND]);
        assert_eq!(worst(&popup.pilots, of), None);
        // As high as before anybody was known.
        let before = Popup::new(&found, MOST, types(), &Standings::default(), of);
        assert_eq!(popup.rows.len(), before.rows.len());
    }

    #[test]
    fn clear_is_not_empty() {
        let mut gone = said(10, pilot(1));
        gone.cleared = Some(30);
        let popup = Popup::new(
            &[gone.clone()],
            MOST,
            types(),
            &Standings::default(),
            |_| None,
        );
        assert_eq!(
            (popup.time, popup.clear, popup.crowd),
            (30, true, Crowd::default())
        );
        assert!(popup.rows.is_empty() && popup.pilots.is_empty());
        // Clear of them, but not of what's there since.
        let popup = Popup::new(
            &[gone, said(40, Found::Ess)],
            MOST,
            types(),
            &Standings::default(),
            |_| None,
        );
        assert_eq!((popup.time, popup.clear, popup.rows.len()), (40, false, 1));
    }

    fn flying(id: u64, ship: u32) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: Some(ship),
        }
    }

    fn ships(ship: u32, count: u32) -> Found {
        Found::Ship { ship, count }
    }

    /// The pilots' rows with their ships, and the ships' rows.
    fn shown(popup: &Popup) -> Vec<String> {
        let name = |ship| types().get(ship).unwrap().name.clone();
        let each = |row: &Row| match &row.what {
            What::Pilot { id, ship, .. } => Some(match ship {
                Some(Flies {
                    ship,
                    last_seen: None,
                }) => format!("{id} · {}", name(*ship)),
                Some(Flies {
                    ship,
                    last_seen: Some((time, _)),
                }) => {
                    format!("{id} · {}? {time}", name(*ship))
                }
                None => id.to_string(),
            }),
            What::Ship { ship, count, .. } => Some(format!("{count} {}", name(*ship))),
            What::MorePilots(n, _) => Some(format!("+{n}")),
            _ => None,
        };
        popup.rows.iter().filter_map(each).collect()
    }

    #[test]
    fn a_pilot_has_their_ship_on_their_row() {
        let ship = |name| types().ship(name).unwrap().id;
        let (sabre, loki) = (ship("Sabre"), ship("Loki"));
        let found = [said(10, flying(1, sabre)), said(10, ships(sabre, 1))];
        let who = Standings::default();
        let popup = Popup::new(&found, MOST, types(), &who, |_| None);
        assert_eq!(shown(&popup), ["1 · Sabre"]);
        // Still counted, as were it on a row of its own.
        let apart = [said(10, pilot(1)), said(10, ships(sabre, 1))];
        let before = Popup::new(&apart, MOST, types(), &who, |_| None);
        assert_eq!(popup.crowd, before.crowd);
        assert_eq!(popup.pilots, before.pilots);
        assert_eq!(popup.crowd.hostiles, 1);
        // Hers is one of them: the others have a row.
        let found = [
            said(10, flying(1, sabre)),
            said(10, pilot(2)),
            said(10, ships(sabre, 2)),
            said(10, ships(loki, 1)),
        ];
        let popup = Popup::new(&found, MOST, types(), &who, |_| None);
        assert_eq!(shown(&popup), ["1 · Sabre", "2", "1 Loki", "1 Sabre"]);
        // Without a row, a pilot's ship has one.
        let mut found: Vec<Dated> = (1..=5).map(|id| said(id as i64, pilot(id))).collect();
        found.push(said(0, flying(9, loki)));
        found.push(said(0, ships(loki, 1)));
        let popup = Popup::new(&found, MOST, types(), &who, |_| None);
        assert_eq!(shown(&popup), ["5", "4", "3", "+3", "1 Loki"]);
    }

    #[test]
    fn a_remembered_ship_is_only_a_hint() {
        let ship = |name| types().ship(name).unwrap().id;
        let (sabre, loki) = (ship("Sabre"), ship("Loki"));
        let flown: Flown = [
            (
                1,
                Flew {
                    ship: loki,
                    time: 5,
                    system: Some(0),
                },
            ),
            (
                2,
                Flew {
                    ship: loki,
                    time: 6,
                    system: Some(0),
                },
            ),
        ]
        .into();
        let found = [
            said(10, pilot(1)),
            said(10, flying(2, sabre)),
            said(10, ships(sabre, 1)),
        ];
        let who = Standings::default();
        let mut popup = Popup::new(&found, MOST, types(), &who, |_| None);
        let before = popup.clone();
        popup.hint(&flown);
        // The newest report wins.
        assert_eq!(shown(&popup), ["1 · Loki? 5", "2 · Sabre"]);
        // Nothing else knows of it.
        assert_eq!(popup.crowd, before.crowd);
        assert_eq!(popup.pilots, before.pilots);
        assert_eq!(popup.time, before.time);
    }
}
