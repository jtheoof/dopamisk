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

/// What has a page on zKillboard, and most of them elsewhere.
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

    /// Its page on EVE Who, which tells who somebody is and where they were:
    /// of players and theirs only.
    pub fn on_eve_who(self) -> Option<String> {
        let (kind, id) = match self {
            Page::Pilot(id) => ("character", id),
            Page::Corporation(id) if !NPC_CORPORATIONS.contains(&id) => ("corporation", id),
            Page::Alliance(id) => ("alliance", id),
            _ => return None,
        };
        Some(format!("https://evewho.com/{kind}/{id}"))
    }

    /// Its page on Dotlan, which leads on from the ID to the name.
    pub fn on_dotlan(self) -> Option<String> {
        let (kind, id) = match self {
            Page::Corporation(id) => ("corp", id),
            Page::Alliance(id) => ("alliance", id),
            _ => return None,
        };
        Some(format!("https://evemaps.dotlan.net/{kind}/{id}"))
    }

    /// Where to learn more about somebody, not of their kills: the website's
    /// name, and the page.
    pub fn about(self) -> Option<(&'static str, String)> {
        let on_dotlan = self.on_dotlan().map(|url| ("Dotlan", url));
        on_dotlan.or_else(|| Some(("EVE Who", self.on_eve_who()?)))
    }
}

/// The IDs of corporations that aren't players'.
const NPC_CORPORATIONS: std::ops::Range<u64> = 1_000_000..2_000_000;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_who_they_are() {
        let about = |page: Page| page.about().map(|(site, url)| format!("{site} {url}"));
        let wanted = "EVE Who https://evewho.com/character/90000002";
        assert_eq!(about(Page::Pilot(90_000_002)).unwrap(), wanted);
        let wanted = "Dotlan https://evemaps.dotlan.net/corp/98000001";
        assert_eq!(about(Page::Corporation(98_000_001)).unwrap(), wanted);
        let wanted = "Dotlan https://evemaps.dotlan.net/alliance/99000001";
        assert_eq!(about(Page::Alliance(99_000_001)).unwrap(), wanted);
        // It has a page there, but none on EVE Who.
        let creations = Page::Corporation(1_000_161);
        assert!(creations.on_dotlan().is_some() && creations.on_eve_who().is_none());
        assert_eq!(about(Page::Kill(1)), None);
    }
}
