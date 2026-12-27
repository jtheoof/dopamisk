//! What ship my characters fly, for the tackled alert: the game log
//! doesn't say, EVE does, of those whose login allows it.
//!
//! Two things ask: a slow round of those with a client, so that the ship is
//! there at once when one is held, and the tackle itself, as they may have
//! changed ships since. It's kept in memory only, and no line in the log
//! has it or who flies it.

use std::collections::HashMap;

use serde::Deserialize;

use super::Ship;
use crate::eve_data::types;
use crate::eve_login::{Known, Logins, Problem, Use};

/// Seconds that EVE gives the same answer for.
const CACHED: i64 = 5;
/// How much older than the tackle what it said may be: a few of the rounds.
const COUNTS: i64 = 5 * 60;
/// Seconds until it's asked again if it didn't answer, and for how long.
const AGAIN: i64 = 10;
const GIVE_UP: i64 = 60;

/// What ESI says. The ship's name is its owner's own, and not needed.
#[derive(Deserialize)]
struct Answer {
    ship_type_id: u32,
}

struct Heard {
    /// None if it's one that isn't in the data yet.
    ship: Option<Ship>,
    at: i64,
}

/// What it said last, by the character's name.
#[derive(Default)]
pub struct Ships {
    heard: HashMap<String, Heard>,
    asked: HashMap<String, i64>,
}

impl Ships {
    /// The ship `pilot` was in when they were caught, at `since`. It's
    /// first the one from before, until EVE says otherwise.
    pub fn of(&self, pilot: &str, since: i64) -> Option<Ship> {
        let heard = self.heard.get(pilot).filter(|h| h.at >= since - COUNTS)?;
        heard.ship.clone()
    }

    /// Whether to ask now about one who was caught at `since`. True counts
    /// as asked. Once EVE answered it isn't asked again: a pilot who lost
    /// their ship is in a pod.
    pub fn is_due(&mut self, pilot: &str, since: i64, now: i64) -> bool {
        let answered = self
            .heard
            .get(pilot)
            .is_some_and(|h| h.at >= since - CACHED);
        let asked = self.asked.get(pilot).copied().filter(|at| *at >= since);
        let due = match asked {
            None => true,
            Some(at) => now - at >= AGAIN && now - since <= GIVE_UP,
        };
        if due && !answered {
            self.asked.insert(pilot.to_string(), now);
        }
        due && !answered
    }

    /// Whether `pilot` was caught a moment ago and asked about for that: a
    /// round's answer may be of the pod they're in since.
    pub fn is_caught(&self, pilot: &str, now: i64) -> bool {
        let asked = self.asked.get(pilot);
        asked.is_some_and(|at| now - at <= GIVE_UP + AGAIN)
    }

    /// What EVE said at `now`. No answer changes nothing, a no does.
    pub fn told(&mut self, pilot: String, answer: Result<u32, Problem>, now: i64) {
        match answer {
            Ok(id) => {
                let ship = Ship::with_id(id);
                self.heard.insert(pilot, Heard { ship, at: now });
            }
            Err(Problem::NoAnswer) => {}
            Err(_) => {
                self.heard.remove(&pilot);
            }
        }
    }
}

/// The logins, looked up if they weren't yet. Waits for the keyring.
pub fn known(logins: &Logins) -> Known {
    match logins.known() {
        known @ Known::Read(_) => known,
        _ => logins.look(),
    }
}

/// The type of the ship `pilot` is in. None if their login doesn't allow
/// it, or there's none. Waits as long as EVE takes.
pub fn ask(logins: &Logins, known: &Known, pilot: &str) -> Option<Result<u32, Problem>> {
    let login = known.of(pilot).filter(|l| l.allows(Use::Ship))?;
    let path = format!("characters/{}/ship", login.id);
    let answer = logins.get(login.id, Use::Ship, &path);
    Some(answer.map(|a: Answer| a.ship_type_id))
}

impl Ship {
    fn with_id(id: u32) -> Option<Ship> {
        let ship = types().get(id).filter(|_| types().is_ship(id))?;
        Some(Ship {
            id,
            name: ship.name.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> u32 {
        types().ship(name).unwrap().id
    }

    #[test]
    fn reads_the_type_and_nothing_else() {
        let text = r#"{"ship_item_id": 1, "ship_name": "Mia's", "ship_type_id": 587}"#;
        let answer: Answer = serde_json::from_str(text).unwrap();
        assert_eq!(Ship::with_id(answer.ship_type_id).unwrap().name, "Rifter");
        assert_eq!(Ship::with_id(34), None, "Tritanium");
    }

    #[test]
    fn the_last_one_until_eve_says_otherwise() {
        let mut ships = Ships::default();
        let of = |s: &Ships, since| s.of("Mia Hart", since).map(|s| s.name);
        ships.told("Mia Hart".into(), Ok(id("Orca")), 1000);
        assert_eq!(of(&ships, 1050).as_deref(), Some("Orca"));
        assert_eq!(of(&ships, 1301), None, "too long ago");
        assert!(ships.is_due("Mia Hart", 1050, 1050));
        ships.told("Mia Hart".into(), Ok(id("Porpoise")), 1051);
        assert_eq!(of(&ships, 1050).as_deref(), Some("Porpoise"));
        // Not of the pod they're in a minute later.
        assert!(!ships.is_due("Mia Hart", 1050, 1070));
        assert!(ships.is_due("Mia Hart", 1500, 1500), "another tackle");
        ships.told("Mia Hart".into(), Err(Problem::NoAnswer), 1501);
        assert!(of(&ships, 1050).is_some());
        ships.told("Mia Hart".into(), Err(Problem::Forbidden), 1502);
        assert_eq!(of(&ships, 1050), None);
    }

    #[test]
    fn asks_again_for_a_minute_only() {
        let mut ships = Ships::default();
        assert!(ships.is_due("Mia Hart", 100, 100));
        assert!(!ships.is_due("Mia Hart", 100, 105), "it's being asked");
        assert!(ships.is_due("Mia Hart", 100, 110));
        assert!(!ships.is_due("Mia Hart", 100, 170));
    }

    #[test]
    fn only_of_those_who_allow_it() {
        use crate::eve_login::Login;
        let old = Known::Read(vec![Login::made_up(7, "Mia Hart", &[Use::Docked])]);
        // Neither is EVE asked.
        assert!(ask(Logins::shared(), &old, "Mia Hart").is_none());
        assert!(ask(Logins::shared(), &old, "Ben Holt").is_none());
    }
}
