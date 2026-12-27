//! Find Characters, on the Characters screen: the characters on this
//! computer that aren't on the list yet, from the EVE clients logged in
//! now and from EVE's logs of the last 30 days. It only suggests: the
//! list is the cycle order, so the player adds each one where it goes.
//!
//! [`look`] does the slow part (the window manager, the log folders) off
//! the UI thread; [`sort`] turns what it saw into what to offer, or why
//! there's nothing.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::eve_settings::layout::{Layout, Seen};

/// How far back the logs are read.
pub const DAYS: u64 = 30;

/// A character to offer, and how it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub when: When,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Its client is running.
    Now,
    /// Its newest log changed this many seconds before the search.
    Ago(u64),
}

impl When {
    pub fn label(self) -> String {
        const HOUR: u64 = 3600;
        const DAY: u64 = 24 * HOUR;
        match self {
            When::Now => "Logged in now".into(),
            When::Ago(s) if s < HOUR => "Seen in the last hour".into(),
            When::Ago(s) if s < 2 * HOUR => "Seen an hour ago".into(),
            When::Ago(s) if s < DAY => format!("Seen {} hours ago", s / HOUR),
            When::Ago(s) if s < 2 * DAY => "Seen a day ago".into(),
            When::Ago(s) => format!("Seen {} days ago", s / DAY),
        }
    }
}

/// Why there's nothing to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nothing {
    pub says: String,
    /// EVE's logs weren't found: the settings folder is set on Sync.
    pub no_logs: bool,
}

/// What a search saw, before the list is compared.
#[derive(Debug, Default)]
pub struct Looked {
    /// The characters in the EVE windows, or None if there's no telling
    /// on this desktop.
    pub clients: Option<Vec<String>>,
    /// The characters in the logs, or None if EVE's logs weren't found.
    pub seen: Option<Vec<Seen>>,
    pub at: Option<SystemTime>,
}

/// Look at the clients and the logs. Slow: not for the UI thread.
pub fn look(eve_settings_dir: Option<PathBuf>) -> Looked {
    let at = SystemTime::now();
    let since = at - Duration::from_secs(DAYS * 24 * 3600);
    let seen = Layout::discover(eve_settings_dir.as_deref())
        .ok()
        .map(|layout| layout.seen(since));
    Looked {
        clients: crate::waypoint::open_clients(),
        seen,
        at: Some(at),
    }
}

/// The characters to offer, those logged in first, then the most recently
/// seen, or why there are none. `listed` are those on the list already:
/// EVE names don't tell case apart, nor does the list.
pub fn sort(looked: &Looked, listed: &[String]) -> Result<Vec<Found>, Nothing> {
    let clients = looked.clients.iter().flatten().map(|name| Found {
        name: name.trim().to_string(),
        when: When::Now,
    });
    let at = looked.at.unwrap_or_else(SystemTime::now);
    let seen = looked.seen.iter().flatten().map(|s| Found {
        name: s.name.clone(),
        when: When::Ago(at.duration_since(s.at).unwrap_or_default().as_secs()),
    });
    let mut all: Vec<Found> = Vec::new();
    for found in clients.chain(seen) {
        // A client on character selection has no name.
        if !found.name.is_empty() && !all.iter().any(|f| f.name.eq_ignore_ascii_case(&found.name)) {
            all.push(found);
        }
    }
    let any = !all.is_empty();
    all.retain(|f| !listed.iter().any(|l| l.eq_ignore_ascii_case(&f.name)));
    if !all.is_empty() {
        return Ok(all);
    }
    if any {
        return Err(Nothing {
            says: format!(
                "Every character logged in now or seen in EVE's logs of the last {DAYS} days \
                 is already on the list."
            ),
            no_logs: false,
        });
    }
    let clients = match &looked.clients {
        Some(_) => "No EVE client is logged in with a character",
        None => "Dopamisk can't see EVE's clients on this desktop",
    };
    let logs = match &looked.seen {
        Some(_) => format!("EVE's logs name no character from the last {DAYS} days"),
        None => "EVE's logs weren't found".into(),
    };
    Err(Nothing {
        says: format!("{clients}, and {logs}."),
        no_logs: looked.seen.is_none(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looked(clients: Option<&[&str]>, seen: Option<&[(&str, u64)]>) -> Looked {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        Looked {
            clients: clients.map(|c| c.iter().map(|n| n.to_string()).collect()),
            seen: seen.map(|s| {
                s.iter()
                    .map(|(name, ago)| Seen {
                        id: 0,
                        name: name.to_string(),
                        at: at - Duration::from_secs(*ago),
                    })
                    .collect()
            }),
            at: Some(at),
        }
    }

    fn names(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn clients_first_then_the_logs_without_twice_the_same() {
        let l = looked(
            Some(&["Bo Second", ""]),
            Some(&[("Cy Third", 60), ("bo second", 600)]),
        );
        let found = sort(&l, &[]).unwrap();
        assert_eq!(names(&found), ["Bo Second", "Cy Third"]);
        assert_eq!(found[0].when, When::Now);
        assert_eq!(found[1].when, When::Ago(60));
    }

    #[test]
    fn leaves_out_those_on_the_list_in_any_case() {
        let l = looked(Some(&["Ana Prime"]), Some(&[("Bo Second", 60)]));
        let found = sort(&l, &["ana prime".into()]).unwrap();
        assert_eq!(names(&found), ["Bo Second"]);
    }

    #[test]
    fn says_why_nothing_was_found() {
        let listed = ["Ana Prime".to_string()];
        let all_there = sort(&looked(Some(&["Ana Prime"]), Some(&[])), &listed);
        assert!(all_there.unwrap_err().says.contains("already on the list"));
        let nothing = sort(&looked(Some(&[]), Some(&[])), &listed).unwrap_err();
        assert!(!nothing.no_logs);
        let nothing = nothing.says;
        assert!(
            nothing.starts_with("No EVE client is logged in"),
            "{nothing}"
        );
        assert!(
            nothing.contains("no character from the last 30 days"),
            "{nothing}"
        );
        let blind = sort(&looked(None, None), &listed).unwrap_err();
        assert!(blind.no_logs);
        let blind = blind.says;
        assert!(blind.contains("can't see EVE's clients"), "{blind}");
        assert!(blind.contains("logs weren't found"), "{blind}");
    }

    #[test]
    fn says_when_it_was_seen() {
        let said = [0, 3599, 3600, 7200, 86_399, 86_400, 172_800, 3 * 86_400 + 5]
            .map(|s| When::Ago(s).label());
        assert_eq!(
            said,
            [
                "Seen in the last hour",
                "Seen in the last hour",
                "Seen an hour ago",
                "Seen 2 hours ago",
                "Seen 23 hours ago",
                "Seen a day ago",
                "Seen 2 days ago",
                "Seen 3 days ago",
            ]
        );
        assert_eq!(When::Now.label(), "Logged in now");
    }
}
