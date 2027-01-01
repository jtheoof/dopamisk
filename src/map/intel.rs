//! Intel as the map shows it: how many hostiles each system has, how
//! long ago that was said, and what it was.

use crate::config::MapSettings;
use crate::eve_data::{types::Types, universe::Universe};
use crate::intel::state::{one_of_each_ship, Dated, Found, Known};
use crate::map::ships::{self, Ship};
use crate::standings::sides::Crowd;
use crate::standings::Standings;
use std::collections::HashMap;

/// What's known of a system now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intel {
    /// When the last of it was said, Unix time.
    pub time: i64,
    /// How many there are; nobody when nobody said, or it's clear.
    pub crowd: Crowd,
    /// They're all with me: nothing to look out for.
    pub only_friends: bool,
    /// How bad it is: as many hostiles, and more for a camp or a spike.
    pub danger: u32,
    /// Said to be clear.
    pub clear: bool,
    /// What it is, a line each, the most important first.
    pub lines: Vec<String>,
    /// The ships there, for the symbols around the system.
    pub ships: Vec<Ship>,
}

/// By the systems' index in the universe.
pub type Layer = HashMap<usize, Intel>;

/// What's known, for the map.
pub fn layer(known: &Known, data: &Universe, types: &Types, who: &Standings) -> Layer {
    (known.iter().filter(|(_, found)| !found.is_empty()))
        .map(|(&system, found)| (system, Intel::new(found, data, types, who)))
        .collect()
}

/// How recent intel is: the newest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Age {
    New,
    Recent,
    Old,
}

impl Age {
    /// Of what was said so many seconds ago.
    pub fn of(secs: i64) -> Age {
        match secs {
            ..NEW => Age::New,
            NEW..RECENT => Age::Recent,
            _ => Age::Old,
        }
    }
}

/// Intel is new for this long, in seconds. How long its popup stays is
/// a setting.
pub const NEW: i64 = 60;
const RECENT: i64 = 300;

/// How old a kill can be, in seconds, to begin an entry of the Intel
/// window's when it comes: whatever opens a popup is listed.
pub fn kills_begin_within(map: &MapSettings) -> i64 {
    match map.popups {
        true => NEW.max(map.popup_secs.into()),
        false => NEW,
    }
}

/// The most pilots named in a line.
const NAMES: usize = 3;
/// The most losses named.
const LOST: usize = 3;

impl Intel {
    /// Whether a wormhole is all there is: nobody was seen.
    pub fn is_only_a_wormhole(&self) -> bool {
        let quiet = !self.clear && self.crowd.said().is_none();
        quiet && matches!(&self.lines[..], [line] if line == "Wormhole")
    }

    pub fn new(found: &[Dated], data: &Universe, types: &Types, who: &Standings) -> Intel {
        let there = found.iter().filter(|d| d.cleared.is_none());
        let there = one_of_each_ship(there.map(|d| &d.found));
        let there: Vec<&Found> = there.iter().collect();
        let crowd = who.crowd(there.iter().copied());
        // What's as bad as more of them.
        let more = there.iter().map(|found| match found {
            Found::GateCamp => 3,
            Found::Spike => 10,
            _ => 0,
        });
        Intel {
            time: (found.iter().map(|d| d.cleared.unwrap_or(d.time)).max()).unwrap_or(0),
            crowd,
            only_friends: who.only_friends(there.iter().copied()),
            danger: crowd.hostiles + more.sum::<u32>(),
            clear: there.is_empty(),
            lines: lines(&there, data, types, who),
            ships: ships::around(&there, crowd, types, who),
        }
    }

    /// How many were `found`, and the rest in short: what can be cut off
    /// at the end comes last.
    pub fn summary(
        found: &[Dated],
        data: &Universe,
        types: &Types,
        who: &Standings,
    ) -> (Crowd, Vec<String>) {
        let there = one_of_each_ship(found.iter().map(|d| &d.found));
        let there: Vec<&Found> = there.iter().collect();
        let words = words(&there, data, types, who);
        let what = words.rest.into_iter().chain(words.lost);
        let what = what.chain(words.ships).chain(words.pilots);
        let crowd = who.crowd(there.iter().copied());
        (crowd, what.chain(words.no_visual).collect())
    }

    pub fn age(&self, now: i64) -> Age {
        Age::of(now - self.time)
    }

    /// Somebody who isn't a friend may still be there.
    pub fn is_fresh(&self, now: i64) -> bool {
        !self.clear && !self.only_friends && self.age(now) != Age::Old
    }
}

/// What's in a system, in words.
struct Words {
    /// Named, with how many more there are.
    pilots: Option<String>,
    /// How many there are, when nobody's named.
    crowd: Option<String>,
    ships: Option<String>,
    lost: Option<String>,
    rest: Vec<String>,
    /// Nobody was seen, though they're there.
    no_visual: Option<String>,
}

/// A line each, the most important first.
fn lines(there: &[&Found], data: &Universe, types: &Types, who: &Standings) -> Vec<String> {
    let Words {
        pilots,
        crowd,
        ships,
        lost,
        rest,
        no_visual,
    } = words(there, data, types, who);
    let who = pilots.or(crowd).into_iter().chain(ships);
    who.chain(rest).chain(no_visual).chain(lost).collect()
}

/// A line of no more characters than `most`: of a list as many as fit, and
/// how many more there are ("+4"). With `all`, and when it's no list of who or
/// what is there, it goes on in the next line instead.
pub fn fit(line: &str, most: usize, all: bool) -> Vec<String> {
    let long = |line: &str| line.chars().count() > most;
    if !long(line) {
        return vec![line.to_string()];
    }
    if all || line.ends_with(" lost") {
        let mut lines = vec![String::new()];
        for word in line.split_inclusive(", ") {
            let last = lines.last_mut().expect("there's always one");
            if !last.is_empty() && long(&format!("{last}{}", word.trim_end())) {
                lines.push(word.to_string());
            } else {
                last.push_str(word);
            }
        }
        return lines.iter().map(|l| l.trim_end().to_string()).collect();
    }
    let number = |said: &str| said.parse::<usize>().ok();
    let more = line.rsplit_once(" +");
    let more = more.and_then(|(list, n)| Some((list, number(n)?)));
    let (list, more) = more.unwrap_or((line, 0));
    let items: Vec<&str> = list.split(", ").collect();
    let count = |item: &&str| item.split_once(" × ").and_then(|(n, _)| number(n));
    let with = |shown: usize| {
        let rest = items[shown..].iter().map(|item| count(item).unwrap_or(1));
        let more = more + rest.sum::<usize>();
        let list = items[..shown].join(", ");
        match more {
            0 => list,
            more => format!("{list} +{more}"),
        }
    };
    // The first is there, however long.
    let shown = (1..=items.len()).rev().find(|&n| !long(&with(n)));
    vec![with(shown.unwrap_or(1))]
}

/// What's said of a friend, or of their ship, in a list.
pub fn friendly(name: &str, is_friend: bool) -> String {
    match is_friend {
        true => format!("{name} (friendly)"),
        false => name.to_string(),
    }
}

fn words(there: &[&Found], data: &Universe, types: &Types, who: &Standings) -> Words {
    let (mut pilots, mut others, mut ships) = (Vec::new(), 0, Vec::new());
    let (mut rest, mut lost, mut no_visual) = (Vec::new(), Vec::new(), None);
    let name = |id: u32| types.get(id).map_or("Unknown ship", |t| t.name.as_str());
    for found in there {
        match found {
            Found::Pilot { id, name, .. } => pilots.push((who.is_friend(*id), name.as_str())),
            Found::Others(n) => others += n,
            Found::Ship { ship, count } => {
                let name = name(*ship);
                let count = (*count).max(1);
                let theirs = who.whose(there.iter().copied(), *ship, count).friends;
                let said = match count {
                    1 => name.to_string(),
                    n => format!("{n} × {name}"),
                };
                ships.push((theirs == count, friendly(&said, theirs == count)));
            }
            Found::Gate { to, ansiblex } => {
                let what = if *ansiblex { "Ansiblex" } else { "gate" };
                rest.push(format!("On the {} {what}", data.systems[*to].name));
            }
            Found::NoVisual => no_visual = Some("No visual".into()),
            Found::Wormhole => rest.push("Wormhole".into()),
            Found::Spike => rest.push("Spike".into()),
            Found::Ess => rest.push("ESS".into()),
            Found::Skyhook => rest.push("Skyhook".into()),
            Found::GateCamp => rest.push("Gate camp".into()),
            Found::CombatProbes => rest.push("Combat probes".into()),
            Found::Bubbles => rest.push("Bubbles".into()),
            Found::Kill {
                lost: ship, victim, ..
            } => {
                let friend = victim.as_ref().is_some_and(|(id, _)| who.is_friend(*id));
                lost.push(friendly(name(*ship), friend));
            }
        }
    }
    // Friends last.
    pilots.sort_by_key(|(friend, _)| *friend);
    ships.sort_by_key(|(friend, _)| *friend);
    let unnamed = others as usize + pilots.len().saturating_sub(NAMES);
    let named = pilots
        .iter()
        .take(NAMES)
        .map(|&(friend, name)| friendly(name, friend))
        .collect::<Vec<_>>()
        .join(", ");
    let (pilots, crowd) = match (named.is_empty(), unnamed) {
        (true, 0) => (None, None),
        (true, 1) => (None, Some("1 hostile".into())),
        (true, n) => (None, Some(format!("{n} hostiles"))),
        (false, 0) => (Some(named), None),
        (false, n) => (Some(format!("{named} +{n}")), None),
    };
    let lost = match lost.len() {
        0 => None,
        n @ 1..=LOST => Some(format!("{} lost", lost[..n].join(", "))),
        n => Some(format!(
            "{} and {} more lost",
            lost[..LOST].join(", "),
            n - LOST
        )),
    };
    Words {
        pilots,
        crowd,
        ships: (!ships.is_empty()).then(|| {
            let ships: Vec<String> = ships.into_iter().map(|(_, said)| said).collect();
            ships.join(", ")
        }),
        lost,
        rest,
        no_visual,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kill_that_opens_a_popup_is_listed() {
        let within = |popups, popup_secs| {
            kills_begin_within(&MapSettings {
                popups,
                popup_secs,
                ..MapSettings::default()
            })
        };
        assert_eq!(within(true, 300), 300);
        assert_eq!([within(true, 15), within(false, 300)], [NEW; 2]);
    }

    #[test]
    fn says_what_is_there() {
        let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
        let dated = |time, found, cleared| Dated {
            cleared,
            ..Dated::new(time, found)
        };
        let sabre = types.ship("Sabre").unwrap().id;
        let pilot = |id: u64| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let kill = |id| Found::Kill {
            id,
            lost: sabre,
            victim: None,
        };
        let gate = Found::Gate {
            to: data.find("Jita").unwrap(),
            ansiblex: false,
        };
        let ships = Found::Ship {
            ship: sabre,
            count: 2,
        };
        let known = Known::from([
            (
                1,
                vec![
                    dated(10, pilot(1), None),
                    dated(20, Found::Others(3), None),
                    dated(15, ships, None),
                    dated(12, gate, None),
                ],
            ),
            (2, vec![dated(10, pilot(2), Some(30))]),
            (3, (0..7).map(|i| dated(5, pilot(i), None)).collect()),
            (4, vec![]),
            (
                5,
                vec![dated(5, Found::Spike, None), dated(6, kill(1), None)],
            ),
            (6, (0..5).map(|i| dated(5, kill(i), None)).collect()),
        ]);
        let layer = layer(&known, data, types, &Standings::default());
        assert_eq!(layer.len(), 5);
        // Nobody counted them.
        let spike = &layer[&5];
        assert_eq!((spike.crowd.hostiles, spike.danger), (0, 10));
        assert_eq!(spike.lines, ["Spike", "Sabre lost"]);
        assert_eq!(layer[&6].lines, ["Sabre, Sabre, Sabre and 2 more lost"]);
        let first = &layer[&1];
        assert_eq!(
            (first.time, first.crowd.hostiles, first.clear),
            (20, 4, false)
        );
        assert_eq!(first.danger, 4);
        assert_eq!(first.lines, ["Pilot 1 +3", "2 × Sabre", "On the Jita gate"]);
        let clear = &layer[&2];
        assert_eq!(
            (clear.time, clear.crowd.hostiles, clear.clear),
            (30, 0, true)
        );
        assert!(clear.lines.is_empty());
        assert!(layer[&3].lines[0].ends_with("Pilot 2 +4"));
    }

    #[test]
    fn says_who_is_a_friend() {
        use crate::standings::tests::{ana_and, FOE, FRIEND};
        let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
        let sabre = types.ship("Sabre").unwrap().id;
        let pilot = |id, ship| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship,
        };
        let ship = Found::Ship {
            ship: sabre,
            count: 1,
        };
        let said = |found: Vec<Found>| {
            let dated = found.into_iter().map(|found| Dated::new(5, found));
            Intel::new(&dated.collect::<Vec<_>>(), data, types, &ana_and())
        };
        let both = said(vec![
            pilot(FRIEND, Some(sabre)),
            pilot(FOE, None),
            ship.clone(),
        ]);
        let friends = ["Pilot 20, Pilot 10 (friendly)", "Sabre (friendly)"];
        assert_eq!(both.lines, friends);
        assert_eq!((both.danger, both.only_friends), (1, false));
        assert!(both.is_fresh(5));
        let ships: Vec<bool> = both.ships.iter().map(|s| s.friend).collect();
        assert_eq!(ships, [false, true]);
        let only = said(vec![pilot(FRIEND, Some(sabre)), ship]);
        assert!(only.only_friends && !only.is_fresh(5) && only.danger == 0);
    }

    #[test]
    fn ages() {
        let intel = Intel {
            time: 1000,
            crowd: Crowd::default(),
            only_friends: false,
            danger: 1,
            clear: false,
            lines: vec![],
            ships: vec![],
        };
        let ages = [1000, 1059, 1060, 1299, 1300, 9999].map(|now| intel.age(now));
        use Age::*;
        assert_eq!(ages, [New, New, Recent, Recent, Old, Old]);
        // A clock a little behind.
        assert_eq!(intel.age(990), New);
    }

    #[test]
    fn a_long_list_says_how_many_more_there_are() {
        let ships = "Loki, Sabre, Drake, Tengu, Ishtar, Heron, Stiletto, Hulk, Orca, Skiff";
        let cut = fit(ships, 40, false);
        assert_eq!(cut, ["Loki, Sabre, Drake, Tengu, Ishtar +5"]);
        // Of the same ship they all count, and so do those not named.
        let of_one = "Loki, 3 × Sabre, 4 × Stiletto, 2 × Ishtar";
        assert_eq!(fit(of_one, 30, false), ["Loki, 3 × Sabre +6"]);
        let pilots = "Rook Mockup, Vex Placeholder, Odo Example +6";
        assert_eq!(fit(pilots, 40, false), ["Rook Mockup, Vex Placeholder +7"]);
        // Pointed at, all of them, over more lines.
        let all = fit(ships, 40, true);
        assert!(all.len() == 2 && all.iter().all(|line| line.chars().count() <= 40));
        assert_eq!(all.join(" "), ships);
        assert_eq!(fit("Loki, Sabre", 40, false), ["Loki, Sabre"]);
        let lost = "Stiletto, Retribution, Hyperion, and 2 more lost";
        assert_eq!(fit(lost, 40, false).join(" "), lost);
    }
}
