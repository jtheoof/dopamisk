//! What to say of those seen in Local or on grid.

use super::{Notification, Origin, Own};
use crate::eve_data;
use crate::intel::state::Found;
use crate::local_scan::grid_alerts::words;
use crate::local_scan::who::{Report, Sighting, Told};
use crate::local_scan::Watch;

/// The fact that says what's there beside pilots: "3 rats".
pub const ALSO: &str = "Also There";

/// A notification about that, with where it is.
fn about(told: &Told) -> Notification {
    let by = &told.seen_by;
    let (origin, place) = match told.watch {
        Watch::Local => (Origin::Local, "In Local".to_string()),
        Watch::Grid => (Origin::Grid, format!("On grid with {by}")),
    };
    Notification {
        // The title says it where the system isn't known.
        place: told.known_system.then_some(place),
        system: told.system(),
        because: told.because.clone(),
        own: Some(Own {
            character: by.clone(),
            danger: true,
        }),
        ..Notification::new(told.time, origin, "")
    }
}

/// After how many, or who.
fn there(told: &Told) -> String {
    let by = &told.seen_by;
    match (told.known_system, told.watch) {
        (true, _) => format!("in {}", told.place),
        (false, Watch::Local) => format!("in {by}'s Local"),
        (false, Watch::Grid) => format!("on {by}'s grid"),
    }
}

/// How many there are, before it's known who.
pub fn counted(told: &Told) -> Notification {
    let mut note = Notification {
        title: format!("{} {}", told.what, there(told)),
        ..about(told)
    };
    match told.watch {
        Watch::Local => note.found = vec![Found::Others(told.count)],
        // Ships, rats or anything: what they are is said in words.
        Watch::Grid => {
            note.text.clone_from(&told.what);
            note.on_grid = Some(told.count.saturating_sub(told.rats));
        }
    }
    note.tidied()
}

/// Who they are, as far as it's known.
pub fn note(report: &Report) -> Notification {
    let Report { told, seen, .. } = report;
    let there = there(told);
    let all = seen.len() as u32 + report.others;
    // What else there is: rats, and what couldn't be read among them.
    let unread = match report.rats {
        0 => 0,
        rats => told.count.saturating_sub(all + rats),
    };
    let beside = words(0, unread, report.rats);
    let on_grid = (told.watch == Watch::Grid).then_some(all + unread);
    if all == 0 || (told.watch == Watch::Grid && !told.names) {
        let pilots = words(all, 0, 0);
        let text = [pilots, beside].into_iter().filter(|w| !w.is_empty());
        let text = text.collect::<Vec<_>>().join(", ");
        return Notification {
            title: format!("{text} {there}"),
            text,
            on_grid,
            ..about(told)
        }
        .tidied();
    }
    let mut title = match (&seen[..], all - seen.len() as u32) {
        ([one], 0) => one.name.clone(),
        ([first, ..], _) => format!("{} and {} more", first.name, all - 1),
        ([], _) => words(all, 0, 0),
    };
    let mut facts = Vec::new();
    if !beside.is_empty() {
        title = format!("{title}, {beside}");
        facts.push((ALSO, beside));
    }
    let title = format!("{title} {there}");
    let text = match told.watch {
        Watch::Local => {
            let more = (report.others > 0).then(|| format!("{} more", report.others));
            let names = seen.iter().map(|s| s.name.clone());
            names.chain(more).collect::<Vec<_>>().join(", ")
        }
        Watch::Grid => who_flies_what(report),
    };
    let pilot = |s: &Sighting| Found::Pilot {
        id: s.pilot,
        name: s.name.clone(),
        ship: s.ship,
    };
    let mut found: Vec<Found> = seen.iter().map(pilot).collect();
    if report.others > 0 {
        found.push(Found::Others(report.others));
    }
    for ship in seen
        .iter()
        .filter_map(|s| s.ship)
        .chain(report.ships.iter().copied())
    {
        let same = found.iter_mut().find_map(|f| match f {
            Found::Ship { ship: s, count } if *s == ship => Some(count),
            _ => None,
        });
        match same {
            Some(count) => *count += 1,
            None => found.push(Found::Ship { ship, count: 1 }),
        }
    }
    // Who came is why it's here, when others were there before.
    let is_news = seen.iter().any(|s| !s.is_new);
    let new = seen.iter().filter(|s| is_news && s.is_new);
    Notification {
        title,
        text,
        asked: new.map(pilot).collect(),
        found,
        facts,
        on_grid,
        ..about(told)
    }
    .tidied()
}

/// "Loki: Jane Example, Ana; Sabre: somebody", the biggest first, as the
/// rows have them.
fn who_flies_what(report: &Report) -> String {
    let flown = report.seen.iter().filter_map(|s| Some((s.ship?, &*s.name)));
    let unnamed = report.ships.iter().map(|&ship| (ship, "somebody"));
    let mut ships: Vec<(u32, Vec<&str>)> = Vec::new();
    for (ship, name) in flown.chain(unnamed) {
        match ships.iter_mut().find(|(s, _)| *s == ship) {
            Some((_, names)) => names.push(name),
            None => ships.push((ship, vec![name])),
        }
    }
    let mass = |id| eve_data::types().get(id).map_or(0, |t| t.mass as u64);
    ships.sort_by_key(|(id, _)| std::cmp::Reverse(mass(*id)));
    let each = ships.into_iter();
    let each = each.filter_map(|(id, names)| Some(format!("{}: {}", ship(id)?, names.join(", "))));
    each.collect::<Vec<_>>().join("; ")
}

fn ship(id: u32) -> Option<&'static str> {
    Some(eve_data::types().get(id)?.name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;
    use crate::local_scan::who::Sure;
    use crate::notifications::card::card;

    fn report(watch: Watch, seen: &[(&str, bool)], others: u32) -> Report {
        let sabre = types().ship("Sabre").unwrap().id;
        let seen = seen.iter().enumerate().map(|(i, (name, is_new))| Sighting {
            pilot: i as u64 + 1,
            name: name.to_string(),
            ship: (watch == Watch::Grid).then_some(sabre),
            sure: Sure::Name,
            is_new: *is_new,
        });
        Report {
            told: Told {
                alert: 1,
                watch,
                place: "Jita".into(),
                known_system: true,
                seen_by: "Mia".into(),
                time: 100,
                count: 3,
                what: "3 hostiles".into(),
                rats: 0,
                names: true,
                because: vec!["When a hostile shows up in Local".into()],
                grows: false,
                held_back: false,
                card: true,
                desktop: false,
                urgency: crate::notify::Urgency::Critical,
            },
            seen: seen.collect(),
            ships: Vec::new(),
            others,
            rats: 0,
            is_last: false,
        }
    }

    #[test]
    fn how_many_there_are_at_first() {
        let mut told = report(Watch::Local, &[], 0).told;
        let note = counted(&told);
        assert_eq!(note.title, "3 hostiles in Jita");
        assert_eq!(note.because, ["When a hostile shows up in Local"]);
        let drawn = card(&note, false, &Default::default(), |_| None).unwrap();
        assert_eq!((drawn.popup.crowd.hostiles, drawn.popup.rows.len()), (3, 0));
        (told.known_system, told.place) = (false, "Mia".into());
        let note = counted(&told);
        assert_eq!(note.title, "3 hostiles in Mia's Local");
        assert!(
            note.place.is_none() && card(&note, false, &Default::default(), |_| None).is_none()
        );
        // On the overview they may be rats.
        let mut told = report(Watch::Grid, &[], 0).told;
        told.what = "2 entries on Combat".into();
        let note = counted(&told);
        assert_eq!(note.title, "2 entries on Combat in Jita");
        let drawn = card(&note, false, &Default::default(), |_| None).unwrap();
        assert_eq!(drawn.says.as_deref(), Some("2 entries on Combat"));
        assert_eq!((drawn.popup.crowd.hostiles, drawn.popup.rows.len()), (0, 0));
    }

    #[test]
    fn who_is_in_local() {
        let note = super::note(&report(Watch::Local, &[("Jane", true), ("Ana", false)], 12));
        assert_eq!(note.title, "Jane and 13 more in Jita");
        assert_eq!(note.text, "Jane, Ana, 12 more");
        assert_eq!(note.place.as_deref(), Some("In Local"));
        assert_eq!(note.system, Some(30_000_142));
        // Jane is the one who came.
        assert!(matches!(&note.asked[..], [Found::Pilot { id: 1, .. }]));
        let card = card(&note, false, &Default::default(), |_| None).unwrap();
        assert_eq!(card.popup.crowd.hostiles, 14);
        let one = super::note(&report(Watch::Local, &[("Jane", true)], 0));
        assert_eq!((one.title.as_str(), one.asked.len()), ("Jane in Jita", 0));
    }

    #[test]
    fn rats_are_told_from_pilots() {
        let says = |report: &Report| {
            let note = super::note(report);
            let card = card(&note, false, &Default::default(), |_| None).unwrap();
            let also = note.facts.iter().find(|(what, _)| *what == ALSO);
            (note.title, card.says, also.map(|(_, says)| says.clone()))
        };
        let words = |title: &str, says: Option<&str>, also: Option<&str>| {
            (
                title.to_string(),
                says.map(Into::into),
                also.map(Into::into),
            )
        };
        let mut only = report(Watch::Grid, &[], 0);
        only.rats = 3;
        assert_eq!(says(&only), words("3 rats in Jita", Some("3 rats"), None));
        // One of them can't be read.
        only.rats = 2;
        let unread = "1 entry, 2 rats";
        assert_eq!(
            says(&only),
            words("1 entry, 2 rats in Jita", Some(unread), None)
        );
        let mut both = report(Watch::Grid, &[("Jane", true)], 0);
        both.rats = 2;
        assert_eq!(
            says(&both),
            words("Jane, 2 rats in Jita", None, Some("2 rats"))
        );
        // Without looking anybody up.
        let mut unnamed = report(Watch::Grid, &[], 1);
        (unnamed.rats, unnamed.told.names) = (2, false);
        let (counted, title) = ("1 pilot, 2 rats", "1 pilot, 2 rats in Jita");
        assert_eq!(says(&unnamed), words(title, Some(counted), None));
        // They aren't passed on.
        let who = Default::default();
        let copied = |note: &Notification| crate::notifications::copied::line(note, &who);
        let passed_on = |report: &Report| copied(&super::note(report));
        assert_eq!(passed_on(&unnamed).as_deref(), Some("Jita  1 on grid"));
        assert_eq!(passed_on(&both).as_deref(), Some("Jita  Jane  Sabre"));
        // "1 entry, 2 rats", then three.
        assert_eq!(passed_on(&only).as_deref(), Some("Jita  1 on grid"));
        only.rats = 3;
        assert_eq!(passed_on(&only), None);
        only.told.rats = 3;
        assert_eq!(copied(&super::counted(&only.told)), None);
    }

    #[test]
    fn who_is_on_grid_and_in_what() {
        let mut report = report(Watch::Grid, &[("Jane", true), ("Ana", true)], 2);
        report.ships = vec![types().ship("Loki").unwrap().id];
        let note = super::note(&report);
        assert_eq!(note.text, "Loki: somebody; Sabre: Jane, Ana");
        assert_eq!(note.place.as_deref(), Some("On grid with Mia"));
        let ships = note.found.iter().filter_map(|f| match f {
            Found::Ship { count, .. } => Some(*count),
            _ => None,
        });
        assert_eq!(ships.collect::<Vec<_>>(), [2, 1]);
        // Nobody's name, nor the system.
        report.seen.clear();
        report.told.known_system = false;
        let note = super::note(&report);
        assert_eq!(note.title, "2 pilots on Mia's grid");
        assert_eq!(
            (
                note.system,
                card(&note, false, &Default::default(), |_| None)
            ),
            (None, None)
        );
        assert_eq!(note.lines(0), ["Loki: somebody"]);
    }
}
