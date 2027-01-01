//! What Copy Intel puts on the clipboard, for the player to paste in an intel
//! channel: who was seen in Local or on grid, as a line like players write
//! them, with two spaces between things. Readers such as `crate::intel::read`
//! know those for the end of a link.
//!
//! Only the pilots' names are strangers' text. EVE confirmed them, and the
//! notification has them tidied: nothing in them is hidden, or two spaces.

use super::{Notification, Origin};
use crate::eve_data;
use crate::intel::state::Found;
use crate::standings::Standings;

/// The most pilots named: the rest is a number.
const NAMES: usize = 5;
const BETWEEN: &str = "  ";

/// The line for `note`, if it's of somebody seen in Local or on grid. None for
/// only friends or only rats.
pub fn line(note: &Notification, who: &Standings) -> Option<String> {
    let nobody = match note.origin {
        Origin::Local => |n: u32| match n {
            1 => "1 hostile".to_string(),
            n => format!("{n} hostiles"),
        },
        Origin::Grid => |n: u32| format!("{n} on grid"),
        _ => return None,
    };
    let system = note.system?;
    let mut systems = eve_data::universe().systems.iter();
    let system = systems.find(|s| s.id == system)?.name.clone();

    let own = note.own.as_ref().map(|own| own.character.as_str());
    let (mut named, mut unnamed, mut ours) = (Vec::new(), 0, 0);
    for found in &note.found {
        match found {
            Found::Pilot { id, name, .. } if who.is_friend(*id) || own == Some(name) => ours += 1,
            Found::Pilot { name, ship, .. } => named.push((name, ship)),
            Found::Others(n) => unnamed += n,
            _ => {}
        }
    }
    let mut line = vec![system];
    if named.is_empty() {
        let count = note.on_grid.map_or(unnamed, |all| all.saturating_sub(ours));
        line.extend((count > 0).then(|| nobody(count)));
    } else {
        for (name, ship) in named.iter().take(NAMES) {
            let ship = ship.and_then(|ship| eve_data::types().get(ship));
            line.push(name.to_string());
            line.extend(ship.map(|s| s.name.clone()));
        }
        // Not what couldn't be read on the overview: "+1" says a hostile, and
        // that may be a rat.
        let more = unnamed + named.len().saturating_sub(NAMES) as u32;
        line.extend((more > 0).then(|| format!("+{more}")));
    }
    (line.len() > 1).then(|| line.join(BETWEEN))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::{Activity, Pilot};
    use crate::eve_data::{types, universe};
    use crate::intel::read::{read, Names};
    use crate::intel::state::Sense;
    use crate::notifications::Own;

    fn pilot(id: u64, name: &str, ship: Option<&str>) -> Found {
        Found::Pilot {
            id,
            name: name.into(),
            ship: ship.map(|s| types().ship(s).unwrap().id),
        }
    }

    fn note(origin: Origin, found: Vec<Found>, on_grid: Option<u32>) -> Notification {
        let system = universe().find("HED-GP").unwrap();
        Notification {
            system: Some(universe().systems[system].id),
            own: Some(Own {
                character: "Mia Hart".into(),
                danger: true,
            }),
            found,
            on_grid,
            ..Notification::new(0, origin, "")
        }
    }

    fn copied(origin: Origin, found: Vec<Found>, on_grid: Option<u32>) -> Option<String> {
        line(&note(origin, found, on_grid), &Standings::default())
    }

    #[test]
    fn who_is_there_as_players_write_it() {
        let says = |found, wanted: &str| {
            assert_eq!(copied(Origin::Local, found, None).as_deref(), Some(wanted));
        };
        says(vec![Found::Others(1)], "HED-GP  1 hostile");
        says(vec![Found::Others(3)], "HED-GP  3 hostiles");
        let two = || vec![pilot(1, "Jane Example", None), pilot(2, "Ana Prime", None)];
        says(two(), "HED-GP  Jane Example  Ana Prime");
        let more = [two(), vec![Found::Others(1)]].concat();
        says(more, "HED-GP  Jane Example  Ana Prime  +1");
        let many = (1..=7).map(|i| pilot(i, &format!("Pilot {i}"), None));
        let many = many.chain([Found::Others(2)]).collect();
        let five = "HED-GP  Pilot 1  Pilot 2  Pilot 3  Pilot 4  Pilot 5  +4";
        says(many, five);
        // One of mine isn't a hostile.
        says(
            [two(), vec![pilot(3, "Mia Hart", None)]].concat(),
            "HED-GP  Jane Example  Ana Prime",
        );
    }

    #[test]
    fn on_grid_nobody_is_called_a_hostile() {
        let says = |found, on_grid| copied(Origin::Grid, found, Some(on_grid));
        assert_eq!(says(vec![], 2).as_deref(), Some("HED-GP  2 on grid"));
        // Only rats, or only mine.
        assert_eq!(says(vec![], 0), None);
        assert_eq!(says(vec![pilot(3, "Mia Hart", None)], 1), None);
        let flown = vec![
            pilot(1, "Jane Example", Some("Loki")),
            pilot(2, "Ana Prime", Some("Sabre")),
            Found::Ship {
                ship: types().ship("Loki").unwrap().id,
                count: 1,
            },
        ];
        let wanted = "HED-GP  Jane Example  Loki  Ana Prime  Sabre";
        assert_eq!(says(flown.clone(), 2).as_deref(), Some(wanted));
        // A third one that couldn't be read isn't said to be a hostile.
        assert_eq!(says(flown, 3).as_deref(), Some(wanted));
    }

    #[test]
    fn what_is_copied_can_be_read() {
        let who = [(1, "Jane Example"), (2, "Ana Prime")];
        let names: Names = (who.iter())
            .map(|&(id, name)| {
                let pilot = Pilot {
                    id,
                    name: name.into(),
                    activity: Activity::Active,
                };
                (name.to_string(), Some(pilot))
            })
            .collect();
        let found = vec![
            pilot(1, "Jane Example", Some("Loki")),
            pilot(2, "Ana Prime", None),
            Found::Others(120),
        ];
        let line = copied(Origin::Local, found, None).unwrap();
        let sense = Sense::of(&read(&line, &["Catch".into()], &names));
        assert_eq!(sense.systems, [universe().find("HED-GP").unwrap()]);
        assert!(sense.found.contains(&Found::Others(120)));
        let pilots = sense.found.iter();
        let pilots = pilots.filter(|f| matches!(f, Found::Pilot { .. }));
        assert_eq!(pilots.count(), 2);
    }

    #[test]
    fn only_who_was_seen_is_passed_on() {
        for origin in [Origin::Intel, Origin::Website, Origin::Kill, Origin::Game] {
            assert_eq!(copied(origin, vec![Found::Others(3)], None), None);
        }
    }
}
