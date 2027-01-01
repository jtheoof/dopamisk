//! When the grid scan alerts: when a client's overview lists more entries
//! than it did, once for every client of a system that sees it.
//!
//! Unlike Local, the overview is per grid: two clients in one system may
//! be on different grids and see different things. So each client keeps
//! its own baseline, the highest count it had over the last
//! `alerts::SETTLE` (the same rules as Local: a wobble stays quiet, a lower
//! count that holds becomes the new baseline). A client that lists more
//! than its baseline alerts.
//!
//! For alerts that leave out rats the entries are read first, and a list
//! of nothing but rats stays quiet: see [`Count::is_news`].
//!
//! Each alerting tab has its own baselines: going from a tab listing 2 to
//! one listing 3 isn't 3 newcomers.
//!
//! Clients on one grid see a newcomer within a capture or two of each
//! other: a system's alerts on a tab within `ECHO` of the last one, and
//! for no more entries than it reported, are that same newcomer and stay
//! quiet.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::alerts::SETTLE;

/// How long after an alert the same count from another client of the
/// system is taken for the same arrival.
pub const ECHO: Duration = Duration::from_secs(4);

/// For how long a list that got no longer has to have more that may be a
/// pilot: a rat may be hard to read for a moment.
const STEADY: Duration = Duration::from_secs(3);

/// How many entries an overview lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub all: u32,
    /// Those read for sure as a ship somebody flies, and as an NPC. None
    /// where rats count as anything else does.
    pub ships: u32,
    pub rats: u32,
}

impl Count {
    /// Any of them may be anything.
    pub fn untold(all: u32) -> Count {
        Count {
            all,
            ..Count::default()
        }
    }

    /// Whether to alert, with at most `before` there until now: more ships,
    /// or more of anything unless all are rats. The ships by themselves, as
    /// one may come while rats die, and the list gets no longer.
    fn is_news(self, before: Count) -> bool {
        self.ships > before.ships || (self.all > before.all && self.all > self.rats)
    }

    /// Those that may be a pilot.
    fn others(self) -> u32 {
        self.all.saturating_sub(self.rats)
    }

    fn most(self, other: Count) -> Count {
        Count {
            all: self.all.max(other.all),
            ships: self.ships.max(other.ships),
            rats: self.rats.max(other.rats),
        }
    }

    /// "3 entries", "1 pilot, 3 rats".
    pub fn words(self) -> String {
        let rest = self.all.saturating_sub(self.ships + self.rats);
        words(self.ships, rest, self.rats)
    }
}

/// How many of each there are, without those there are none of.
pub fn words(pilots: u32, entries: u32, rats: u32) -> String {
    let each = [
        (pilots, "pilot", "pilots"),
        (entries, "entry", "entries"),
        (rats, "rat", "rats"),
    ];
    let each = each.into_iter().filter(|(n, ..)| *n > 0);
    let each = each.map(|(n, one, more)| format!("{n} {}", if n == 1 { one } else { more }));
    each.collect::<Vec<_>>().join(", ")
}

/// What a client's overview shows.
#[derive(Debug, Clone)]
pub struct Client {
    pub character: String,
    /// The solar system, if the Local log told us; clients with no known
    /// system are alerted on alone.
    pub system: Option<String>,
    /// The selected tab's name ("Tab N" when the user didn't name it).
    pub tab: Option<String>,
    /// Entries listed; `None` when a tab that doesn't alert is selected or
    /// the client has no recent frame: its baselines are kept as they were.
    pub entries: Option<Count>,
}

/// One notification to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// The system name, or the character's when the system is unknown.
    pub place: String,
    pub known_system: bool,
    /// The tab's name.
    pub tab: Option<String>,
    /// The most entries any of `characters` lists.
    pub entries: Count,
    /// One of them listed others already.
    pub grows: bool,
    /// The clients that see more than before, in input order.
    pub characters: Vec<String>,
}

/// What a client listed once.
struct Seen {
    at: Instant,
    count: Count,
    /// How many that may be a pilot are old news: there for `STEADY`, or
    /// alerted for.
    others: u32,
}

/// How many that may be a pilot are there for `STEADY` now.
fn steady(seen: &VecDeque<Seen>, now: Instant, count: Count) -> u32 {
    let Some(first) = seen.iter().rposition(|s| s.at + STEADY <= now) else {
        return 0;
    };
    let others = seen.range(first..).map(|s| s.count.others());
    others.fold(count.others(), u32::min)
}

/// A character or a place, and a saved tab's name (`None` unsaved).
type Key = (String, Option<String>);

#[derive(Default)]
pub struct Alerts {
    /// (Character, tab) -> its counts over the last `SETTLE`, oldest
    /// first. The latest is kept however old, so a client that went to
    /// another tab comes back to the count it left.
    seen: HashMap<Key, VecDeque<Seen>>,
    /// (Place, tab) -> when it last alerted, and for how many entries.
    last: HashMap<Key, (Instant, Count)>,
}

impl Alerts {
    /// Feed the current state of every client; returns what to send.
    pub fn update(&mut self, clients: &[Client], now: Instant) -> Vec<Alert> {
        self.seen
            .retain(|(character, _), _| clients.iter().any(|c| &c.character == character));
        self.last.retain(|_, (at, _)| *at + ECHO > now);

        // By place and tab, in order.
        let mut rising: Vec<(Key, Alert)> = Vec::new();
        for c in clients {
            let Some(entries) = c.entries else {
                continue;
            };
            let seen = self
                .seen
                .entry((c.character.clone(), c.tab.clone()))
                .or_default();
            while seen.len() > 1 && seen[0].at + SETTLE < now {
                seen.pop_front();
            }
            let baseline = seen.iter().map(|s| s.count);
            let baseline = baseline.fold(Count::default(), Count::most);
            // One in the place of a rat that died, and can't be read.
            let steady = steady(seen, now, entries);
            let known = seen.iter().map(|s| s.others).max().unwrap_or(0);
            let replaces = baseline.rats > 0 && steady > known;
            let is_news = replaces || entries.is_news(baseline);
            seen.push_back(Seen {
                at: now,
                count: entries,
                others: if is_news { entries.others() } else { steady },
            });
            if !is_news {
                continue;
            }
            let grows = baseline.all > baseline.rats;
            let (place, known) = match &c.system {
                Some(s) => (s.clone(), true),
                None => (c.character.clone(), false),
            };
            let key = (place, c.tab.clone());
            match rising.iter_mut().find(|r| r.0 == key) {
                Some((_, alert)) => {
                    if (entries.ships, entries.all) > (alert.entries.ships, alert.entries.all) {
                        alert.entries = entries;
                    }
                    alert.grows |= grows;
                    alert.characters.push(c.character.clone());
                }
                None => {
                    let alert = Alert {
                        place: key.0.clone(),
                        known_system: known,
                        tab: key.1.clone(),
                        entries,
                        grows,
                        characters: vec![c.character.clone()],
                    };
                    rising.push((key, alert));
                }
            }
        }

        let mut alerts = Vec::new();
        for (key, alert) in rising {
            let told = self.last.get(&key);
            if told.is_some_and(|&(_, n)| {
                !alert.entries.is_news(n) && alert.entries.others() <= n.others()
            }) {
                continue;
            }
            self.last.insert(key, (now, alert.entries));
            alerts.push(alert);
        }
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ms` milliseconds into a test.
    fn at(ms: u64) -> Instant {
        thread_local!(static START: Instant = Instant::now());
        START.with(|t| *t + Duration::from_millis(ms))
    }

    fn client(character: &str, system: Option<&str>, entries: Option<u32>) -> Client {
        Client {
            character: character.into(),
            system: system.map(Into::into),
            tab: None,
            entries: entries.map(Count::untold),
        }
    }

    fn on(tab: &str, mut c: Client) -> Client {
        c.tab = Some(tab.into());
        c
    }

    fn sent(alerts: &[Alert]) -> Vec<(&str, u32, Vec<&str>)> {
        alerts
            .iter()
            .map(|a| {
                (
                    a.place.as_str(),
                    a.entries.all,
                    a.characters.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn one_alert_for_a_grid_of_clients() {
        let mut alerts = Alerts::default();
        let grid = |a, b| [client("A", Some("X"), a), client("B", Some("X"), b)];
        assert!(alerts.update(&grid(Some(0), Some(0)), at(0)).is_empty());
        // A rat lands; A sees it first, B a capture later.
        let first = alerts.update(&grid(Some(1), Some(0)), at(1000));
        assert_eq!(sent(&first), [("X", 1, vec!["A"])]);
        assert!(!first[0].grows);
        assert!(alerts.update(&grid(Some(1), Some(1)), at(2000)).is_empty());
        // Both see the next one at once: one alert naming both.
        let next = alerts.update(&grid(Some(2), Some(2)), at(10_000));
        assert_eq!(sent(&next), [("X", 2, vec!["A", "B"])]);
        assert!(next[0].grows);
    }

    #[test]
    fn other_grids_of_a_system_alert_on_their_own() {
        let mut alerts = Alerts::default();
        let x = |a, b| {
            [
                client("A", Some("X"), Some(a)),
                client("B", Some("X"), Some(b)),
            ]
        };
        alerts.update(&x(3, 0), at(0));
        // A ratting with 3 rats; B, on another grid, gets its first.
        assert_eq!(
            sent(&alerts.update(&x(3, 1), at(10_000))),
            [("X", 1, vec!["B"])]
        );
        // Within ECHO of an alert, more entries than it reported still alert.
        assert_eq!(
            sent(&alerts.update(&x(3, 2), at(11_000))),
            [("X", 2, vec!["B"])]
        );
    }

    #[test]
    fn a_wobble_stays_quiet_a_new_arrival_after_settle_alerts() {
        let mut alerts = Alerts::default();
        let a = |n| [client("A", Some("X"), Some(n))];
        alerts.update(&a(2), at(0));
        // A row half scrolled out and back: nothing.
        assert!(alerts.update(&a(1), at(1000)).is_empty());
        assert!(alerts.update(&a(2), at(2000)).is_empty());
        // One killed, the lower count holds, then a new one lands.
        for s in 3..=40 {
            assert!(alerts.update(&a(1), at(s * 1000)).is_empty());
        }
        assert_eq!(
            sent(&alerts.update(&a(2), at(41_000))),
            [("X", 2, vec!["A"])]
        );
    }

    #[test]
    fn another_tab_keeps_the_baseline() {
        let mut alerts = Alerts::default();
        alerts.update(&[client("A", Some("X"), Some(2))], at(0));
        // On the Friendly tab for a while: no count.
        assert!(alerts
            .update(&[client("A", Some("X"), None)], at(60_000))
            .is_empty());
        // Back on the first tab: the same two, nothing new; a third alerts.
        assert!(alerts
            .update(&[client("A", Some("X"), Some(2))], at(61_000))
            .is_empty());
        assert_eq!(
            sent(&alerts.update(&[client("A", Some("X"), Some(3))], at(62_000))),
            [("X", 3, vec!["A"])]
        );
    }

    #[test]
    fn each_tab_has_its_own_baseline() {
        let mut alerts = Alerts::default();
        let a = |tab, n| [on(tab, client("A", Some("X"), Some(n)))];
        alerts.update(&a("Combat", 2), at(0));
        // Friendly lists 3 alts: new to that tab, it alerts once.
        let sent_now = alerts.update(&a("Friendly", 3), at(1000));
        assert_eq!(sent(&sent_now), [("X", 3, vec!["A"])]);
        assert_eq!(sent_now[0].tab.as_deref(), Some("Friendly"));
        // Back to Combat's 2, then Friendly's 3: nothing new on either.
        assert!(alerts.update(&a("Combat", 2), at(2000)).is_empty());
        assert!(alerts.update(&a("Friendly", 3), at(3000)).is_empty());
        // One more on Combat.
        assert_eq!(
            sent(&alerts.update(&a("Combat", 3), at(4000))),
            [("X", 3, vec!["A"])]
        );
    }

    #[test]
    fn unknown_systems_alert_alone() {
        let mut alerts = Alerts::default();
        let sent_now = alerts.update(
            &[
                client("A", None, Some(1)),
                client("B", None, Some(1)),
                client("C", Some("Y"), Some(0)),
            ],
            at(0),
        );
        assert_eq!(sent(&sent_now), [("A", 1, vec!["A"]), ("B", 1, vec!["B"])]);
        assert!(!sent_now[0].known_system);
    }

    /// A's overview with so many ships, rats, and what couldn't be read.
    fn read(ships: u32, rats: u32, unread: u32) -> [Client; 1] {
        let mut a = client("A", Some("X"), None);
        let all = ships + rats + unread;
        a.entries = Some(Count { all, ships, rats });
        [a]
    }

    #[test]
    fn rats_alone_stay_quiet_and_anything_else_alerts() {
        let mut alerts = Alerts::default();
        let mut words = |sees: [Client; 1], secs: u64| {
            let sent = alerts.update(&sees, at(secs * 1000));
            sent.first().map(|a| (a.entries.words(), a.grows))
        };
        let said = |words: &str, grows| Some((words.to_string(), grows));
        assert_eq!(words(read(0, 3, 0), 0), None);
        assert_eq!(words(read(0, 12, 0), 10), None);
        // A pilot with them.
        assert_eq!(words(read(1, 12, 0), 20), said("1 pilot, 12 rats", false));
        assert_eq!(words(read(1, 12, 0), 21), None);
        // One that can't be read.
        let unread = said("1 pilot, 1 entry, 12 rats", true);
        assert_eq!(words(read(1, 12, 1), 30), unread);
    }

    #[test]
    fn a_pilot_after_some_rats_died_alerts() {
        let mut alerts = Alerts::default();
        assert!(alerts.update(&read(0, 12, 0), at(0)).is_empty());
        assert!(alerts.update(&read(0, 5, 0), at(5000)).is_empty());
        // Fewer are listed than a moment ago.
        assert_eq!(alerts.update(&read(1, 4, 0), at(6000)).len(), 1);
        // Another one right after, while more rats die.
        assert_eq!(alerts.update(&read(2, 2, 0), at(7000)).len(), 1);
        assert!(alerts.update(&read(2, 2, 0), at(8000)).is_empty());
    }

    #[test]
    fn one_who_cant_be_read_in_the_place_of_a_rat_alerts() {
        // The seconds at which it alerts, seen once a second.
        let when = |sees: &dyn Fn(u64) -> [Client; 1]| -> Vec<u64> {
            let mut alerts = Alerts::default();
            let mut is_told = |s: &u64| !alerts.update(&sees(*s), at(s * 1000)).is_empty();
            (0..120).filter(|s| is_told(s)).collect()
        };
        let comes = |s| {
            if s < 10 {
                read(0, 12, 0)
            } else {
                read(0, 11, 1)
            }
        };
        assert_eq!(when(&comes), [13]);
        // With one there that can't be read either, and while rats die.
        let second = |s| match s {
            0..=9 => read(0, 11, 1),
            10..=19 => read(0, 9, 2),
            _ => read(0, 5, 2),
        };
        assert_eq!(when(&second), [0, 13]);
        // A rat that can't be read now and then.
        let blinks = |s| {
            if s % 5 > 2 {
                read(0, 11, 1)
            } else {
                read(0, 12, 0)
            }
        };
        assert_eq!(when(&blinks), [0; 0]);
        // Where rats count, a list that got no longer is no news.
        let counts = |s| {
            let mut a = read(0, 0, 0);
            a[0].entries = Some(Count::untold(if s < 60 && s % 5 > 0 { 3 } else { 5 }));
            a
        };
        assert_eq!(when(&counts), [0]);
    }
}
