//! Rows and columns, out of a copied text.
//!
//! A spreadsheet or the game puts a row on a line, with tabs between its
//! cells. So does a browser, but it also breaks the line inside a cell of
//! several lines, so that neither says where a row ends. The names of
//! systems do: they're all in one column.

use crate::eve_data::universe;

/// More than these isn't a table of sites.
const MOST_ROWS: usize = 5000;
const MOST_COLUMNS: usize = 30;
/// The lines of a cell that are looked at for a name.
pub const LINES: usize = 12;
/// The longest cell kept, in bytes.
const LONGEST: usize = 400;

/// Every row has as many cells. Those of several lines have them, trimmed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
    /// Some cells were longer than what's kept of them.
    pub is_cut: bool,
}

impl Table {
    /// Rows as a script sent them. None if it's more than a table of sites
    /// would have.
    pub fn of(rows: Vec<Vec<String>>) -> Option<Table> {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 || width > MOST_COLUMNS || rows.len() > MOST_ROWS {
            return None;
        }
        let is_cut = rows.iter().flatten().any(|c| lines_of(c).len() > LONGEST);
        let row = |cells: Vec<String>| {
            let mut cells: Vec<String> = cells.iter().map(|c| tidy(c)).collect();
            cells.resize(width, String::new());
            cells
        };
        let mut rows: Vec<Vec<String>> = rows.into_iter().map(row).collect();
        rows.retain(|r| r.iter().any(|c| !c.is_empty()));
        Some(Table { rows, is_cut })
    }

    /// The table `text` is, if its cells are apart by tabs.
    pub fn from_text(text: &str) -> Option<Table> {
        if !text.contains('\t') {
            return None;
        }
        let lines = text.lines().filter(|l| !l.trim().is_empty());
        let lines: Vec<Vec<String>> = lines
            .take(MOST_ROWS + 1)
            .map(|l| l.split('\t').map(String::from).collect())
            .collect();
        if Table::is_plain(text) {
            return Table::of(lines);
        }
        let mut best: Option<(usize, Table)> = None;
        for width in 2..=MOST_COLUMNS {
            let Some(table) = joined(text, width) else {
                continue;
            };
            let systems = table.systems();
            // Too narrow, and a row is on two lines; too wide, and two rows
            // are on one.
            let better = best
                .as_ref()
                .is_none_or(|(most, b)| (systems, b.rows.len()) > (*most, table.rows.len()));
            if systems > 0 && better {
                best = Some((systems, table));
            }
        }
        // Lines of other lengths than the first, such as a title above.
        best.map(|(_, table)| table).or_else(|| Table::of(lines))
    }

    /// Whether `text` says for sure where its rows end: each is a line.
    pub fn is_plain(text: &str) -> bool {
        let lines = text.lines().filter(|l| !l.trim().is_empty());
        let mut tabs = lines.map(|l| l.matches('\t').count());
        let first = tabs.next().unwrap_or(0);
        first > 0 && tabs.all(|n| n == first)
    }

    /// How many systems the column with the most of them has.
    fn systems(&self) -> usize {
        let width = self.rows.first().map_or(0, Vec::len);
        let count = |c: usize| {
            let cells = self.rows.iter().filter(|r| system_in(&r[c]).is_some());
            cells.count()
        };
        (0..width).map(count).max().unwrap_or(0)
    }
}

/// `text` as rows of `width` cells, wherever its lines break. None if its
/// tabs don't come out even.
fn joined(text: &str, width: usize) -> Option<Table> {
    let pieces: Vec<&str> = text.split('\t').collect();
    let tabs = width - 1;
    if !(pieces.len() - 1).is_multiple_of(tabs) {
        return None;
    }
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let last = i == pieces.len() - 1;
        if i == 0 || last || !i.is_multiple_of(tabs) {
            row.push(piece.to_string());
            continue;
        }
        // The last cell of a row, and the first of the next.
        let lines: Vec<&str> = piece.split('\n').collect();
        if lines.len() < 2 {
            return None;
        }
        let system = |l: &&str| universe().find(l).is_some();
        let at = lines.iter().skip(1).position(system).map(|at| at + 1);
        let (end, start) = lines.split_at(at.unwrap_or(lines.len() - 1));
        row.push(end.join("\n"));
        rows.push(std::mem::take(&mut row));
        row.push(start.join("\n"));
    }
    rows.push(row);
    Table::of(rows)
}

fn lines_of(cell: &str) -> String {
    let lines = cell.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

fn tidy(cell: &str) -> String {
    let mut cell = lines_of(cell);
    if cell.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|&i| cell.is_char_boundary(i));
        cell.truncate(end.unwrap_or(0));
    }
    cell
}

/// The system a cell names, an index in the universe: all of it, one of
/// its lines, or what's before its region or security status.
pub fn system_in(cell: &str) -> Option<usize> {
    let find = |name: &str| universe().find(name);
    let start = |line: &str| {
        let before = line.split(['(', ',', '|', '/', '\u{a0}']).next()?;
        let security = |w: &str| w.trim_start_matches(['-', '−']).parse::<f32>().is_ok();
        let before = match before.trim().rsplit_once(' ') {
            Some((name, last)) if security(last) => name,
            _ => before,
        };
        find(before)
    };
    find(cell).or_else(|| {
        cell.lines()
            .take(LINES)
            .find_map(|l| find(l).or_else(|| start(l)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Table {
        let row = |r: &&[&str]| r.iter().map(|c| c.to_string()).collect();
        Table {
            rows: rows.iter().map(row).collect(),
            is_cut: false,
        }
    }

    #[test]
    fn a_row_on_a_line() {
        let text = "System\tSite\r\nJita\tVeldspar Deposit\r\n\r\nAmarr\t\r\n";
        let rows: [&[&str]; 3] = [
            &["System", "Site"],
            &["Jita", "Veldspar Deposit"],
            &["Amarr", ""],
        ];
        assert_eq!(Table::from_text(text), Some(table(&rows)));
        assert_eq!(Table::from_text("no tabs\nin this"), None);
    }

    /// As browsers copy cells with blocks in them.
    #[test]
    fn lines_broken_inside_cells() {
        let expected: [&[&str]; 4] = [
            &["", "System", "Site", "Status"],
            &["", "Jita\nThe Forge", "Veldspar Deposit", "Gone"],
            &["", "Amarr\nDomain", "Omber Deposit", "There"],
            &["", "Dodixie\nSinq Laison", "Omber Deposit", "There"],
        ];
        let text = "\tSystem\tSite\tStatus\n\
                    \t\nJita\nThe Forge\n\t\nVeldspar Deposit\n\t\nGone\n\n\
                    \t\nAmarr\nDomain\n\t\nOmber Deposit\n\t\nThere\n\n\
                    \t\nDodixie\nSinq Laison\n\t\nOmber Deposit\n\t\nThere\n";
        assert_eq!(Table::from_text(text), Some(table(&expected)));

        // The system first: its lines follow those of the cell before.
        let text = "System\tSite\tStatus\n\
                    Jita\nThe Forge\tVeldspar Deposit\tGone\nfor now\n\
                    Amarr\nDomain\tOmber Deposit\tThere";
        let expected: [&[&str]; 3] = [
            &["System", "Site", "Status"],
            &["Jita\nThe Forge", "Veldspar Deposit", "Gone\nfor now"],
            &["Amarr\nDomain", "Omber Deposit", "There"],
        ];
        assert_eq!(Table::from_text(text), Some(table(&expected)));
    }

    #[test]
    fn not_more_than_a_table_would_have() {
        assert_eq!(Table::of(vec![vec![]]), None);
        assert_eq!(Table::of(vec![vec![String::new(); 31]]), None);
        assert_eq!(Table::of(vec![vec!["x".into()]; 5001]), None);
        let long = Table::of(vec![vec!["é".repeat(LONGEST)]]).unwrap();
        assert_eq!(long.rows[0][0].len(), LONGEST);
        assert!(long.is_cut);
    }

    #[test]
    fn systems_in_cells() {
        let name = |cell: &str| system_in(cell).map(|i| universe().systems[i].name.as_str());
        for cell in [
            "Jita",
            " jita ",
            "Jita\nThe Forge",
            "The Forge\nJita",
            "Jita 0.9",
            "Jita (The Forge)",
            "Jita, The Forge",
        ] {
            assert_eq!(name(cell), Some("Jita"), "{cell:?}");
        }
        assert_eq!(name("HED-GP -0.4"), Some("HED-GP"));
        assert_eq!(name("Old Man Star"), Some("Old Man Star"));
        for cell in ["", "The Forge", "4h 21m", "Veldspar Deposit", "(Jita)"] {
            assert_eq!(name(cell), None, "{cell:?}");
        }
    }
}
