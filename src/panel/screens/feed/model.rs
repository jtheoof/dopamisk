//! What the Feed's first tab says: a row per system with something known of it,
//! short enough for a line or two however many were on a kill.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use crate::clock::ago;
use crate::config::IntelFeed;
use crate::eve_data::{self, universe::Space};
use crate::intel::range::Range;
use crate::intel::state::{Dated, Found, Known};
use crate::panel::screens::intel_rows::ship_name;
use crate::panel::screens::intel_search::Flying;
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// The most of each shown in a row: the rest is counted.
const PILOTS: usize = 3;
const SHIPS: usize = 3;
const KILLS: usize = 3;
/// And of those who were there before, with others there since.
const OLDER_PILOTS: usize = 1;
const OLDER_SHIPS: usize = 1;
/// What's known within this long, in seconds, goes together: what's
/// older says how old it is.
const TOGETHER: i64 = 60;

/// What's known of a system.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub system: usize,
    /// From the nearest character, if one can get there.
    pub jumps: Option<u32>,
    /// The newest first. There's always one.
    pub groups: Vec<Group>,
}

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
    /// By ID and name, the last seen first, and friends last.
    pub pilots: Vec<(u64, String)>,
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

/// What's asked of the feed.
pub struct Asked<'a> {
    pub options: &'a IntelFeed,
    /// Lowercase.
    pub term: &'a str,
    /// Who flies for it.
    pub flying: &'a Flying,
    pub jumps: &'a HashMap<usize, u32>,
    pub range: &'a Range,
    pub who: &'a Standings,
}

/// The rows to show, in order.
pub fn rows(known: &Known, asked: &Asked) -> Vec<Row> {
    let mut rows: Vec<Row> = searched(known, asked)
        .filter_map(|(system, shown)| {
            if !matches(system, &shown, asked) {
                return None;
            }
            let groups = groups(&shown, asked.who);
            let jumps = asked.jumps.get(&system).copied();
            (!groups.is_empty()).then_some(Row {
                system,
                jumps,
                groups,
            })
        })
        .collect();
    let far = |row: &Row| row.jumps.unwrap_or(u32::MAX);
    if asked.options.nearest_first {
        rows.sort_by_key(|row| (far(row), Reverse(row.time())));
    } else {
        rows.sort_by_key(|row| (Reverse(row.time()), far(row)));
    }
    rows
}

/// What's known of each system that's asked for, whatever is searched for.
fn searched<'a>(
    known: &'a Known,
    asked: &'a Asked,
) -> impl Iterator<Item = (usize, Vec<&'a Dated>)> {
    let there = known.iter().filter(|(&system, _)| {
        asked.range.has(system, asked.jumps) && in_space(system, asked.options)
    });
    there.map(|(&system, known)| {
        let shown = known.iter().filter(|d| is_shown(&d.found, asked.options));
        (system, shown.collect())
    })
}

/// The pilots among it, the last seen first.
pub fn pilots(known: &Known, asked: &Asked) -> Vec<u64> {
    let all = searched(known, asked).flat_map(|(_, shown)| shown);
    let mut pilots: Vec<(i64, u64)> = all
        .filter_map(|d| match &d.found {
            Found::Pilot { id, .. } => Some((d.time, *id)),
            Found::Kill { victim, .. } => Some((d.time, victim.as_ref()?.0)),
            _ => None,
        })
        .collect();
    pilots.sort_unstable_by_key(|(time, _)| Reverse(*time));
    pilots.into_iter().map(|(_, id)| id).collect()
}

fn in_space(system: usize, options: &IntelFeed) -> bool {
    let universe = eve_data::universe();
    let region = universe.region(universe.systems[system].region);
    match region.map(|r| r.space()) {
        Some(Space::Wormhole) => options.show_wormholes,
        Some(Space::Abyssal) => options.show_abyssal,
        Some(Space::Known) | None => options.show_known_space,
    }
}

fn is_shown(found: &Found, options: &IntelFeed) -> bool {
    use Found::*;
    match found {
        Pilot { .. } | Others(_) | Ship { .. } | Gate { .. } | NoVisual => options.show_pilots,
        Kill { .. } => options.show_kills,
        _ => options.show_other,
    }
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

fn matches(system: usize, known: &[&Dated], asked: &Asked) -> bool {
    let (term, flying) = (asked.term, asked.flying);
    if term.is_empty() {
        return true;
    }
    let has = |text: &str| text.to_lowercase().contains(term);
    let universe = eve_data::universe();
    let at = &universe.systems[system];
    has(&at.name)
        || universe.region(at.region).is_some_and(|r| has(&r.name))
        || known.iter().any(|d| {
            (d.cleared.is_some() && has("clear"))
                || word(&d.found).is_some_and(has)
                || match &d.found {
                    Found::Pilot { id, name, .. } => has(name) || flying.has(*id),
                    Found::Ship { ship, .. } => ship_name(*ship).is_some_and(has),
                    Found::Gate { to, .. } => has(&universe.systems[*to].name),
                    Found::Kill { lost, victim, .. } => {
                        has("kill")
                            || has(lost_name(*lost))
                            || victim
                                .as_ref()
                                .is_some_and(|v| has(&v.1) || flying.has(v.0))
                    }
                    _ => false,
                }
        })
}

/// What's there by how recent it is, the kills and what's gone: four at
/// most.
fn groups(known: &[&Dated], who: &Standings) -> Vec<Group> {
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
        let what = what(crowd);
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
                Found::Pilot { id, name, .. } => crowd.pilots.push((*id, name.clone())),
                Found::Others(n) => crowd.more_pilots += n,
                Found::Ship { ship, count } => *ships.entry(*ship).or_default() += count,
                other => crowd.other.push(other.clone()),
            }
        }
        let side = |(ship, count): (u32, u32)| {
            let whose = who.whose(all.iter().map(|d| &d.found), ship, count);
            (ship, count, whose.friends == count)
        };
        crowd.ships = ships.into_iter().map(side).collect();
        (crowd.ships).sort_by_key(|&(_, count, friends)| (friends, Reverse(count)));
        crowd.keep_ships(SHIPS);
        crowd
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

impl Row {
    /// When something was last said of it.
    pub fn time(&self) -> i64 {
        self.groups.iter().map(|g| g.time).max().unwrap_or(0)
    }

    /// The pilots and ships it shows, for their pictures.
    pub fn named(&self) -> Vec<Picture> {
        let crowd = |crowd: &Crowd| -> Vec<Picture> {
            let pilots = crowd.pilots.iter().map(|(id, _)| Picture::Pilot(*id));
            let ships = crowd.ships.iter().map(|(ship, ..)| Picture::Item(*ship));
            pilots.chain(ships).collect()
        };
        let named = self.groups.iter().flat_map(|group| match &group.what {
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

    /// Whether a group says how old it is, being older than its row.
    pub fn is_older(&self, group: &Group) -> bool {
        self.time() - group.time >= TOGETHER
    }

    /// The ages it shows.
    pub fn ages(&self, now: i64) -> Vec<String> {
        let older = self.groups.iter().filter(|g| self.is_older(g));
        let times = [self.time()].into_iter().chain(older.map(|g| g.time));
        times.map(|time| ago(now - time)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Near};

    fn at(time: i64, found: Found) -> Dated {
        Dated {
            time,
            found,
            cleared: None,
        }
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

    fn system(name: &str) -> usize {
        eve_data::universe().find(name).unwrap()
    }

    fn names(known: &Known, options: &IntelFeed, term: &str) -> Vec<String> {
        let universe = eve_data::universe();
        let mut config = Config::build_default(1920, 1080);
        config.intel.feed = options.clone();
        let range = Range::new(&config, &[("Scout".into(), system("Jita"))]);
        let asked = Asked {
            who: &Standings::default(),
            options,
            term,
            flying: &Flying::of([1, 9].into_iter().filter(|_| term == "federation")),
            jumps: &universe.jumps([system("Jita")], u32::MAX),
            range: &range,
        };
        let rows = rows(known, &asked);
        (rows.iter())
            .map(|r| universe.systems[r.system].name.clone())
            .collect()
    }

    #[test]
    fn shows_what_is_asked() {
        let known = Known::from([
            (system("Perimeter"), vec![at(100, pilot(1))]),
            (system("Jita"), vec![at(90, Found::Spike)]),
            (system("Amarr"), vec![at(120, ship("Sabre", 2))]),
            (system("J105443"), vec![at(80, kill(7))]),
        ]);
        let near = IntelFeed::default();
        assert_eq!(names(&known, &near, ""), ["Perimeter", "Jita"]);
        let all = IntelFeed {
            near: Near::Everywhere,
            ..near.clone()
        };
        let everything = ["Amarr", "Perimeter", "Jita", "J105443"];
        assert_eq!(names(&known, &all, ""), everything);
        let nearest = IntelFeed {
            nearest_first: true,
            ..all.clone()
        };
        let by_jumps = ["Jita", "Perimeter", "Amarr", "J105443"];
        assert_eq!(names(&known, &nearest, ""), by_jumps);
        let regions = IntelFeed {
            near: Near::Regions,
            ..near.clone()
        };
        assert_eq!(names(&known, &regions, ""), ["Perimeter", "Jita"]);

        for (term, found) in [
            ("sabre", "Amarr"),
            ("spike", "Jita"),
            ("pilot 1", "Perimeter"),
            ("victim", "J105443"),
            ("domain", "Amarr"),
        ] {
            assert_eq!(names(&known, &all, term), [found], "{term}");
        }
        // A pilot who flies for it, and one who did when they died.
        assert_eq!(names(&known, &all, "federation"), ["Perimeter", "J105443"]);
        let only = |set: fn(&mut IntelFeed)| {
            let mut options = all.clone();
            (options.show_pilots, options.show_kills, options.show_other) = (false, false, false);
            set(&mut options);
            names(&known, &options, "")
        };
        assert_eq!(only(|o| o.show_pilots = true), ["Amarr", "Perimeter"]);
        assert_eq!(only(|o| o.show_kills = true), ["J105443"]);
        assert_eq!(only(|o| o.show_other = true), ["Jita"]);
        let mut known_space = all.clone();
        known_space.show_wormholes = false;
        assert_eq!(names(&known, &known_space, ""), everything[..3]);
        assert!(names(&Known::new(), &all, "").is_empty());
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
        let groups = groups(&known.iter().collect::<Vec<_>>(), &Standings::default());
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
        let row = Row {
            system: 0,
            jumps: None,
            groups: groups(&known.iter().collect::<Vec<_>>(), &Standings::default()),
        };
        let item = |name| Picture::Item(eve_data::types().ship(name).unwrap().id);
        let mut named = row.named();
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
        let groups = groups(&known.iter().collect::<Vec<_>>(), &ana_and());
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
        assert_eq!(
            ships,
            [("Loki", 2, false), ("Onyx", 1, false), ("Sabre", 1, true)]
        );
    }

    #[test]
    fn who_was_there_before_is_shorter() {
        let mut known: Vec<Dated> = (0..5).map(|i| at(100, pilot(i))).collect();
        known.extend([at(100, ship("Sabre", 3)), at(100, ship("Loki", 2))]);
        known.push(at(1000, pilot(9)));
        let groups = groups(&known.iter().collect::<Vec<_>>(), &Standings::default());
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
        let row = Row {
            system: 0,
            jumps: None,
            groups: groups(&known.iter().collect::<Vec<_>>(), &Standings::default()),
        };
        let times: Vec<i64> = row.groups.iter().map(|g| g.time).collect();
        assert_eq!(times, [1000, 990, 650, 400]);
        assert!(matches!(row.groups[0].what, What::Clear(_)));
        assert_eq!(row.time(), 1000);
        assert_eq!(row.ages(1030), ["30s", "6m", "10m"]);
    }
}
