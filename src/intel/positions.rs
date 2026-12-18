//! Where my characters are, from the same Local chat logs the threat
//! alerts read (`local_scan::systems`): needs neither ESI nor the daemon.

use crate::clock::LocalTime;
use crate::eve_settings::layout::Layout;
use crate::local_scan::systems::SystemTracker;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const POLL: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(10);
/// EVE's daily downtime, 11:00 UTC, which closes every client.
const DOWNTIME: i64 = 11 * 3600;

/// Character name and system name, sorted by character.
pub type Positions = Vec<(String, String)>;

#[derive(Default)]
struct Shared {
    version: u64,
    positions: Positions,
}

/// The latest positions, updated by a background thread, for the map's
/// own process.
#[cfg_attr(not(feature = "map"), allow(dead_code))]
#[derive(Clone, Default)]
pub struct Pilots {
    shared: Arc<Mutex<Shared>>,
}

impl Pilots {
    /// Start following the logs of the EVE settings in `eve_settings_dir`
    /// (found automatically when `None`). The first read happens before
    /// this returns, so the map can open where the characters are.
    pub fn start(eve_settings_dir: Option<PathBuf>) -> Self {
        let pilots = Self::default();
        let mut tracker = match Layout::discover(eve_settings_dir.as_deref()) {
            Ok(layout) => {
                let mut tracker = SystemTracker::new(SystemTracker::chatlogs_dir(&layout.logs));
                pilots.update(&mut tracker);
                Some(tracker)
            }
            Err(e) => {
                eprintln!("Map: {e}; retrying in {}s", RETRY.as_secs());
                None
            }
        };
        let this = pilots.clone();
        std::thread::Builder::new()
            .name("map-pilots".into())
            .spawn(move || loop {
                match &mut tracker {
                    Some(tracker) => {
                        this.update(tracker);
                        std::thread::sleep(POLL);
                    }
                    None => {
                        std::thread::sleep(RETRY);
                        if let Ok(layout) = Layout::discover(eve_settings_dir.as_deref()) {
                            tracker = Some(SystemTracker::new(SystemTracker::chatlogs_dir(
                                &layout.logs,
                            )));
                        }
                    }
                }
            })
            .expect("spawn the map's log reader");
        pilots
    }

    fn update(&self, tracker: &mut SystemTracker) {
        let positions = current(tracker);
        let mut shared = self.shared.lock().unwrap();
        if shared.positions != positions {
            shared.positions = positions;
            shared.version += 1;
        }
    }

    /// The positions, if they changed since `seen` (a version this
    /// returned before; start with 0).
    pub fn changed_since(&self, seen: u64) -> Option<(u64, Positions)> {
        let shared = self.shared.lock().unwrap();
        (shared.version != seen).then(|| (shared.version, shared.positions.clone()))
    }
}

/// Read what the logs gained, and tell where the characters logged in
/// since the last downtime are.
pub fn current(tracker: &mut SystemTracker) -> Positions {
    tracker.poll();
    tracker.sessions_since(&last_downtime(now()))
}

/// Unix time.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The last downtime at or before `secs` (Unix time), as a Local log
/// session stamp, `YYYYmmdd_HHMMSS`.
fn last_downtime(secs: i64) -> String {
    let start = (secs - DOWNTIME).div_euclid(86_400) * 86_400 + DOWNTIME;
    let t = LocalTime::from_secs(start);
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
