//! What can be found out about a pilot, for whoever shows them: the
//! scanner and the map.
//!
//! - `stats`: what zKillboard makes of a pilot.
//! - `tags`: what it tags them with, by its rules and in its colours.
//! - `ask`: asks EVE's public API and zKillboard about one, gently, and
//!   remembers the answers.
//! - `births`: when characters were created, remembered for good.
//! - `groups`: the names and tickers of corporations and alliances.
//! - `pictures`: portraits, logos and ships, from EVE's image server.
//! - `lookup`: finds all that out for those shown now, in the background.

pub mod ask;
pub mod births;
pub mod groups;
pub mod lookup;
pub mod pictures;
pub mod stats;
pub mod tags;

/// What has a page on zKillboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Pilot(u64),
    Corporation(u64),
    Alliance(u64),
    Ship(u32),
    /// By its EVE ID.
    System(u32),
    Kill(u64),
}

impl Page {
    /// Made of an ID and nothing else: nothing said in a chat can change
    /// where a link leads.
    pub fn url(self) -> String {
        let (kind, id) = match self {
            Page::Pilot(id) => ("character", id),
            Page::Corporation(id) => ("corporation", id),
            Page::Alliance(id) => ("alliance", id),
            Page::Ship(id) => ("ship", id.into()),
            Page::System(id) => ("system", id.into()),
            Page::Kill(id) => ("kill", id),
        };
        format!("https://zkillboard.com/{kind}/{id}/")
    }
}

impl From<groups::GroupId> for Page {
    fn from(group: groups::GroupId) -> Page {
        match group {
            groups::GroupId::Corporation(id) => Page::Corporation(id),
            groups::GroupId::Alliance(id) => Page::Alliance(id),
        }
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}
