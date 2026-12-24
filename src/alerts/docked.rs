//! Whether my characters are docked, for the rules about undocked ones, and
//! for the Threats screen to say why there's no overview. EVE only tells
//! those who log in with it: the rest may be in space, as may those it
//! doesn't answer for in time. A missed alert is worse than one too many.
//!
//! EVE's answer is at most 5 seconds old. The alerts ask for it when a
//! report would set off such a rule, only for the characters near it, and
//! Threats while it shows a character without an overview tab: there's
//! nothing to follow meanwhile.

use crate::eve_api::in_parallel;
use crate::eve_data;
use crate::eve_login::{Known, Logins, Use};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long an alert waits to know. EVE mostly answers in a fraction of it.
const PATIENCE: Duration = Duration::from_secs(2);

/// The station or structure each was docked in when EVE last said, by name:
/// what's known of it without asking again.
static DOCKED_IN: Mutex<BTreeMap<String, Dock>> = Mutex::new(BTreeMap::new());

/// Where a character was docked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    /// The station's or the structure's ID.
    pub id: u64,
    /// The index of its system.
    pub system: usize,
}

/// Who was docked where when EVE last said, of those who are logged in and
/// allow it. Doesn't wait.
pub fn docks() -> BTreeMap<String, Dock> {
    let docks = DOCKED_IN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = Logins::shared().known();
    let allows = |name: &str| known.of(name).is_some_and(|l| l.allows(Use::Docked));
    let mut docks = docks.clone();
    docks.retain(|name, _| allows(name));
    docks
}

/// Where EVE says that a character is.
#[derive(Debug, Deserialize)]
struct Location {
    solar_system_id: u32,
    station_id: Option<u64>,
    structure_id: Option<u64>,
}

impl Location {
    fn dock(&self) -> Option<Dock> {
        let id = self.station_id.or(self.structure_id)?;
        let system = eve_data::universe().with_id(self.solar_system_id)?;
        Some(Dock { id, system })
    }

    /// Whether it's docked. None if it isn't in system `at` (an index) any
    /// more: that's newer, as it's from the game's own log, and a character
    /// undocks to leave.
    fn is_docked(&self, at: usize) -> Option<bool> {
        let system = eve_data::universe().systems.get(at)?;
        (system.id == self.solar_system_id)
            .then(|| self.station_id.is_some() || self.structure_id.is_some())
    }
}

/// The logins, looked up if they weren't yet.
fn known(logins: &Logins) -> Known {
    match logins.known() {
        known @ Known::Read(_) => known,
        _ => logins.look(),
    }
}

/// Whether the character so called, in system `at`, is docked. None if EVE
/// doesn't tell.
fn ask(logins: &Logins, known: &Known, name: &str, at: usize) -> Option<bool> {
    let login = known.of(name).filter(|l| l.allows(Use::Docked))?;
    let path = format!("characters/{}/location", login.id);
    let place: Location = logins.get(login.id, Use::Docked, &path).ok()?;
    {
        let mut docks = DOCKED_IN.lock().unwrap_or_else(PoisonError::into_inner);
        match place.dock() {
            Some(dock) => docks.insert(login.name.clone(), dock),
            None => docks.remove(&login.name),
        };
    }
    place.is_docked(at)
}

/// Which of `characters` (a name, and the name of the system they're in)
/// are docked, and which aren't: those EVE doesn't tell of are left out.
/// Waits as long as EVE takes.
pub fn whether_docked(logins: &Logins, characters: Vec<(String, String)>) -> HashMap<String, bool> {
    let known = known(logins);
    let answers = in_parallel(&characters, |(name, system)| {
        let at = eve_data::universe().find(system)?;
        Some((name.clone(), ask(logins, &known, name, at)?))
    });
    answers.into_iter().flatten().collect()
}

/// Those of `characters` (a name, and the index of the system they're in)
/// that are docked for sure. Waits, two seconds at most.
pub fn docked(logins: &'static Logins, characters: Vec<(String, usize)>) -> HashSet<String> {
    let (send, found) = channel();
    let end = Instant::now() + PATIENCE;
    // One that takes longer ends by itself, for the next time.
    std::thread::spawn(move || {
        let known = known(logins);
        in_parallel(&characters, |(name, at)| {
            (ask(logins, &known, name, *at) == Some(true))
                .then(|| send.send(name.clone()).ok())
                .flatten()
        });
    });
    let mut docked = HashSet::new();
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match found.recv_timeout(left) {
            Ok(name) => docked.insert(name),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return docked,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docked_in_the_system_the_game_says() {
        let universe = eve_data::universe();
        let at = |name: &str| universe.find(name).unwrap();
        let read = |text: &str| serde_json::from_str::<Location>(text).unwrap();
        let jita = universe.systems[at("Jita")].id;
        let space = read(&format!(r#"{{"solar_system_id": {jita}}}"#));
        assert_eq!(space.is_docked(at("Jita")), Some(false));
        for dock in ["station_id", "structure_id"] {
            let docked = read(&format!(r#"{{"solar_system_id": {jita}, "{dock}": 1}}"#));
            assert_eq!(docked.is_docked(at("Jita")), Some(true), "{dock}");
            let there = Dock {
                id: 1,
                system: at("Jita"),
            };
            assert_eq!(docked.dock(), Some(there));
            assert_eq!(docked.is_docked(at("HED-GP")), None, "gone since");
        }
    }
}
