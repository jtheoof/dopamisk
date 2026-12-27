//! Sites from a website that tells them as JSON, in the small format of
//! `docs/mining-sources.md`.

use super::book::{tidy_name, Back, Report, State};
use super::time::instant;
use crate::eve_data::sites::Kind;
use crate::eve_data::{sites, universe};
use crate::source::ask::{Failed, Format, Trouble};
use crate::source::keys::Keys;
use serde::Deserialize;

/// It isn't asked more often, in seconds, whatever it says.
pub const EVERY: i64 = 5 * 60;
/// Nor does it say for how long not to ask: a day at most.
const LONGEST_WAIT: i64 = 24 * 3600;
pub const LONGEST: u64 = 1 << 20;
const FORMAT: Format = Format {
    field: "dopamisk_mining",
    version: 1,
    what: "mining sites",
};
pub const KEYS: Keys = Keys {
    service: "dopamisk-mining-source",
    what: "key of the mining source",
};

#[derive(Deserialize)]
struct File {
    sites: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum System {
    Id(u32),
    Name(String),
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Status {
    Available,
    Mined,
}

#[derive(Deserialize)]
struct Entry {
    system: System,
    site: String,
    /// For a site the game doesn't have.
    kind: Option<Kind>,
    status: Option<Status>,
    back: Option<String>,
    respawn_minutes: Option<u32>,
    seen: Option<String>,
}

/// How long to wait after `failed`, in seconds.
pub fn wait(failed: &Failed) -> i64 {
    failed.wait.unwrap_or(EVERY).clamp(EVERY, LONGEST_WAIT)
}

/// What an address told.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub reports: Vec<Report>,
    /// Sites that couldn't be read.
    pub unread: usize,
}

/// What `text` tells, read at `now`.
pub fn read(text: &str, now: i64) -> Result<Told, Trouble> {
    let file = serde_json::from_value(FORMAT.open(text)?);
    let file: File = file.map_err(|_| Trouble::NotOurs(FORMAT.what))?;
    let all = file.sites.len();
    let read = |entry| report(serde_json::from_value(entry).ok()?, now);
    let reports: Vec<Report> = file.sites.into_iter().filter_map(read).collect();
    if reports.is_empty() && all > 0 {
        return Err(Trouble::Unreadable("sites"));
    }
    Ok(Told {
        unread: all - reports.len(),
        reports,
    })
}

fn report(entry: Entry, now: i64) -> Option<Report> {
    let data = universe();
    let system = match entry.system {
        System::Id(id) => data.systems.iter().find(|s| s.id == id)?.id,
        System::Name(name) => data.systems[data.find(&name)?].id,
    };
    let site = tidy_name(&entry.site);
    let (name, kind) = match (sites().find(&site), entry.kind) {
        (Some(named), kind) => (named.name, kind.unwrap_or(named.kind)),
        (None, Some(kind)) if !site.trim().is_empty() => (site, kind),
        _ => return None,
    };
    // One that can't be read isn't as good as none.
    let time = |text: Option<String>| match text {
        Some(text) => instant(&text).map(Some),
        None => Some(None),
    };
    let heard = time(entry.seen)?.unwrap_or(now).min(now);
    let back = time(entry.back)?;
    let respawn = entry.respawn_minutes.map(|m| i64::from(m) * 60);
    let state = match (entry.status, back) {
        (Some(Status::Available), _) => State::Available,
        (_, Some(back)) => State::Mined(Back::At(back)),
        (Some(Status::Mined), None) => State::Mined(Back::by(heard, respawn)),
        (None, None) => State::There,
    };
    Some(Report {
        system,
        name,
        kind,
        state,
        respawn,
        heard,
        since: None,
        id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    /// The one in the documentation.
    const EXAMPLE: &str = include_str!("../../docs/mining-sources.example.json");

    #[test]
    fn the_example() {
        let told = read(EXAMPLE, NOW).unwrap();
        assert_eq!(told.unread, 0);
        let states: Vec<State> = told.reports.iter().map(|r| r.state).collect();
        let at = State::Mined(Back::At(1_797_654_060));
        assert_eq!(states, [at, State::Available, State::There]);
        let first = &told.reports[0];
        assert_eq!((first.respawn, first.kind), (Some(36_000), Kind::Ore));
        assert!(first.heard < NOW);
        assert_eq!(told.reports[2].kind, Kind::Gas);
    }

    fn entry(entry: &str) -> Result<Told, Trouble> {
        read(
            &format!(r#"{{"dopamisk_mining":1,"sites":[{entry}]}}"#),
            NOW,
        )
    }

    #[test]
    fn what_is_left_out() {
        let site = r#""system":"Jita","site":"Veldspar Deposit""#;
        let state = |more: &str| entry(&format!("{{{site}{more}}}")).unwrap().reports[0].state;
        assert_eq!(state(""), State::There);
        let unknown = State::Mined(Back::Unknown);
        assert_eq!(state(r#","status":"mined""#), unknown);
        let by = State::Mined(Back::By(NOW + 3600));
        assert_eq!(state(r#","status":"mined","respawn_minutes":60"#), by);
        // Not from the future.
        let seen = format!(r#"{{{site},"seen":"2030-01-01T00:00:00Z"}}"#);
        assert_eq!(entry(&seen).unwrap().reports[0].heard, NOW);
    }

    #[test]
    fn a_bad_site_is_left_out_and_counted() {
        let good = r#"{"system":30000142,"site":"Veldspar Deposit"}"#;
        for bad in [
            r#"{"system":"Nowhere","site":"Veldspar Deposit"}"#,
            r#"{"system":"Jita","site":"Bob"}"#,
            r#"{"system":"Jita","site":"Veldspar Deposit","status":"maybe"}"#,
            r#"{"system":"Jita","site":"Veldspar Deposit","back":"soon"}"#,
            "7",
        ] {
            let told = entry(&format!("{good},{bad}")).unwrap();
            assert_eq!((told.reports.len(), told.unread), (1, 1), "{bad}");
            assert_eq!(entry(bad), Err(Trouble::Unreadable("sites")));
        }
        assert_eq!(entry("").unwrap().reports, []);
    }

    #[test]
    fn says_why_it_cannot_be_read() {
        assert_eq!(read("<html>", NOW), Err(Trouble::NotJson));
        assert_eq!(read("[]", NOW), Err(Trouble::NotOurs("mining sites")));
        assert_eq!(
            read(r#"{"sites":[]}"#, NOW),
            Err(Trouble::NotOurs("mining sites"))
        );
        let newer = r#"{"dopamisk_mining":2,"places":[]}"#;
        assert_eq!(read(newer, NOW), Err(Trouble::Newer));
    }

    #[test]
    fn waits_as_long_as_it_says() {
        let trouble = Trouble::Says(429);
        let wait = |wait| {
            super::wait(&Failed {
                trouble: trouble.clone(),
                wait,
            })
        };
        let waits = [None, Some(1), Some(900), Some(i64::MAX)].map(wait);
        assert_eq!(waits, [EVERY, EVERY, 900, LONGEST_WAIT]);
    }
}
