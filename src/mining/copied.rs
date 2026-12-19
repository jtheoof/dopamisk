//! Sites in what was copied: the Probe Scanner's results, a sovereignty
//! hub's upgrades, or a table from a website or a spreadsheet. Any other
//! text is none of these and is dropped. A table is taken as a whole or not
//! at all: a few of its sites would look like all there are. It's looked at after the Intel
//! Scanner had its turn, so what that takes doesn't come here.
//!
//! The hub's upgrades are read as Rift does.

use super::book::{Report, State, MOST};
use super::columns::{read as read_table, Picks, Reading, Role};
use super::html;
use super::table::{system_in, Table};
use crate::eve_data::sites::Named;
use crate::eve_data::{sites, universe};
use std::collections::BTreeSet;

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
    /// A table of sites, but not all of it could be read.
    Unclear,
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

/// What `text`, copied at `now`, says of sites, if it does. `html`: the same
/// as a piece of a page, if it was copied from one. It's only asked for if
/// the text may be a table of sites.
pub fn read(text: &str, html: impl FnOnce() -> Option<String>, now: i64) -> Option<Copied> {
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
    hub(&lines, now).or_else(|| table(text, html, now))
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

/// A table of sites.
fn table(text: &str, html: impl FnOnce() -> Option<String>, now: i64) -> Option<Copied> {
    let cells = text.split(['\t', '\n']).map(str::trim);
    let cells: Vec<&str> = cells.filter(|c| !c.is_empty()).collect();
    let named: Vec<Named> = cells.iter().filter_map(|c| sites().find(c)).collect();
    if named.is_empty() {
        return None;
    }
    let systems: BTreeSet<usize> = cells.iter().filter_map(|c| system_in(c)).collect();
    if systems.is_empty() {
        return None;
    }
    let read = |table: Table| {
        let reading = read_table(&table, &Picks::default(), now);
        (is_of_sites(&reading), table, reading)
    };
    let tables = html().and_then(|html| html::tables(&html));
    let tables: Vec<_> = tables.into_iter().flatten().map(read).collect();
    if tables.iter().any(|(of_sites, ..)| *of_sites) {
        // One without systems may have them above it, as a title.
        let whole = |(of_sites, table, reading): &(bool, Table, Reading)| match of_sites {
            true => is_whole(table, reading),
            false => table.rows.iter().all(|row| known_in(row).is_empty()),
        };
        let whole = tables.iter().all(whole);
        let tables = tables.into_iter().filter(|(of_sites, ..)| *of_sites);
        let reports = tables.flat_map(|(_, _, reading)| reading.reports);
        return Some(all_or_none(whole, reports.collect()));
    }
    if let Some((true, table, reading)) = Table::from_text(text).map(read) {
        // Where its rows end may be a guess. A wrong one loses sites.
        let all = Table::is_plain(text) || reading.reports.len() >= named.len();
        let whole = all && is_whole(&table, &reading);
        return Some(all_or_none(whole, reading.reports));
    }
    let known = named.iter().filter(|n| n.known).count();
    (known > 1 && systems.len() > 1).then_some(Copied::Unclear)
}

/// The game's mining ledger and lists of items have systems and ores in them
/// too: there must be names of sites, or something that says when they're
/// back.
fn is_of_sites(reading: &Reading) -> bool {
    let reports = &reading.reports;
    let known = reports.iter().filter(|r| is_known(&r.name)).count();
    let timed = reading.column(Role::Left).is_some()
        || reading.statuses.iter().any(|(_, means)| means.is_some());
    !reports.is_empty() && (known * 2 >= reports.len() || timed)
}

fn all_or_none(whole: bool, reports: Vec<Report>) -> Copied {
    match whole && reports.len() <= MOST {
        true => Copied::Table(reports),
        false => Copied::Unclear,
    }
}

/// Whether nothing in the table that should be a site was left out.
fn is_whole(table: &Table, reading: &Reading) -> bool {
    if reading.unread > 0 || table.is_cut {
        return false;
    }
    let mut reports = reading.reports.iter();
    table.rows.iter().zip(&reading.given).all(|(row, given)| {
        let read = reports.by_ref().take(given.unwrap_or(0));
        let read: Vec<&str> = read.map(|r| r.name.as_str()).collect();
        let names_one = |cell: &String| cell.lines().any(|l| sites().find(l).is_some());
        let lost = match given {
            // A row may have been taken for the titles.
            None => reading
                .column(Role::Site)
                .is_some_and(|c| names_one(&row[c])),
            Some(0) => row.iter().any(names_one),
            // What else it says of ores isn't a site.
            Some(_) => false,
        };
        !lost
            && known_in(row)
                .iter()
                .all(|name| read.contains(&name.as_str()))
    })
}

/// The sites of the game that a row names.
fn known_in(row: &[String]) -> Vec<String> {
    let lines = row.iter().flat_map(|cell| cell.lines());
    let named = lines.filter_map(|l| sites().find(l)).filter(|n| n.known);
    named.map(|n| n.name).collect()
}

fn is_known(name: &str) -> bool {
    sites().find(name).is_some_and(|n| n.known)
}

#[cfg(test)]
mod tests {
    use super::super::book::Back;
    use super::*;
    use crate::eve_data::sites::Kind;
    use crate::scanner::parse;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    const HED: u32 = 30001161;

    /// Not from a page.
    fn read(text: &str, now: i64) -> Option<Copied> {
        super::read(text, || None, now)
    }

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

    /// As Chromium copies a page whose cells have several lines, a picture
    /// and buttons: the text runs them together.
    const PAGE: &str = "\
        Home Digs\nSystem\tDig Site\tTakes\tStatus\tNext\tActions\n\
        Enormous Mercoxit Deposit\t\nHED-GP\nCatch\nEnormous Mercoxit Deposit\n1150 min\t\n\
        Mined Out\n11h 16m 15s\nClear\n\
        Pyerite Prospecting Array 3\t\nHED-GP\nCatch\nPyerite Prospecting Array 3\n600 min\t\n\
        Up\n-\tMark\n\
        Enormous Mercoxit Deposit\t\nV-3YG7\nCatch\nEnormous Mercoxit Deposit\n1150 min\t\n\
        Mined Out\n4h 21m 21s\nClear\n\
        Ice Belt - White Glaze\t\nV-3YG7\nCatch\nIce Belt - White Glaze\n360 min\t\nUp\n-\tMark\n";

    fn page(rows: &[[&str; 5]]) -> String {
        let row = |[system, site, takes, status, next]: &[&str; 5]| {
            format!(
                "<tr><td><img alt=\"{site}\"></td><td><div>{system}</div><div>Catch</div></td>\
                 <td><div>{site}</div></td><td>{takes}</td><td><b>{status}</b></td>\
                 <td><div>{next}</div></td><td><button>Mark</button></td></tr>"
            )
        };
        let rows: String = rows.iter().map(row).collect();
        format!(
            "<nav>Home</nav><table><tr><th></th><th>System</th><th>Dig Site</th><th>Takes</th>\
             <th>Status</th><th>Next</th><th>Actions</th></tr>{rows}</table>"
        )
    }

    const ROWS: [[&str; 5]; 4] = [
        [
            "HED-GP",
            "Enormous Mercoxit Deposit",
            "1150 min",
            "Mined Out",
            "11h 16m 15s",
        ],
        [
            "HED-GP",
            "Pyerite Prospecting Array 3",
            "600 min",
            "Up",
            "-",
        ],
        [
            "V-3YG7",
            "Enormous Mercoxit Deposit",
            "1150 min",
            "Mined Out",
            "4h 21m 21s",
        ],
        ["V-3YG7", "Ice Belt - White Glaze", "360 min", "Up", "-"],
    ];

    #[test]
    fn a_page_with_cells_of_several_lines() {
        let Some(Copied::Table(reports)) = super::read(PAGE, || Some(page(&ROWS)), NOW) else {
            panic!("not read")
        };
        assert_eq!(reports.len(), 4);
        assert_eq!(
            reports[2].state,
            State::Mined(Back::At(NOW + 4 * 3600 + 21 * 60 + 21))
        );
        assert_eq!(reports[2].respawn, Some(1150 * 60));
        assert_eq!(reports[3].state, State::Available);
        // Two tables on one page are both read.
        let two = page(&ROWS[..2]) + &page(&ROWS[2..]);
        let read = super::read(PAGE, || Some(two), NOW);
        assert!(matches!(read, Some(Copied::Table(r)) if r.len() == 4));
    }

    /// A few of many, without a word, would be wrong.
    #[test]
    fn all_of_a_table_or_none() {
        assert_eq!(read(PAGE, NOW), Some(Copied::Unclear));
        let mut rows = ROWS;
        rows[3][0] = "Nowhere";
        let read_page = |rows: &[[&str; 5]]| super::read(PAGE, || Some(page(rows)), NOW);
        assert_eq!(read_page(&rows), Some(Copied::Unclear));
        rows = ROWS;
        rows[1][1] = "Some Other Thing";
        assert_eq!(read_page(&rows), Some(Copied::Unclear));
        let table = |rows: &str| format!("<table><tr><th>System<th>Site<th>Other{rows}</table>");
        let read_html = |html: String| super::read(PAGE, || Some(html), NOW);
        let good = "<tr><td>Jita<td>Veldspar Deposit<td><tr><td>Amarr<td>Omber Deposit<td>Omber";
        let read = read_html(table(good));
        assert!(matches!(read, Some(Copied::Table(r)) if r.len() == 2));
        for lost in [
            // A site said twice doesn't make up for one that's lost.
            "<tr><td>Jita<td>Omber Deposit<br>Omber Deposit<td>\
             <tr><td>Amarr<td>Omber Deposit<td>Veldspar Deposit",
            // No name of the game's, and not in its column.
            "<tr><td>Dodixie<td><td>Fine Omber Place",
        ] {
            let read = read_html(table(&format!("{good}{lost}")));
            assert_eq!(read, Some(Copied::Unclear), "{lost}");
        }
        // The first row isn't titles.
        let first = format!("<table><tr><td>Nowhere<td>Fine Omber Place<td>{good}</table>");
        assert_eq!(read_html(first), Some(Copied::Unclear));
        // The system is above the table.
        let other = "<h2>Rens</h2><table><tr><td>Veldspar Deposit<td>1h</table>";
        assert_eq!(read_html(table(good) + other), Some(Copied::Unclear));
        // More than what's kept of a cell, and of a source.
        let long = "Veldspar Deposit<br>".repeat(40);
        let long = table(&format!("{good}<tr><td>Rens<td>{long}<td>"));
        assert_eq!(read_html(long), Some(Copied::Unclear));
        let many = table(&good.repeat(MOST / 2 + 1));
        assert_eq!(read_html(many), Some(Copied::Unclear));
        let text =
            "System\tSite\nJita\tVeldspar Deposit\nNowhere\tOmber Deposit\nAmarr\tOmber Deposit";
        assert_eq!(super::read(text, || None, NOW), Some(Copied::Unclear));
    }

    /// The text is enough to know that the rest is no business of ours.
    #[test]
    fn a_page_is_only_asked_for_if_it_may_be_one() {
        for text in [
            "Jita\tnice\nAmarr\ttoo",
            "Veldspar Deposit\tnice",
            "a\tb",
            "Jita",
        ] {
            let never = || panic!("asked for {text:?}");
            assert_eq!(super::read(text, never, NOW), None);
        }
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
