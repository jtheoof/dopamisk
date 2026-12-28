//! Where my characters are, from the same Local chat logs the threat
//! alerts read (`local_scan::systems`): needs neither ESI nor the daemon.

use crate::clock::LocalTime;
use crate::local_scan::systems::SystemTracker;
use std::time::SystemTime;

/// EVE's daily downtime, 11:00 UTC, which closes every client.
const DOWNTIME: i64 = 11 * 3600;

/// Character name and system name, sorted by character.
pub type Positions = Vec<(String, String)>;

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
