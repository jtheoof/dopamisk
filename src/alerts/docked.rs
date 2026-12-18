//! Whether my characters are docked, for the rules about undocked ones.
//! EVE only tells those who log in with it: the rest may be in space, as
//! may those it doesn't answer for in time. A missed alert is worse than
//! one too many.
//!
//! EVE's answer is at most 5 seconds old, and is asked for when a report
//! would set off such a rule, only for the characters near it: there's
//! nothing to follow meanwhile.

use crate::eve_api::in_parallel;
use crate::eve_data;
use crate::eve_login::{Known, Logins, Use};
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long an alert waits to know. EVE mostly answers in a fraction of it.
const PATIENCE: Duration = Duration::from_secs(2);

/// Where EVE says that a character is.
#[derive(Debug, Deserialize)]
struct Location {
    solar_system_id: u32,
    station_id: Option<u64>,
    structure_id: Option<u64>,
}

impl Location {
    /// Docked, in this system: `at` is newer if they differ, as it's from
    /// the game's own log, and a character undocks to leave.
    fn is_docked(&self, at: usize) -> bool {
        let system = eve_data::universe().systems.get(at);
        system.is_some_and(|s| s.id == self.solar_system_id)
            && (self.station_id.is_some() || self.structure_id.is_some())
    }
}

/// Those of `characters` (a name, and the index of the system they're in)
/// that are docked for sure. Waits, two seconds at most.
pub fn docked(logins: &'static Logins, characters: Vec<(String, usize)>) -> HashSet<String> {
    let (send, found) = channel();
    let end = Instant::now() + PATIENCE;
    // One that takes longer ends by itself, for the next time.
    std::thread::spawn(move || {
        let known = match logins.known() {
            known @ Known::Read(_) => known,
            _ => logins.look(),
        };
        in_parallel(&characters, |(name, at)| {
            let login = known.of(name).filter(|l| l.allows(Use::Docked))?;
            let path = format!("characters/{}/location", login.id);
            let place: Location = logins.get(login.id, Use::Docked, &path).ok()?;
            place
                .is_docked(*at)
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
        assert!(!space.is_docked(at("Jita")));
        for dock in ["station_id", "structure_id"] {
            let docked = read(&format!(r#"{{"solar_system_id": {jita}, "{dock}": 1}}"#));
            assert!(docked.is_docked(at("Jita")), "{dock}");
            assert!(!docked.is_docked(at("N2IS-B")), "gone since");
        }
    }
}
