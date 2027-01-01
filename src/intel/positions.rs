//! Where my characters are, from the same Local chat logs the threat
//! alerts read (`local_scan::systems`): needs neither ESI nor the daemon.
//! The logs don't say when somebody logs out: the clients' windows do, see
//! [`InGame`].

use crate::clock::LocalTime;
use crate::local_scan::systems::SystemTracker;
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

/// EVE's daily downtime, 11:00 UTC, which closes every client.
const DOWNTIME: i64 = 11 * 3600;

/// Character name and system name, sorted by character.
pub type Positions = Vec<(String, String)>;

/// How often to look which clients are open.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// And after that didn't work.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// How long a client's window is missing before its character is gone.
const GONE_AFTER: Duration = Duration::from_secs(6);
/// How long what was seen counts while it can't be looked at again.
const COUNTS_FOR: Duration = Duration::from_secs(60);

/// The EVE clients on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clients {
    /// The characters in those whose window can be seen.
    pub characters: Vec<String>,
    /// Others may run whose windows can't be.
    pub hidden: bool,
}

impl Clients {
    /// `characters`: whose windows were found. `sees_all`: whether the
    /// desktop lists every window; on some a client that runs on Wayland
    /// itself is missing. `running`: how many clients run.
    pub fn seen(characters: Vec<String>, sees_all: bool, running: impl FnOnce() -> usize) -> Self {
        // None at all may also mean that none was recognised, as with a
        // Flatpak's process IDs. One at character selection looks the same.
        let hidden = (!sees_all || characters.is_empty()) && running() > characters.len();
        Self { characters, hidden }
    }
}

/// Who's in the game, by the clients' windows: a client at character
/// selection has nobody's name in its title.
#[derive(Debug, Default)]
pub struct InGame {
    /// When each character's window was last seen.
    seen: HashMap<String, Instant>,
    hidden: bool,
    /// When the windows were last seen, whosever they were.
    looked: Option<Instant>,
    next: Option<Instant>,
}

impl InGame {
    /// Look again, if it's time to. `clients`: None if they can't be seen.
    pub fn look(&mut self, now: Instant, clients: impl FnOnce() -> Option<Clients>) {
        if self.next.is_some_and(|next| now < next) {
            return;
        }
        let Some(clients) = clients() else {
            self.next = Some(now + LOOK_AGAIN);
            return;
        };
        self.next = Some(now + LOOK_EVERY);
        self.looked = Some(now);
        self.hidden = clients.hidden;
        let names = clients.characters.into_iter();
        self.seen.extend(names.map(|name| (name, now)));
    }

    /// Whether `character` is there, as far as anyone can tell: where the
    /// windows can't be seen, everybody is.
    pub fn has(&self, character: &str, now: Instant) -> bool {
        let Some(looked) = self.looked.filter(|&at| now - at < COUNTS_FOR) else {
            return true;
        };
        match self.seen.get(character) {
            Some(&seen) => looked - seen < GONE_AFTER,
            None => self.hidden,
        }
    }
}

/// Where the characters logged in since the last downtime are, or were when
/// they logged out, by what `tracker` last read.
pub fn since_downtime(tracker: &SystemTracker) -> Positions {
    tracker.sessions_since(&last_downtime(now()))
}

/// Unix time.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// When EVE's day began that `secs` is in: both are Unix time.
pub fn day_of(secs: i64) -> i64 {
    (secs - DOWNTIME).div_euclid(86_400) * 86_400 + DOWNTIME
}

/// The last downtime at or before `secs` (Unix time), as a Local log
/// session stamp, `YYYYmmdd_HHMMSS`.
fn last_downtime(secs: i64) -> String {
    let t = LocalTime::from_secs(day_of(secs));
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clients(characters: &[&str]) -> Option<Clients> {
        Some(Clients {
            characters: characters.iter().map(|c| c.to_string()).collect(),
            hidden: false,
        })
    }

    /// Look at `secs` after `start`, and tell which of the two are there.
    fn there(all: &mut InGame, at: Instant, seen: Option<Clients>) -> Vec<&'static str> {
        all.look(at, || seen);
        let names = ["Ana Prime", "Ben Sample"].into_iter();
        names.filter(|name| all.has(name, at)).collect()
    }

    #[test]
    fn whoever_logged_out_is_gone_after_some_seconds() {
        let (mut all, start) = (InGame::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        let both = || clients(&["Ana Prime", "Ben Sample"]);
        assert_eq!(there(&mut all, at(0), both()).len(), 2);
        // Ben's client is closed, or back at character selection.
        let ana = || clients(&["Ana Prime"]);
        assert_eq!(there(&mut all, at(2), ana()).len(), 2);
        assert_eq!(there(&mut all, at(4), ana()).len(), 2);
        assert_eq!(there(&mut all, at(6), ana()), ["Ana Prime"]);
        // And is there again at once.
        assert_eq!(there(&mut all, at(8), both()).len(), 2);
    }

    #[test]
    fn a_short_gap_is_nothing() {
        let (mut all, start) = (InGame::default(), Instant::now());
        for secs in (0..60).step_by(2) {
            let names: &[&str] = if secs % 6 == 0 { &["Ana Prime"] } else { &[] };
            let at = start + Duration::from_secs(secs);
            assert_eq!(there(&mut all, at, clients(names)), ["Ana Prime"]);
        }
    }

    #[test]
    fn whoever_logged_out_before_the_start_is_not_there() {
        let (mut all, now) = (InGame::default(), Instant::now());
        assert!(there(&mut all, now, clients(&[])).is_empty());
    }

    #[test]
    fn everybody_is_there_where_windows_cannot_be_seen() {
        let (mut all, start) = (InGame::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        assert_eq!(there(&mut all, at(0), None).len(), 2);
        // Once they could be, an error changes nothing for a while.
        let ana = clients(&["Ana Prime"]);
        assert_eq!(there(&mut all, at(30), ana), ["Ana Prime"]);
        assert_eq!(there(&mut all, at(32), None), ["Ana Prime"]);
        assert_eq!(there(&mut all, at(62), None), ["Ana Prime"]);
        assert_eq!(there(&mut all, at(92), None).len(), 2);
    }

    #[test]
    fn a_client_with_a_hidden_window_may_be_anyones() {
        let (mut all, start) = (InGame::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        let seen =
            |characters: &[&str], hidden| clients(characters).map(|c| Clients { hidden, ..c });
        assert_eq!(there(&mut all, at(0), seen(&["Ana Prime"], true)).len(), 2);
        // Hers was seen, so that it's missing says something.
        assert_eq!(there(&mut all, at(6), seen(&[], true)), ["Ben Sample"]);
        assert!(there(&mut all, at(8), seen(&[], false)).is_empty());
    }

    /// What a desktop that lists every window tells with `running` clients.
    fn listed(characters: &[&str], running: usize) -> Option<Clients> {
        let characters = characters.iter().map(|c| c.to_string()).collect();
        Some(Clients::seen(characters, true, || running))
    }

    #[test]
    fn everybody_is_there_while_no_running_client_is_recognised() {
        let (mut all, start) = (InGame::default(), Instant::now());
        for secs in (0..120).step_by(2) {
            let at = start + Duration::from_secs(secs);
            assert_eq!(there(&mut all, at, listed(&[], 2)).len(), 2);
        }
        // Without a client there's nobody.
        let at = start + Duration::from_secs(120);
        assert!(there(&mut all, at, listed(&[], 0)).is_empty());
    }

    #[test]
    fn at_character_selection_is_gone_while_another_is_in_the_game() {
        let (mut all, start) = (InGame::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        let both = || listed(&["Ana Prime", "Ben Sample"], 2);
        assert_eq!(there(&mut all, at(0), both()).len(), 2);
        let ana = || listed(&["Ana Prime"], 2);
        assert_eq!(there(&mut all, at(6), ana()), ["Ana Prime"]);
        // Also if Ben was there before Dopamisk started.
        let mut all = InGame::default();
        assert_eq!(there(&mut all, at(0), ana()), ["Ana Prime"]);
    }

    #[test]
    fn the_last_one_at_character_selection_is_gone_too() {
        let (mut all, start) = (InGame::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        let both = listed(&["Ana Prime", "Ben Sample"], 2);
        assert_eq!(there(&mut all, at(0), both).len(), 2);
        let ana = listed(&["Ana Prime"], 2);
        assert_eq!(there(&mut all, at(6), ana), ["Ana Prime"]);
        // Ben, who left first, doesn't come back with it.
        assert_eq!(there(&mut all, at(8), listed(&[], 2)), ["Ana Prime"]);
        assert!(there(&mut all, at(12), listed(&[], 2)).is_empty());
        assert!(there(&mut all, at(90), listed(&[], 1)).is_empty());
    }

    #[test]
    fn clients_may_hide_where_not_every_window_is_listed() {
        let hidden = |names: &[&str], sees_all, running| {
            let names = names.iter().map(|n| n.to_string()).collect();
            Clients::seen(names, sees_all, || running).hidden
        };
        assert!(hidden(&["Ana Prime"], false, 2));
        assert!(!hidden(&["Ana Prime"], false, 1));
        assert!(!hidden(&["Ana Prime"], true, 2));
    }

    #[test]
    fn downtime_is_the_last_11_utc() {
        // 2026-11-29 21:46:03 UTC: that day's downtime.
        assert_eq!(last_downtime(1_795_988_763), "20261129_110000");
        // 2026-11-29 10:59:59 UTC: the day before's.
        let before = 1_795_988_763 - (21 * 3600 + 46 * 60 + 3) + 10 * 3600 + 59 * 60 + 59;
        assert_eq!(last_downtime(before), "20261128_110000");
        assert_eq!(last_downtime(before + 1), "20261129_110000");
    }
}
