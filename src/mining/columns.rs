//! Which column of a table says what, and the sites in it.
//!
//! It's told by what's in the cells, so neither their order, their titles
//! nor the website's language matter: systems and sites have names the game
//! knows, how long a site takes to come back is the same wherever it is, a
//! timer isn't. Which status means mined out shows in the rows with a
//! timer. Titles and a few words decide where that isn't enough, and the
//! user has the last word ([`Picks`]).

use super::book::{Back, Report, State};
use super::table::{system_in, Table, LINES};
use super::time::{duration, instant, unit_in};
use crate::eve_data::sites::{has_words, key, Named};
use crate::eve_data::{sites, universe};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// What a column says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    Site,
    Status,
    /// How long until it's back, or when that is.
    Left,
    /// How long it takes to come back.
    Respawn,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::System,
        Role::Site,
        Role::Status,
        Role::Left,
        Role::Respawn,
    ];
}

/// What the user corrected. Columns by [`Reading::titles`]; "" for none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub respawn: Option<String>,
    /// Statuses, as in [`Reading::statuses`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub available: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mined: Vec<String>,
}

impl Picks {
    pub fn of(&self, role: Role) -> Option<&String> {
        match role {
            Role::System => self.system.as_ref(),
            Role::Site => self.site.as_ref(),
            Role::Status => self.status.as_ref(),
            Role::Left => self.left.as_ref(),
            Role::Respawn => self.respawn.as_ref(),
        }
    }

    pub fn pick(&mut self, role: Role, title: Option<String>) {
        *match role {
            Role::System => &mut self.system,
            Role::Site => &mut self.site,
            Role::Status => &mut self.status,
            Role::Left => &mut self.left,
            Role::Respawn => &mut self.respawn,
        } = title;
    }
}

/// Why there are no sites in a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Systems,
    Sites,
    /// There are both, but never in one row.
    Rows,
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Missing::Systems => "No column has the names of systems.",
            Missing::Sites => "No column has the names of ore, ice or gas sites.",
            Missing::Rows => "No row has both a system and a site.",
        })
    }
}

/// What a table says.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The columns, by their titles where they have one of their own.
    pub titles: Vec<String>,
    columns: [Option<usize>; 5],
    /// What the status column says, and whether that's available; None if
    /// it can't be told.
    pub statuses: Vec<(String, Option<bool>)>,
    pub reports: Vec<Report>,
    /// Rows with a system or a site, but not both.
    pub unread: usize,
    /// How many `reports` each row of the table gave; None for its titles.
    pub given: Vec<Option<usize>>,
    pub missing: Option<Missing>,
}

impl Reading {
    pub fn column(&self, role: Role) -> Option<usize> {
        self.columns[role as usize]
    }
}

/// The table with the most sites, read. None if there are no tables.
pub fn read_best(tables: &[Table], picks: &Picks, heard: i64) -> Option<(usize, Reading)> {
    let readings = tables.iter().map(|t| read(t, picks, heard)).enumerate();
    // The first of equals.
    readings.rev().max_by_key(|(_, r)| r.reports.len())
}

/// What `table` said at `heard`.
pub fn read(table: &Table, picks: &Picks, heard: i64) -> Reading {
    let width = table.rows.first().map_or(0, Vec::len);
    let untitled: Vec<String> = (1..=width).map(|n| format!("Column {n}")).collect();
    let guess = Cells::new(&table.rows, width, heard).system();
    // The titles are above the systems.
    let titled = guess.is_some_and(|c| {
        let first = &table.rows[0];
        system_in(&first[c]).is_none() && first.iter().any(|c| !c.is_empty())
    });
    let (titles, body) = if titled {
        let mut titles = untitled;
        let first = &table.rows[0];
        for (i, title) in titles.iter_mut().enumerate() {
            let own = first.iter().filter(|t| **t == first[i]).count() == 1;
            if own && !first[i].is_empty() {
                *title = first[i].replace('\n', " ");
            }
        }
        (titles, &table.rows[1..])
    } else {
        (untitled, &table.rows[..])
    };
    let mut cells = Cells::new(body, width, heard);
    cells.titles = titles.clone();

    // What the user picked, if this table has it.
    let picked = |role: Role| {
        let title = picks.of(role)?;
        match titles.iter().position(|t| t == title) {
            Some(column) => Some(Some(column)),
            None if title.is_empty() => Some(None),
            None => None,
        }
    };
    let mut columns = [None; 5];
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for role in Role::ALL {
        if let Some(column) = picked(role) {
            columns[role as usize] = column;
            taken.extend(column);
        }
    }
    let mut settle = |role: Role, taken: &mut BTreeSet<usize>, found: Option<usize>| {
        if picked(role).is_none() {
            columns[role as usize] = found;
            taken.extend(found);
        }
        columns[role as usize]
    };
    let found = guess.filter(|c| !taken.contains(c));
    let system = settle(Role::System, &mut taken, found);
    let found = cells.site(&taken);
    let site = settle(Role::Site, &mut taken, found);
    let found = cells.respawn(&taken, site);
    let respawn = settle(Role::Respawn, &mut taken, found);
    let found = cells.left(&taken);
    let left = settle(Role::Left, &mut taken, found);
    let found = cells.status(&taken, left);
    let status = settle(Role::Status, &mut taken, found);

    let mut reading = Reading {
        titles,
        columns,
        statuses: status.map_or(Vec::new(), |c| cells.meanings(c, left, picks)),
        reports: Vec::new(),
        unread: 0,
        given: if titled { vec![None] } else { Vec::new() },
        missing: None,
    };
    let mut before: Option<usize> = None;
    for row in body {
        let cell = |column: Option<usize>| column.map_or("", |c| row[c].as_str());
        let named = sites_in(cell(site));
        let mut at = system_in(cell(system));
        // A cell over several rows is only in the first.
        if cell(system).is_empty() && !named.is_empty() {
            at = before;
        }
        before = at;
        let Some(at) = at.filter(|_| !named.is_empty()) else {
            // One that says there's nothing there isn't lost.
            let names = at.is_some() && !cell(site).is_empty();
            reading.unread += usize::from(names || !named.is_empty());
            reading.given.push(Some(0));
            continue;
        };
        let respawn = respawn.and_then(|c| cells.duration(c, &row[c]));
        let status = status.map(|c| value(&row[c]));
        let status = status.and_then(|v| reading.statuses.iter().find(|s| s.0 == v)?.1);
        let state = match left.map(|c| cells.time(c, &row[c])) {
            // Words that say so count more than a time, which may be of
            // something else.
            _ if status == Some(true) => State::Available,
            Some(Time::In(0)) => State::Available,
            Some(Time::In(secs)) => State::Mined(Back::At(heard + secs)),
            Some(Time::At(time)) if time <= heard => State::Available,
            Some(Time::At(time)) => State::Mined(Back::At(time)),
            _ if status == Some(false) => State::Mined(Back::by(heard, respawn)),
            Some(Time::None) if reading.statuses.is_empty() => State::Available,
            Some(Time::Other) if reading.statuses.is_empty() => {
                match left.and_then(|c| meaning(&row[c])) {
                    Some(true) => State::Available,
                    Some(false) => State::Mined(Back::by(heard, respawn)),
                    None => State::There,
                }
            }
            _ => State::There,
        };
        reading.given.push(Some(named.len()));
        for site in named {
            reading.reports.push(Report {
                system: universe().systems[at].id,
                name: site.name,
                kind: site.kind,
                state,
                respawn,
                heard,
                since: None,
                id: None,
            });
        }
    }
    reading.missing = match (&reading.reports[..], system, site) {
        ([], None, _) => Some(Missing::Systems),
        ([], _, None) => Some(Missing::Sites),
        ([], ..) => Some(Missing::Rows),
        _ => None,
    };
    reading
}

/// The sites a cell names: one, or one on each line.
fn sites_in(cell: &str) -> Vec<Named> {
    let lines = cell.lines().take(LINES);
    let lines: Vec<Named> = lines.filter_map(|l| sites().find(l)).collect();
    if lines.is_empty() {
        sites().find(cell).into_iter().collect()
    } else {
        lines
    }
}

/// A status without what changes in it.
fn value(cell: &str) -> String {
    let words = cell.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut value = String::new();
    for c in words.chars() {
        match c {
            '0'..='9' if value.ends_with('#') => {}
            '0'..='9' => value.push('#'),
            c => value.push(c),
        }
    }
    value
}

/// Whether a status says the site is available, by its words alone.
fn meaning(status: &str) -> Option<bool> {
    const MINED: [&str; 34] = [
        "mined",
        "mined out",
        "depleted",
        "respawning",
        "cleared",
        "gone",
        "empty",
        "down",
        "unavailable",
        "not available",
        "not up",
        "inactive",
        "cooldown",
        "despawned",
        "abgebaut",
        "erschöpft",
        "leer",
        "nicht verfügbar",
        "épuisé",
        "épuisée",
        "vide",
        "non disponible",
        "indisponible",
        "agotado",
        "agotada",
        "vacío",
        "no disponible",
        "добыто",
        "выработан",
        "недоступно",
        "недоступен",
        "枯渇",
        "已采空",
        "고갈",
    ];
    const AVAILABLE: [&str; 22] = [
        "available",
        "up",
        "ready",
        "active",
        "spawned",
        "respawned",
        "open",
        "now",
        "live",
        "verfügbar",
        "bereit",
        "aktiv",
        "disponible",
        "actif",
        "activo",
        "доступно",
        "доступен",
        "активен",
        "利用可能",
        "可用",
        "이용 가능",
        "있음",
    ];
    let key = key(status);
    let says = |words: &[&str]| words.iter().any(|w| has_words(&key, w));
    if says(&MINED) {
        return Some(false);
    }
    if says(&AVAILABLE) || status.contains(['✓', '✔', '✅']) {
        return Some(true);
    }
    let crossed = status.contains(['✗', '✘', '❌']);
    crossed.then_some(false)
}

/// What a cell says of the time.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Time {
    In(i64),
    At(i64),
    None,
    Other,
}

const LEFT: [&str; 14] = [
    "in",
    "left",
    "remaining",
    "until",
    "eta",
    "back",
    "next",
    "timer",
    "countdown",
    "restzeit",
    "verbleibend",
    "restant",
    "restante",
    "осталось",
];
const RESPAWN: [&str; 9] = [
    "respawn",
    "respawn time",
    "cycle",
    "interval",
    "every",
    "takes",
    "duration",
    "dauer",
    "durée",
];
const STATUS: [&str; 6] = ["status", "state", "estado", "état", "zustand", "статус"];

/// The rows below the titles, to find out what each column is.
struct Cells<'a> {
    rows: &'a [Vec<String>],
    width: usize,
    heard: i64,
    titles: Vec<String>,
}

impl<'a> Cells<'a> {
    fn new(rows: &'a [Vec<String>], width: usize, heard: i64) -> Self {
        Cells {
            rows,
            width,
            heard,
            titles: vec![String::new(); width],
        }
    }

    fn column(&self, c: usize) -> impl Iterator<Item = &'a str> {
        self.rows.iter().map(move |r| r[c].as_str())
    }

    fn title_says(&self, c: usize, words: &[&str]) -> bool {
        let title = key(&self.titles[c]);
        words.iter().any(|w| has_words(&title, w))
    }

    /// Of the columns not `taken`, the best by `score`, the first of equals.
    fn best<S: PartialOrd>(
        &self,
        taken: &BTreeSet<usize>,
        score: impl Fn(usize) -> Option<S>,
    ) -> Option<usize> {
        let mut best: Option<(S, usize)> = None;
        for c in (0..self.width).filter(|c| !taken.contains(c)) {
            let Some(score) = score(c) else { continue };
            if best.as_ref().is_none_or(|(most, _)| score > *most) {
                best = Some((score, c));
            }
        }
        best.map(|(_, c)| c)
    }

    /// With the most systems, if most of what's in it is.
    fn system(&self) -> Option<usize> {
        self.best(&BTreeSet::new(), |c| {
            let filled = self.column(c).filter(|t| !t.is_empty()).count();
            let systems = self.column(c).filter(|t| system_in(t).is_some()).count();
            // The title may be among them.
            (systems > 0 && systems * 2 + 1 >= filled).then_some(systems)
        })
    }

    fn site(&self, taken: &BTreeSet<usize>) -> Option<usize> {
        self.best(taken, |c| {
            let filled = self.column(c).filter(|t| !t.is_empty()).count();
            let named: Vec<Vec<Named>> = self.column(c).map(sites_in).collect();
            let sites = named.iter().filter(|n| !n.is_empty()).count();
            let known = named.iter().flatten().filter(|n| n.known).count();
            (sites > 0 && sites * 2 >= filled).then_some(sites + known)
        })
    }

    fn duration(&self, c: usize, cell: &str) -> Option<i64> {
        duration(cell, unit_in(&self.titles[c]))
    }

    fn time(&self, c: usize, cell: &str) -> Time {
        if !cell.chars().any(char::is_alphanumeric) {
            return Time::None;
        }
        let secs = self.duration(c, cell).map(Time::In);
        let secs = secs.or_else(|| instant(cell).map(Time::At));
        secs.unwrap_or(Time::Other)
    }

    /// Whether a column has times, and at most a few words beside them.
    fn has_times(&self, c: usize) -> bool {
        let mut words = BTreeSet::new();
        let mut times = 0;
        for cell in self.column(c) {
            match self.time(c, cell) {
                Time::In(_) | Time::At(_) => times += 1,
                Time::Other => {
                    words.insert(value(cell));
                }
                Time::None => {}
            }
        }
        times > 0 && words.len() <= 3
    }

    /// Whether a column could be how long sites take to come back: there
    /// for all of them, the same for the same site, whole minutes.
    fn is_steady(&self, c: usize, site: Option<usize>) -> bool {
        let mut of: HashMap<&str, i64> = HashMap::new();
        self.rows.iter().all(|row| {
            let Some(secs) = self.duration(c, &row[c]) else {
                // Of a row that isn't a site's.
                return site.is_some_and(|s| sites_in(&row[s]).is_empty());
            };
            let same = site.is_none_or(|s| *of.entry(&row[s]).or_insert(secs) == secs);
            secs > 0 && secs % 60 == 0 && same
        })
    }

    fn respawn(&self, taken: &BTreeSet<usize>, site: Option<usize>) -> Option<usize> {
        self.best(taken, |c| {
            if !self.has_times(c) || !self.is_steady(c, site) {
                return None;
            }
            let left = self.title_says(c, &LEFT);
            let mut times = self.column(c).filter_map(|t| self.duration(c, t));
            let round = times.all(|s| s % 300 == 0);
            let says = self.title_says(c, &RESPAWN) && !left;
            (says || (round && !left)).then_some(says)
        })
    }

    fn left(&self, taken: &BTreeSet<usize>) -> Option<usize> {
        self.best(taken, |c| {
            if !self.has_times(c) {
                return None;
            }
            let says = self.title_says(c, &LEFT);
            let times = || self.column(c).map(|t| self.time(c, t));
            // When it was mined is all over.
            let ahead = times().any(|t| match t {
                Time::In(_) => true,
                Time::At(at) => at > self.heard,
                _ => false,
            });
            // Only what's mined out has one.
            let gaps = times().any(|t| matches!(t, Time::None | Time::Other));
            (says || ahead).then_some((says, gaps))
        })
    }

    fn status(&self, taken: &BTreeSet<usize>, left: Option<usize>) -> Option<usize> {
        self.best(taken, |c| {
            let values: BTreeSet<String> = self.column(c).map(value).collect();
            let filled = self.column(c).filter(|t| !t.is_empty()).count();
            if values.len() > 5 || filled * 2 < self.rows.len() {
                return None;
            }
            let says = self.title_says(c, &STATUS);
            let words = values.iter().filter(|v| meaning(v).is_some()).count();
            let learned = left.map_or(Vec::new(), |l| self.learned(c, l));
            // "Say it's mined", on what's available: not a status but a button.
            let contrary = learned
                .iter()
                .any(|(v, available)| meaning(v).is_some_and(|m| m != *available));
            let both = learned.iter().any(|l| l.1) && learned.iter().any(|l| !l.1);
            (!contrary && (words > 0 || both)).then_some((says, words, both))
        })
    }

    /// Which values of column `c` mean available, by whether their rows have
    /// a timer in `left`. Nothing if it doesn't go together.
    fn learned(&self, c: usize, left: usize) -> Vec<(String, bool)> {
        let mut rows: HashMap<String, (usize, usize)> = HashMap::new();
        for row in self.rows.iter().filter(|r| !r[c].is_empty()) {
            let (timers, others) = rows.entry(value(&row[c])).or_default();
            match self.time(left, &row[left]) {
                Time::In(secs) if secs > 0 => *timers += 1,
                Time::At(at) if at > self.heard => *timers += 1,
                _ => *others += 1,
            }
        }
        let all: usize = rows.values().map(|(t, o)| t + o).sum();
        let odd: usize = rows.values().map(|(t, o)| t.min(o)).sum();
        if odd * 10 > all {
            return Vec::new();
        }
        let mut learned: Vec<(String, bool)> = rows
            .into_iter()
            .map(|(value, (timers, others))| (value, others > timers))
            .collect();
        // With no timer anywhere, nothing is learned from there being none.
        if learned.iter().all(|l| l.1) {
            learned.clear();
        }
        learned.sort();
        learned
    }

    /// Every status in column `c`, and whether it means available.
    fn meanings(
        &self,
        c: usize,
        left: Option<usize>,
        picks: &Picks,
    ) -> Vec<(String, Option<bool>)> {
        let learned: HashMap<String, bool> = left
            .map_or(Vec::new(), |l| self.learned(c, l))
            .into_iter()
            .collect();
        let values: BTreeSet<String> = self.column(c).map(value).collect();
        let values = values.into_iter().filter(|v| !v.is_empty()).take(20);
        let means = |v: &String| {
            if picks.available.contains(v) {
                return Some(true);
            }
            if picks.mined.contains(v) {
                return Some(false);
            }
            meaning(v).or_else(|| learned.get(v).copied())
        };
        values.map(|v| (v.clone(), means(&v))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;
    use crate::mining::book::count;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    const HOUR: i64 = 3600;

    fn table(text: &str) -> Table {
        let row = |l: &str| l.split('|').map(|c| c.trim().replace("//", "\n")).collect();
        Table::of(text.trim().lines().map(row).collect()).unwrap()
    }

    fn read_text(text: &str) -> Reading {
        read(&table(text), &Picks::default(), NOW)
    }

    fn states(reading: &Reading) -> Vec<State> {
        reading.reports.iter().map(|r| r.state).collect()
    }

    fn mined(secs: i64) -> State {
        State::Mined(Back::At(NOW + secs))
    }

    /// An invented page, with a column of icons and one of buttons.
    const PAGE: &str = "
        | Where | What | Takes | State | Next | Edit
        | Jita//The Forge | Large Mercoxit Deposit | 900 min | Depleted | 4h 21m 15s | Undo
        | Jita//The Forge | Veldspar Deposit | 480 min | ✓ Ready | - | Say it's mined
        | Amarr//Domain | Large Mercoxit Deposit | 900 min | Depleted | 12m 5s | Undo
        | Rens//Heimatar | Ice Belt: Blue Ice | 300 min | ✓ Ready | - | Say it's mined";

    #[test]
    fn a_page_of_timers() {
        let reading = read_text(PAGE);
        let columns = Role::ALL.map(|r| reading.column(r));
        assert_eq!(columns, [Some(1), Some(2), Some(4), Some(5), Some(3)]);
        assert_eq!(reading.titles[0], "Column 1");
        assert_eq!(reading.titles[3], "Takes");
        let statuses = [
            ("Depleted".into(), Some(false)),
            ("✓ Ready".into(), Some(true)),
        ];
        assert_eq!(reading.statuses, statuses);
        assert_eq!((reading.unread, reading.missing), (0, None));
        assert_eq!(count(&reading.reports), (4, 3));
        let first = &reading.reports[0];
        assert_eq!(first.system, 30000142);
        assert_eq!(first.name, "Large Mercoxit Deposit");
        assert_eq!(first.kind, Kind::Mercoxit);
        assert_eq!(first.respawn, Some(900 * 60));
        assert_eq!(first.state, mined(4 * HOUR + 21 * 60 + 15));
        assert_eq!(reading.reports[1].state, State::Available);
        assert_eq!(reading.reports[3].name, "Blue Ice Belt");
    }

    #[test]
    fn neither_order_nor_titles_nor_language_matter() {
        let reading = read_text(
            "4:21:15 | Petit gisement de bistot | bof | 19 h 10 min | Jita
                     | Petit gisement de bistot | ouf | 19 h 10 min | Amarr
             0:12:05 | Ceinture de glace bleue  | bof | 6 h         | Rens
                     | Ceinture de glace bleue  | ouf | 6 h         | Hek",
        );
        let columns = Role::ALL.map(|r| reading.column(r));
        assert_eq!(columns, [Some(4), Some(1), Some(2), Some(0), Some(3)]);
        let statuses = [("bof".into(), Some(false)), ("ouf".into(), Some(true))];
        assert_eq!(reading.statuses, statuses);
        assert_eq!(reading.reports[0].name, "Small Bistot Deposit");
        let available = State::Available;
        let first = mined(4 * HOUR + 21 * 60 + 15);
        assert_eq!(states(&reading), [first, available, mined(725), available]);
    }

    #[test]
    fn less_than_all_the_columns() {
        // A list of what's there.
        let reading = read_text("Jita | Veldspar Deposit\nAmarr | Omber Deposit");
        assert_eq!(states(&reading), [State::There, State::There]);
        // Timers alone.
        let reading = read_text(
            "System | Site | Timer
             Jita | Veldspar Deposit | 2h 5m
             Amarr | Veldspar Deposit | Ready
             Hek | Veldspar Deposit | -",
        );
        let available = State::Available;
        let timer = mined(2 * HOUR + 300);
        assert_eq!(states(&reading), [timer, available, available]);
        // A status alone: when it's back is a guess from how long it takes.
        let reading = read_text(
            "System | Site | Respawn (min) | State
             Jita | Veldspar Deposit | 60 | Depleted
             Amarr | Veldspar Deposit | 60 | Up",
        );
        let by = State::Mined(Back::By(NOW + HOUR));
        assert_eq!(states(&reading), [by, available]);
    }

    #[test]
    fn dates_ahead_are_when_it_is_back() {
        let reading = read_text(
            "System | Site | Mined at | Back at
             Jita | Veldspar Deposit | 2026-12-18 01:00 | 2026-12-19 04:21
             Amarr | Veldspar Deposit | 2026-12-17 01:00 | 2026-12-18 02:00",
        );
        assert_eq!(reading.column(Role::Left), Some(3));
        let state = State::Mined(Back::At(1_797_654_060));
        assert_eq!(states(&reading), [state, State::Available]);
    }

    #[test]
    fn a_status_nobody_can_tell_is_asked() {
        let text = "System | Site | Status
             Jita | Veldspar Deposit | Red
             Amarr | Veldspar Deposit | Available";
        let reading = read_text(text);
        let red = ("Red".to_string(), None);
        assert!(reading.statuses.contains(&red));
        assert_eq!(states(&reading), [State::There, State::Available]);
        let picks = Picks {
            mined: vec!["Red".into()],
            ..Picks::default()
        };
        let reading = read(&table(text), &picks, NOW);
        assert_eq!(reading.reports[0].state, State::Mined(Back::Unknown));
    }

    #[test]
    fn the_user_has_the_last_word() {
        let mut picks = Picks::default();
        picks.pick(Role::Status, Some(String::new()));
        picks.pick(Role::Left, Some("Takes".into()));
        // Not in this table: told as if it wasn't picked.
        picks.pick(Role::Site, Some("Anomaly".into()));
        let reading = read(&table(PAGE), &picks, NOW);
        assert_eq!(reading.column(Role::Status), None);
        assert_eq!(reading.column(Role::Left), Some(3));
        assert_eq!(reading.column(Role::Site), Some(2));
        assert_eq!(reading.reports[1].state, mined(8 * HOUR));
    }

    #[test]
    fn cells_over_several_rows_and_of_several_sites() {
        let reading = read_text(
            "Jita | Veldspar Deposit | Available
                  | Omber Deposit | Available
             Amarr | Gneiss Deposit//Blue Ice Belt | Available
             Total | 4 | ",
        );
        let of: Vec<u32> = reading.reports.iter().map(|r| r.system).collect();
        assert_eq!(of, [30000142, 30000142, 30002187, 30002187]);
        assert!(states(&reading).iter().all(|s| *s == State::Available));
    }

    #[test]
    fn says_what_is_missing() {
        let missing = |text| read_text(text).missing;
        let systems = Some(Missing::Systems);
        assert_eq!(missing("Name | Site\nBob | Veldspar Deposit"), systems);
        let sites = Some(Missing::Sites);
        assert_eq!(missing("System | Kills\nJita | 12\nAmarr | 3"), sites);
        let rows = Some(Missing::Rows);
        assert_eq!(missing("Jita |\nAmarr | \n Total | Veldspar Deposit"), rows);
        assert_eq!(
            read(&Table::default(), &Picks::default(), NOW).missing,
            systems
        );
    }

    #[test]
    fn the_best_of_several_tables() {
        let tables = [
            table("Jita | 12"),
            table(PAGE),
            table("Jita | Omber Deposit"),
        ];
        let (at, reading) = read_best(&tables, &Picks::default(), NOW).unwrap();
        assert_eq!((at, reading.reports.len()), (1, 4));
        assert_eq!(read_best(&[], &Picks::default(), NOW), None);
    }
}
