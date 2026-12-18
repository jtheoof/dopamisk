//! What can be found out about a pilot, for whoever shows them: the
//! scanner and the map.
//!
//! - `stats`: what zKillboard makes of a pilot.
//! - `ask`: asks EVE's public API and zKillboard about one, gently, and
//!   remembers the answers.

pub mod ask;
pub mod stats;

/// Seconds since 1970.
pub fn now() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}
