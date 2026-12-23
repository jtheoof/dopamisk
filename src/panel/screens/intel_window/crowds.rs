//! What one source says of a system, short enough for a line or two however
//! many were on a kill.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::eve_data;
use crate::intel::popup::Flies;
use crate::intel::state::{Dated, Flown, Found};
use crate::panel::screens::intel_rows::ship_name;
use crate::panel::screens::intel_search::Flying;
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// The most of each shown in a line: the rest is counted.
const PILOTS: usize = 3;
const SHIPS: usize = 3;
const KILLS: usize = 3;
/// And of those who were there before, with others there since.
const OLDER_PILOTS: usize = 1;
const OLDER_SHIPS: usize = 1;
/// What's known within this long, in seconds, goes together: what's
/// older says how old it is.
pub const TOGETHER: i64 = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// When the last of it was said, in Unix time.
    pub time: i64,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    There(Crowd),
    /// The system was cleared of it.
    Clear(Crowd),
    Kills(Kills),
}

/// Who and what is in a system.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Crowd {
    /// By ID and name, with what they fly, the last seen first, and friends
    /// last. Their ships aren't among the ships then.
    pub pilots: Vec<(u64, String, Option<Flies>)>,
    /// How many pilots aren't named.
    pub more_pilots: u32,
    /// Types, how many, and whether they're all friends': those last, and
    /// the most first.
    pub ships: Vec<(u32, u32, bool)>,
    /// How many ships are of other types.
    pub more_ships: u32,
    /// The rest: camps, gates and so on.
    pub other: Vec<Found>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kills {
    /// The last first.
    pub last: Vec<Lost>,
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lost {
    /// zKillboard's.
    pub id: u64,
    /// The type.
    pub lost: u32,
    /// Their ID and name.
    pub victim: Option<(u64, String)>,
}

/// What's said of something without a name of its own.
pub fn word(found: &Found) -> Option<&'static str> {
    use Found::*;
    Some(match found {
        NoVisual => "No visual",
        Wormhole => "Wormhole",
        Spike => "Spike",
        Ess => "ESS",
        Skyhook => "Skyhook",
        GateCamp => "Gate camp",
        CombatProbes => "Combat probes",
        Bubbles => "Bubbles",
        Pilot { .. } | Others(_) | Ship { .. } | Gate { .. } | Kill { .. } => return None,
    })
}

/// The name of what was lost: a ship, or what kind of thing it was.
pub fn lost_name(lost: u32) -> &'static str {
    let group = || eve_data::types().group_of(lost).map(|g| g.name.as_str());
    ship_name(lost).or_else(group).unwrap_or("Unknown")
}

/// Whether something known has `term` (lowercase), in what it says or in who
/// its pilots fly for.
pub fn matches(d: &Dated, term: &str, flying: &Flying) -> bool {
    let has = |text: &str| text.to_lowercase().contains(term);
    let universe = eve_data::universe();
    (d.cleared.is_some() && has("clear"))
        || word(&d.found).is_some_and(has)
        || match &d.found {
            Found::Pilot { id, name, .. } => has(name) || flying.has(*id),
            Found::Ship { ship, .. } => ship_name(*ship).is_some_and(has),
            Found::Gate { to, .. } => has(&universe.systems[*to].name),
            Found::Kill { lost, victim, .. } => {
                has("kill")
                    || has(lost_name(*lost))
                    || (victim.as_ref()).is_some_and(|v| has(&v.1) || flying.has(v.0))
            }
            _ => false,
        }
}

/// What's there by how recent it is, the kills and what's gone: four at
/// most. Who's there and flies nothing known there is shown in the last
/// ship they were seen in, if that's `flown`.
pub fn groups(known: &[&Dated], who: &Standings, flown: &Flown) -> Vec<Group> {
    let (mut there, mut gone, mut kills) = (Vec::new(), Vec::new(), Vec::new());
    for &dated in known {
        match (&dated.found, dated.cleared) {
            (Found::Kill { .. }, _) => kills.push(dated),
            (_, Some(cleared)) => gone.push((cleared, dated)),
            (_, None) => there.push((dated.time, dated)),
        }
    }
    let newest = there.iter().map(|(time, _)| *time).max().unwrap_or(0);
    let (new, old): (Vec<_>, Vec<_>) =
        (there.into_iter()).partition(|(time, _)| newest - time < TOGETHER);
    let crowd = |of: Vec<(i64, &Dated)>, what: fn(Crowd) -> What, short: bool| {
        let time = of.iter().map(|(time, _)| *time).max()?;
        let mut crowd = Crowd::of(of.into_iter().map(|(_, d)| d).collect(), who);
        if short {
            crowd.shorten();
        }
        let what = match what(crowd) {
            What::There(mut there) => {
                there.hint(flown);
                What::There(there)
            }
            // Gone, what they fly is no more to be told.
            gone => gone,
        };
        Some(Group { time, what })
    };
    let mut groups: Vec<Group> = [
        crowd(new, What::There, false),
        crowd(gone, What::Clear, true),
        lost(kills),
        crowd(old, What::There, true),
    ]
    .into_iter()
    .flatten()
    .collect();
    let newest = groups.iter().map(|g| g.time).max().unwrap_or(0);
    groups.sort_by_key(|g| (newest - g.time) / TOGETHER);
    groups
}

fn lost(mut kills: Vec<&Dated>) -> Option<Group> {
    kills.sort_by_key(|d| Reverse(d.time));
    let time = kills.first()?.time;
    let last = kills.iter().take(KILLS).filter_map(|d| match &d.found {
        Found::Kill { id, lost, victim } => Some(Lost {
            id: *id,
            lost: *lost,
            victim: victim.clone(),
        }),
        _ => None,
    });
    let what = What::Kills(Kills {
        last: last.collect(),
        more: kills.len().saturating_sub(KILLS),
    });
    Some(Group { time, what })
}

impl Crowd {
    fn of(mut found: Vec<&Dated>, who: &Standings) -> Crowd {
        let friend = |d: &Dated| matches!(d.found, Found::Pilot { id, .. } if who.is_friend(id));
        found.sort_by_key(|d| (friend(d), Reverse(d.time)));
        let mut crowd = Crowd::default();
        let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
        let all = found.clone();
        for dated in found {
            match &dated.found {
                Found::Pilot { .. } if crowd.pilots.len() == PILOTS => crowd.more_pilots += 1,
                Found::Pilot { id, name, ship } => {
                    let flies = ship.map(|ship| Flies {
                        ship,
                        last_seen: None,
                    });
                    crowd.pilots.push((*id, name.clone(), flies));
                }
                Found::Others(n) => crowd.more_pilots += n,
                Found::Ship { ship, count } => *ships.entry(*ship).or_default() += count,
                other => crowd.other.push(other.clone()),
            }
        }
        // A pilot named has theirs: it isn't among the others.
        for (.., flies) in &mut crowd.pilots {
            let Some(ship) = flies.map(|f| f.ship) else {
                continue;
            };
            match ships.get_mut(&ship).filter(|count| **count > 0) {
                Some(count) => *count -= 1,
                None => *flies = None,
            }
        }
        ships.retain(|_, count| *count > 0);
        let named = |f: &&Found| {
            let theirs = |&(id, _, flies): &(u64, String, Option<Flies>)| {
                flies.is_some() && matches!(f, Found::Pilot { id: i, .. } if *i == id)
            };
            !crowd.pilots.iter().any(theirs)
        };
        let side = |(ship, count): (u32, u32)| {
            let others = all.iter().map(|d| &d.found).filter(named);
            let whose = who.whose(others, ship, count);
            (ship, count, whose.friends == count)
        };
        crowd.ships = ships.into_iter().map(side).collect();
        (crowd.ships).sort_by_key(|&(_, count, friends)| (friends, Reverse(count)));
        crowd.keep_ships(SHIPS);
        crowd
    }

    /// Those named who fly nothing known here, in the last ship they were
    /// seen in.
    fn hint(&mut self, flown: &Flown) {
        for (id, _, flies) in &mut self.pilots {
            if flies.is_none() {
                *flies = flown.get(id).map(|flew| Flies {
                    ship: flew.ship,
                    last_seen: Some((flew.time, flew.system)),
                });
            }
        }
    }

    fn keep_ships(&mut self, most: usize) {
        let rest = self.ships.split_off(self.ships.len().min(most));
        self.more_ships += rest.iter().map(|(_, count, _)| count).sum::<u32>();
    }

    /// Count rather than name, but for someone alone.
    fn shorten(&mut self) {
        if self.pilots.len() > OLDER_PILOTS {
            self.more_pilots += self.pilots.len() as u32;
            self.pilots.clear();
        }
        self.keep_ships(OLDER_SHIPS);
    }
}

/// The pilots and ships some groups show, for their pictures.
pub fn named(groups: &[Group]) -> Vec<Picture> {
    let crowd = |crowd: &Crowd| -> Vec<Picture> {
        let pilots = crowd.pilots.iter().map(|(id, ..)| Picture::Pilot(*id));
        let theirs = crowd
            .pilots
            .iter()
            .filter_map(|(.., flies)| Some(flies.as_ref()?.ship));
        let ships = crowd.ships.iter().map(|(ship, ..)| *ship);
        let ships = theirs.chain(ships).map(Picture::Item);
        pilots.chain(ships).collect()
    };
    let named = groups.iter().flat_map(|group| match &group.what {
        What::There(there) => crowd(there),
        What::Clear(gone) => crowd(gone),
        What::Kills(kills) => {
            let lost = kills.last.iter().map(|kill| kill.lost);
            let ships = lost.filter(|lost| ship_name(*lost).is_some());
            ships.map(Picture::Item).collect()
        }
    });
    named.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: i64, found: Found) -> Dated {
        Dated::new(time, found)
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        }
    }

    fn ship(name: &str, count: u32) -> Found {
        let ship = eve_data::types().ship(name).unwrap().id;
        Found::Ship { ship, count }
    }

    fn kill(id: u64) -> Found {
        Found::Kill {
            id,
            lost: eve_data::types().ship("Drake").unwrap().id,
            victim: Some((9, "Some Victim".into())),
        }
    }

    #[test]
    fn a_big_fight_is_short() {
        let mut known: Vec<Dated> = (0..100).map(|i| at(1000, pilot(i))).collect();
        known.push(at(1000, Found::Others(5)));
        for (name, count) in [
            ("Sabre", 1),
            ("Loki", 30),
            ("Drake", 2),
            ("Onyx", 3),
            ("Muninn", 60),
            ("Capsule", 1),
        ] {
            known.push(at(1000, ship(name, count)));
        }
        known.extend((0..20).map(|i| at(980 + i as i64, kill(i))));
        let groups = groups(
            &known.iter().collect::<Vec<_>>(),
            &Standings::default(),
            &Flown::new(),
        );
        let [Group {
            time: 1000,
            what: What::There(crowd),
        }, Group {
            time: 999,
            what: What::Kills(kills),
        }] = &groups[..]
        else {
            panic!("{groups:?}");
        };
        let pilots: Vec<&str> = crowd.pilots.iter().map(|p| p.1.as_str()).collect();
        assert_eq!(pilots, ["Pilot 0", "Pilot 1", "Pilot 2"]);
        assert_eq!(crowd.more_pilots, 102);
        let ships: Vec<_> = (crowd.ships.iter())
            .map(|&(s, n, _)| (ship_name(s).unwrap(), n))
            .collect();
        assert_eq!(ships, [("Muninn", 60), ("Loki", 30), ("Onyx", 3)]);
        assert_eq!(crowd.more_ships, 4);
        let last: Vec<u64> = kills.last.iter().map(|k| k.id).collect();
        assert_eq!((last, kills.more), (vec![19, 18, 17], 17));
    }

    #[test]
    fn only_what_is_shown_needs_a_picture() {
        let mut known: Vec<Dated> = (0..9).map(|i| at(1000, pilot(i))).collect();
        known.extend([at(1000, ship("Sabre", 2)), at(1000, Found::Spike)]);
        known.extend([at(1000, kill(1))]);
        let groups = groups(
            &known.iter().collect::<Vec<_>>(),
            &Standings::default(),
            &Flown::new(),
        );
        let item = |name| Picture::Item(eve_data::types().ship(name).unwrap().id);
        let mut named = named(&groups);
        named.sort_by_key(|p| format!("{p:?}"));
        let mut want: Vec<Picture> = (0..3).map(Picture::Pilot).collect();
        want.extend([item("Sabre"), item("Drake")]);
        want.sort_by_key(|p| format!("{p:?}"));
        assert_eq!(named, want);
    }

    #[test]
    fn friends_come_after_the_others() {
        use crate::standings::tests::{ana_and, FOE, FRIEND};
        // The friend was seen last.
        let known = [at(990, pilot(FOE)), at(1000, pilot(FRIEND))];
        let groups = groups(&known.iter().collect::<Vec<_>>(), &ana_and(), &Flown::new());
        let What::There(crowd) = &groups[0].what else {
            panic!("{groups:?}");
        };
        let ids: Vec<u64> = crowd.pilots.iter().map(|p| p.0).collect();
        assert_eq!(ids, [FOE, FRIEND]);

        let flies = |id, ship| Found::Pilot {
            id,
            name: "Pilot".into(),
            ship: eve_data::types().ship(ship).map(|t| t.id),
        };
        let known = [
            at(1000, flies(FRIEND, "Loki")),
            at(1000, ship("Loki", 2)),
            at(1000, flies(FRIEND, "Sabre")),
            at(1000, ship("Sabre", 1)),
            at(1000, ship("Onyx", 1)),
        ];
        let crowd = Crowd::of(known.iter().collect(), &ana_and());
        let ships: Vec<_> = (crowd.ships.iter())
            .map(|&(s, n, friends)| (ship_name(s).unwrap(), n, friends))
            .collect();
        // The friend's are on their rows: the others' aren't friends'.
        let theirs = crowd.pilots.iter().filter_map(|p| ship_name(p.2?.ship));
        assert_eq!(theirs.collect::<Vec<_>>(), ["Loki", "Sabre"]);
        assert_eq!(ships, [("Onyx", 1, false), ("Loki", 1, false)]);
    }

    #[test]
    fn who_was_there_before_is_shorter() {
        let mut known: Vec<Dated> = (0..5).map(|i| at(100, pilot(i))).collect();
        known.extend([at(100, ship("Sabre", 3)), at(100, ship("Loki", 2))]);
        known.push(at(1000, pilot(9)));
        let groups = groups(
            &known.iter().collect::<Vec<_>>(),
            &Standings::default(),
            &Flown::new(),
        );
        let What::There(before) = &groups[1].what else {
            panic!("{groups:?}");
        };
        assert!(before.pilots.is_empty());
        assert_eq!((before.more_pilots, before.more_ships), (5, 2));
        assert_eq!(before.ships.len(), 1);
    }

    #[test]
    fn older_and_cleared_things_say_so() {
        let cleared = Dated {
            cleared: Some(1000),
            ..at(700, pilot(1))
        };
        let known = [
            cleared,
            at(650, Found::Bubbles),
            at(400, Found::Ess),
            at(990, kill(1)),
        ];
        let groups = groups(
            &known.iter().collect::<Vec<_>>(),
            &Standings::default(),
            &Flown::new(),
        );
        let times: Vec<i64> = groups.iter().map(|g| g.time).collect();
        assert_eq!(times, [1000, 990, 650, 400]);
        assert!(matches!(groups[0].what, What::Clear(_)));
    }

    #[test]
    fn a_pilot_has_their_ship_and_a_hint_of_the_last() {
        use crate::intel::state::Flew;
        let sabre = eve_data::types().ship("Sabre").unwrap().id;
        let flying = |id| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: Some(sabre),
        };
        let known = [
            at(1000, flying(1)),
            at(1000, pilot(2)),
            at(1000, ship("Sabre", 2)),
        ];
        let loki = eve_data::types().ship("Loki").unwrap().id;
        let flown: Flown = [(
            2,
            Flew {
                ship: loki,
                time: 400,
                system: Some(0),
            },
        )]
        .into();
        let groups = groups(
            &known.iter().collect::<Vec<_>>(),
            &Standings::default(),
            &flown,
        );
        let What::There(crowd) = &groups[0].what else {
            panic!("{groups:?}");
        };
        let tied = Flies {
            ship: sabre,
            last_seen: None,
        };
        let hint = Flies {
            ship: loki,
            last_seen: Some((400, Some(0))),
        };
        let pilots: Vec<_> = crowd.pilots.iter().map(|p| (p.0, p.2)).collect();
        assert_eq!(pilots, [(1, Some(tied)), (2, Some(hint))]);
        // The other Sabre, and nothing of the hint.
        assert_eq!(crowd.ships, [(sabre, 1, false)]);
        let mut named = named(&groups);
        named.sort_by_key(|p| format!("{p:?}"));
        assert!(named.contains(&Picture::Item(loki)));
        // Cleared, a pilot is shown in nothing they're only said to fly.
        let mut gone = at(1000, pilot(2));
        gone.cleared = Some(1100);
        let cleared = super::groups(&[&gone], &Standings::default(), &flown);
        let What::Clear(crowd) = &cleared[0].what else {
            panic!("{cleared:?}");
        };
        assert_eq!(crowd.pilots[0].2, None);
    }
}
