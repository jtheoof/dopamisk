//! Sites in what was copied: the Probe Scanner's results, a sovereignty
//! hub's upgrades, or a table from a website or a spreadsheet. Any other
//! text is none of these and is dropped. It's looked at after the Intel
//! Scanner had its turn, so what that takes doesn't come here.
//!
//! The hub's upgrades are read as Rift does.

use super::book::{Report, State};
use super::columns::{read as read_table, Picks, Role};
use super::table::Table;
use crate::eve_data::sites::Named;
use crate::eve_data::{sites, universe};

/// A longer text than this isn't looked at: a table of a thousand sites is
/// a tenth of it.
const LONGEST: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Copied {
    Scan(Scan),
    /// A hub's upgrades that bring sites, maybe none: they replace those it
    /// had. The system by its EVE ID.
    Hub {
        system: u32,
        reports: Vec<Report>,
    },
    Table(Vec<Report>),
}

/// The Probe Scanner's results, which don't say of what system.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    pub sites: Vec<Named>,
    /// One result alone: the rest of them is as it was.
    pub single: bool,
    pub heard: i64,
}

impl Scan {
    /// What it says, if it's of `system`.
    pub fn reports(&self, system: u32) -> Vec<Report> {
        let report = |site: &Named| Report {
            system,
            name: site.name.clone(),
            kind: site.kind,
            state: State::Available,
            respawn: None,
            heard: self.heard,
        };
        self.sites.iter().map(report).collect()
    }
}

/// What `text`, copied at `now`, says of sites, if it does.
pub fn read(text: &str, now: i64) -> Option<Copied> {
    if text.len() > LONGEST || !text.contains('\t') {
        return None;
    }
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if let Some(results) = lines.iter().map(|l| result(l)).collect::<Option<Vec<_>>>() {
        let single = results.len() == 1;
        let sites: Vec<Named> = results
            .iter()
            .filter_map(|name| sites().find(name))
            .collect();
        // A list without any may be filtered: it doesn't say there are none.
        return (!sites.is_empty()).then_some(Copied::Scan(Scan {
            sites,
            single,
            heard: now,
        }));
    }
    hub(&lines, now).or_else(|| table(text, now))
}

/// The name of a Probe Scanner result, "" for one not scanned down: "ABC-123",
/// its group, its kind, its name, the signal and the distance.
fn result(line: &str) -> Option<&str> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [id, _, _, name, _, _] = fields[..] else {
        return None;
    };
    let (letters, digits) = id.trim().split_once('-')?;
    let is_id = letters.len() == 3
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && digits.len() == 3
        && digits.bytes().all(|b| b.is_ascii_digit());
    is_id.then_some(name)
}

/// "Sovereignty Hub HED-GP", then a line for each upgrade: a number, its
/// name, and whether it's online.
fn hub(lines: &[&str], now: i64) -> Option<Copied> {
    let title = lines[0].trim();
    if title.contains('\t') {
        return None;
    }
    let system = title.strip_prefix("Sovereignty Hub ");
    // In another language the system is the last word.
    let system = system.or_else(|| title.rsplit(' ').next());
    let system = universe().systems[universe().find(system?)?].id;
    fn upgrade<'a>(line: &&'a str) -> Option<(&'a str, &'a str)> {
        let fields: Vec<&str> = line.split('\t').collect();
        let [number, name, status] = fields[..] else {
            return None;
        };
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        is_number.then_some((name, status.trim()))
    }
    let upgrades: Vec<(&str, &str)> = lines[1..].iter().filter_map(upgrade).collect();
    if upgrades.is_empty() {
        return None;
    }
    let online = upgrades.iter().filter(|(_, status)| *status != "Offline");
    let named = online.filter_map(|(name, _)| sites().find(name));
    let reports = named.map(|site| Report {
        system,
        name: site.name,
        kind: site.kind,
        state: State::There,
        respawn: None,
        heard: now,
    });
    Some(Copied::Hub {
        system,
        reports: reports.collect(),
    })
}

/// A table of sites. The game's mining ledger and lists of items have
/// systems and ores in them too: there must be names of sites, or something
/// that says when they're back.
fn table(text: &str, now: i64) -> Option<Copied> {
    let reading = read_table(&Table::from_text(text)?, &Picks::default(), now);
    let reports = &reading.reports;
    let known = |r: &&Report| sites().find(&r.name).is_some_and(|n| n.known);
    let known = reports.iter().filter(known).count();
    let timed = reading.column(Role::Left).is_some()
        || reading.statuses.iter().any(|(_, means)| means.is_some());
    let is_one = !reports.is_empty() && (known * 2 >= reports.len() || timed);
    is_one.then_some(Copied::Table(reading.reports))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;
    use crate::scanner::parse;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    const HED: u32 = 30001161;

    const SCAN: &str = "\
        ABC-123\tCosmic Anomaly\tOre Site\tLarge Veldspar Deposit\t100.0%\t3.23 AU\r\n\
        DEF-456\tCosmic Anomaly\tCombat Site\tGuristas Haven\t100.0%\t12.01 AU\r\n\
        GHI-789\tCosmic Signature\t\t\t0.0%\t7.50 AU\r\n\
        JKL-012\tCosmic Anomaly\tOre Site\tSmall Mercoxit Deposit\t100.0%\t8,342 km\r\n";

    #[test]
    fn probe_scanner_results() {
        let Some(Copied::Scan(scan)) = read(SCAN, NOW) else {
            panic!("not read")
        };
        let names: Vec<&str> = scan.sites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Large Veldspar Deposit", "Small Mercoxit Deposit"]);
        assert!(!scan.single);
        let reports = scan.reports(HED);
        assert_eq!((reports[1].system, reports[1].kind), (HED, Kind::Mercoxit));
        assert_eq!(reports[1].state, State::Available);
        let first = SCAN.lines().next().unwrap();
        assert!(matches!(read(first, NOW), Some(Copied::Scan(s)) if s.single));
        // Nothing to mine in it.
        assert_eq!(read(SCAN.lines().nth(1).unwrap(), NOW), None);
    }

    #[test]
    fn a_hubs_upgrades() {
        let text = "Sovereignty Hub HED-GP\n\
                    1\tIsogen Prospecting Array 3\tOnline\n\
                    2\tPyerite Prospecting Array 1\tOffline\n\
                    3\tMajor Threat Detection Array 2\tOnline\n";
        let Some(Copied::Hub { system, reports }) = read(text, NOW) else {
            panic!("not read")
        };
        assert_eq!(system, HED);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].name, "Isogen Prospecting Array 3");
        assert_eq!(reports[0].state, State::There);
        // It has no more of them: what was known of it is over.
        let none = "Sovereignty Hub HED-GP\n1\tMajor Threat Detection Array 2\tOnline";
        assert!(matches!(read(none, NOW), Some(Copied::Hub { reports, .. }) if reports.is_empty()));
    }

    #[test]
    fn a_table() {
        let text = "System\tSite\tNext\nJita\tVeldspar Deposit\t2h\nAmarr\tOmber\t-\n";
        assert!(matches!(read(text, NOW), Some(Copied::Table(r)) if r.len() == 2));
    }

    #[test]
    fn other_text_is_not_about_sites() {
        for text in [
            "",
            "Jita\nVeldspar Deposit",
            // The mining ledger, and assets.
            "Date\tType\tAmount\tSystem\n2026.12.18\tVeldspar\t12000\tJita\n\
             2026.12.17\tBlue Ice\t40\tAmarr",
            "Veldspar\t12000\tAsteroid\t1,200 m3\tJita",
            "Jita\t12\nAmarr\t3",
            "Sovereignty Hub HED-GP",
            "Meeting at\nJita\n1\ttwo",
            "[ 2026.12.18 12:00:00 ]\tAna Prime > Jita Veldspar",
        ] {
            assert_eq!(read(text, NOW), None, "{text:?}");
        }
    }

    /// What the Intel Scanner takes and what's read here don't overlap.
    #[test]
    fn the_scanner_takes_none_of_them() {
        let table = "System\tSite\nJita\tVeldspar Deposit";
        let hub = "Sovereignty Hub HED-GP\n1\tIsogen Prospecting Array 3\tOnline";
        for text in [SCAN, table, hub] {
            assert_eq!(parse::read(text), None);
        }
        let dscan = "587\tBob's Rifter\tRifter\t1,234 km";
        assert_eq!(read(dscan, NOW), None);
    }
}
