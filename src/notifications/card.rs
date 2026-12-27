//! What the card of a notification about intel or a kill shows: the same
//! rows as the map's popup, fewer of them. It's read in a second.

use super::{Notification, Origin};
use crate::eve_data;
use crate::intel::popup::{Left, Most, Popup, Row, What};
use crate::intel::state::{Dated, Found};
use crate::pilots::stats::Stats;
use crate::standings::Standings;

/// The most rows on a card, for four of them to fit.
pub const ROWS: usize = 5;
const ON_CARD: Most = Most {
    pilots: 2,
    ships: 2,
    lost: 1,
};
/// The same once it's clicked: it scrolls.
const IN_DETAILS: Most = Most {
    pilots: 60,
    ships: 20,
    lost: 1,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// Camps, bubbles and the like: above the rows, which are few.
    pub alerts: Vec<&'static str>,
    /// What's there in words, as long as nothing else is known.
    pub says: Option<String>,
    /// No hostiles are left there.
    pub clear: bool,
    pub popup: Popup,
}

/// `note`'s card, or its details with `all`. None for what is only words:
/// a chat message, what happened to a character, or who was seen where the
/// system isn't known.
pub fn card<'a>(
    note: &Notification,
    all: bool,
    who: &Standings,
    stats: impl Fn(u64) -> Option<&'a Stats>,
) -> Option<Card> {
    let drawn = !matches!(note.origin, Origin::Chat | Origin::Game);
    // Said in words, nobody being there: an empty grid, a watcher's system
    // clear again or blind.
    let says = (matches!(note.origin, Origin::Grid | Origin::Website) && note.found.is_empty())
        .then(|| note.text.clone());
    let clear = note.is_clear();
    // What was said in a channel is some word for it: who said it is news.
    let says = says.or_else(|| note.author.clone().filter(|_| clear));
    if !drawn || note.system.is_none() || (note.found.is_empty() && says.is_none()) {
        return None;
    }
    let dated = |found| Dated::new(note.time, found);
    let found: Vec<Dated> = note.found.iter().cloned().map(dated).collect();
    let most = if all { IN_DETAILS } else { ON_CARD };
    let mut popup = Popup::with(&found, &note.asked, most, eve_data::types(), who, stats);
    let mut alerts = Vec::new();
    popup.rows.retain_mut(|row| match &mut row.what {
        What::Alert(said) => {
            alerts.append(said);
            false
        }
        _ => true,
    });
    // What was lost is what it's about.
    (popup.rows).sort_by_key(|row| !matches!(row.what, What::Lost { .. }));
    // Nobody's named: the number above the rows says it already.
    if !popup
        .rows
        .iter()
        .any(|r| matches!(r.what, What::Pilot { .. }))
    {
        (popup.rows).retain(|row| !matches!(row.what, What::MorePilots(..)));
    }
    if !all {
        cut(&mut popup.rows, &note.asked, &popup.friends, ROWS);
    }
    Some(Card {
        alerts,
        says,
        clear,
        popup,
    })
}

/// Keep to `most` rows, the last one saying what had to go: what says the
/// least goes first, and what was `asked` for last.
fn cut(rows: &mut Vec<Row>, asked: &[Found], friends: &[u64], most: usize) {
    let time = rows.first().map_or(0, |row| row.time);
    let mut left = Left::default();
    rows.retain(|row| match row.what {
        What::MorePilots(n, friends) => {
            left.pilots += n;
            left.friends += friends;
            false
        }
        What::MoreShips(n) => {
            left.ships += n;
            false
        }
        _ => true,
    });
    while rows.len() + usize::from(left != Left::default()) > most {
        let (mut pilots, mut ships) = (0, 0);
        let worth = rows.iter().map(|row| match &row.what {
            what if asked.iter().any(|f| is(what, f)) => 7,
            What::Pilot { id, .. } if friends.contains(id) => 1,
            What::Pilot { .. } => {
                pilots += 1;
                [5, 3, 1][(pilots - 1).min(2)]
            }
            What::Ship { .. } => {
                ships += 1;
                [4, 2, 1][(ships - 1).min(2)]
            }
            What::Gate { .. } => 4,
            What::Lost { .. } => 6,
            _ => 0,
        });
        // The last of those worth the least.
        let least = worth
            .enumerate()
            .min_by_key(|&(i, worth)| (worth, usize::MAX - i));
        let Some((least, _)) = least else { return };
        match rows.remove(least).what {
            What::Pilot { id, .. } if friends.contains(&id) => left.friends += 1,
            What::Pilot { .. } => left.pilots += 1,
            What::Ship { count, .. } => left.ships += count,
            _ => left.others += 1,
        }
    }
    if left != Left::default() {
        let what = What::More(left);
        rows.push(Row {
            time,
            from: None,
            what,
        });
    }
}

/// Whether a row says this.
fn is(what: &What, found: &Found) -> bool {
    match (what, found) {
        (What::Pilot { id, .. }, Found::Pilot { id: other, .. }) => id == other,
        (What::Ship { ship, .. }, Found::Ship { ship: other, .. }) => ship == other,
        (What::Said("Wormhole"), Found::Wormhole)
        | (What::Said("ESS"), Found::Ess)
        | (What::Said("Skyhook"), Found::Skyhook) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;

    fn note(origin: Origin, found: Vec<Found>) -> Notification {
        Notification {
            system: Some(30_000_142),
            found,
            ..Notification::new(100, origin, "")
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
        let ship = types().ship(name).unwrap().id;
        Found::Ship { ship, count }
    }

    fn rows(note: &Notification, all: bool) -> Vec<What> {
        let card = card(note, all, &Standings::default(), |_| None).unwrap();
        card.popup.rows.into_iter().map(|r| r.what).collect()
    }

    fn more(pilots: u32, ships: u32, others: u32) -> What {
        What::More(Left {
            pilots,
            friends: 0,
            ships,
            others,
        })
    }

    #[test]
    fn a_card_has_few_rows_and_counts_the_rest() {
        let mut found: Vec<Found> = (1..=6).map(pilot).collect();
        found.extend([ship("Sabre", 1), ship("Loki", 4), ship("Drake", 2)]);
        found.extend([Found::NoVisual, Found::GateCamp]);
        let note = note(Origin::Intel, found);
        let card = rows(&note, false);
        assert_eq!(card.len(), ROWS);
        // Two pilots and the two biggest ships.
        assert!(matches!(card[1], What::Pilot { .. }));
        assert!(matches!(card[2], What::Ship { count: 4, .. }));
        assert!(matches!(card[3], What::Ship { count: 2, .. }));
        assert_eq!(card[4], more(4, 1, 1));
        let alerts = super::card(&note, false, &Standings::default(), |_| None)
            .unwrap()
            .alerts;
        assert_eq!(alerts, ["Gate camp"]);
        // The details have each.
        let details = rows(&note, true);
        assert_eq!(details.len(), 6 + 3 + 1);
        assert!(!details.iter().any(|w| matches!(w, What::More(_))));
    }

    #[test]
    fn the_last_row_says_what_was_left_out() {
        let found = vec![pilot(1), Found::Others(12)];
        let card = rows(&note(Origin::Intel, found), false);
        assert_eq!(card[1], more(12, 0, 0));
        // Just a number, which is above the rows.
        let card = rows(&note(Origin::Intel, vec![Found::Others(4)]), false);
        assert_eq!(card, []);
        let details = rows(&note(Origin::Intel, vec![Found::Others(4)]), true);
        assert_eq!(details, []);
        // At a gate says more than another ship.
        let gate = Found::Gate {
            to: 0,
            ansiblex: false,
        };
        let mut found: Vec<Found> = (1..=3).map(pilot).collect();
        found.extend([ship("Sabre", 1), ship("Loki", 1), gate, Found::NoVisual]);
        let card = rows(&note(Origin::Intel, found), false);
        assert_eq!(card.len(), ROWS);
        assert!(card.iter().any(|w| matches!(w, What::Gate { .. })));
        assert_eq!(card[4], more(1, 1, 1));
    }

    #[test]
    fn what_was_asked_for_is_never_left_out() {
        let mut found: Vec<Found> = (1..=9).map(pilot).collect();
        found.extend([ship("Loki", 1), ship("Drake", 1), ship("Sabre", 1)]);
        found.push(Found::Wormhole);
        let mut note = note(Origin::Intel, found);
        note.asked = vec![pilot(3), ship("Sabre", 1), Found::Wormhole];
        let dangerous = Stats {
            danger: Some(99),
            ..Default::default()
        };
        let card = card(&note, false, &Standings::default(), |id| {
            (id != 3).then_some(&dangerous)
        });
        let rows = card.unwrap().popup.rows;
        assert_eq!(rows.len(), ROWS);
        assert!(matches!(rows[0].what, What::Pilot { id: 3, .. }));
        for asked in &note.asked {
            assert!(rows.iter().any(|r| is(&r.what, asked)), "{asked:?}");
        }
    }

    /// What's found out later may change the order, never the size.
    #[test]
    fn a_card_is_as_high_whatever_is_found_out() {
        let found: Vec<Found> = (1..=9).map(pilot).collect();
        let note = note(Origin::Intel, found);
        let dangerous = Stats {
            danger: Some(99),
            ..Default::default()
        };
        let before = card(&note, false, &Standings::default(), |_| None)
            .unwrap()
            .popup;
        let after = card(&note, false, &Standings::default(), |id| {
            (id == 1).then_some(&dangerous)
        });
        let after = after.unwrap().popup;
        assert_eq!(before.rows.len(), after.rows.len());
        assert_eq!(after.shown().next(), Some(1));
    }

    #[test]
    fn friends_make_room_for_hostiles() {
        use crate::standings::tests::{ana_and, FOE, FRIEND};
        let mut found = vec![pilot(FRIEND), pilot(FOE), pilot(3), pilot(4)];
        found.extend([ship("Sabre", 1), ship("Loki", 1)]);
        let note = note(Origin::Intel, found);
        let known = card(&note, false, &ana_and(), |_| None).unwrap().popup;
        assert!(!known.shown().any(|id| id == FRIEND));
        let left = known.rows.last().unwrap();
        assert!(matches!(left.what, What::More(Left { friends: 1, .. })));
        let before = card(&note, false, &Standings::default(), |_| None);
        assert_eq!(known.rows.len(), before.unwrap().popup.rows.len());
    }

    #[test]
    fn what_was_lost_comes_first() {
        let lost = types().ship("Loki").unwrap().id;
        let kill = Found::Kill {
            id: 7,
            lost,
            victim: None,
        };
        let note = note(Origin::Kill, vec![kill, pilot(1), ship("Sabre", 1)]);
        let rows = rows(&note, false);
        assert!(matches!(rows[0], What::Lost { kill: 7, .. }));
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn clear_says_who_says_so() {
        let said = Notification {
            good: true,
            author: Some("Ana Prime".into()),
            ..note(Origin::Intel, vec![])
        };
        let card = card(&said, false, &Standings::default(), |_| None).unwrap();
        assert!(card.clear);
        assert_eq!(card.says.as_deref(), Some("Ana Prime"));
    }

    #[test]
    fn words_stay_words() {
        for origin in [Origin::Chat, Origin::Game] {
            assert_eq!(
                card(
                    &note(origin, vec![pilot(1)]),
                    false,
                    &Standings::default(),
                    |_| None
                ),
                None
            );
        }
        let mut nowhere = note(Origin::Intel, vec![pilot(1)]);
        nowhere.system = None;
        assert_eq!(card(&nowhere, false, &Standings::default(), |_| None), None);
    }
}
