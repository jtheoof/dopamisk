//! The tables of a copied piece of a web page. Browsers put it beside the
//! text, which doesn't say where a cell ends that has several lines.
//!
//! The browser wrote it, so its tags are in order, and tokens are enough: no
//! tree. Strangers may have written it, so it's given up if it takes long or
//! much room. What's read of a cell is what the script reads (`script.js`).

use super::table::Table;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    TokenizerResult,
};
use html5ever::LocalName;
use std::time::{Duration, Instant};

const MOST_TABLES: usize = 20;
const MOST_COLUMNS: usize = 30;
/// Of all tables together, in bytes: a few tags can put one cell in
/// thousands of rows.
const ROOM: usize = 4 << 20;
/// The longest text of a cell looked at, in bytes.
const LONGEST: usize = 4000;
/// Tags open in a cell that are kept track of.
const DEEPEST: usize = 64;
/// Tables in tables.
const MOST_OPEN: usize = 32;
/// It's read in parts of so many bytes, to see after each how long it took:
/// a tag with very many attributes takes the tokenizer ages.
const PART: usize = 16 * 1024;
const PATIENCE: Duration = Duration::from_secs(2);

/// Not what the page says, but what one does with it.
const SKIP: [&str; 9] = [
    "button", "input", "select", "textarea", "form", "script", "style", "template", "svg",
];
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
/// Elements with lines of their own.
const BLOCKS: [&str; 26] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "center",
    "dd",
    "div",
    "dl",
    "dt",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "section",
    "ul",
];

/// All of them, or none if it's too much to be about sites.
pub fn tables(html: &str) -> Option<Vec<Table>> {
    tables_within(html, PATIENCE)
}

fn tables_within(html: &str, patience: Duration) -> Option<Vec<Table>> {
    let end = Instant::now() + patience;
    let mut input = BufferQueue::default();
    let mut tokens = Tokenizer::new(Reader::default(), TokenizerOpts::default());
    let mut rest = html;
    while !rest.is_empty() {
        let at = (0..=rest.len().min(PART)).rev();
        let at = at.into_iter().find(|&at| rest.is_char_boundary(at))?;
        let (part, after) = rest.split_at(at);
        rest = after;
        input.push_back(part.into());
        // It stops at the end of a script, which it leaves to others.
        while let TokenizerResult::Script(()) = tokens.feed(&mut input) {}
        if tokens.sink.too_much || Instant::now() > end {
            return None;
        }
    }
    tokens.end();
    let mut reader = tokens.sink;
    while !reader.open.is_empty() {
        reader.close_table();
    }
    (!reader.too_much).then_some(reader.done)
}

#[derive(Default)]
struct Reader {
    /// One in a cell of another comes after it.
    open: Vec<Open>,
    done: Vec<Table>,
    used: usize,
    too_much: bool,
}

/// A table that isn't at its end.
#[derive(Default)]
struct Open {
    rows: Vec<Vec<String>>,
    row: Option<Vec<String>>,
    cell: Option<Cell>,
    /// By column: cells that go on in so many rows below.
    below: Vec<(usize, String)>,
}

#[derive(Default)]
struct Cell {
    text: String,
    columns: usize,
    rows: usize,
    /// What's open in it.
    inside: Vec<Inside>,
}

struct Inside {
    name: LocalName,
    block: bool,
    skip: bool,
}

impl TokenSink for Reader {
    type Handle = ();

    fn process_token(&mut self, token: Token, _: u64) -> TokenSinkResult<()> {
        if self.too_much {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => return self.start(&tag),
            Token::TagToken(tag) => self.end_of(&tag.name),
            Token::CharacterTokens(text) => {
                if let Some(cell) = self.cell() {
                    cell.say(&text);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

impl Reader {
    fn cell(&mut self) -> Option<&mut Cell> {
        self.open.last_mut()?.cell.as_mut()
    }

    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name: &str = &tag.name;
        match name {
            "table" => {
                self.open.push(Open::default());
                self.too_much |= self.open.len() > MOST_OPEN;
            }
            "tr" => {
                self.close_row();
                if let Some(table) = self.open.last_mut() {
                    table.row = Some(Vec::new());
                }
            }
            "td" | "th" => {
                self.close_cell();
                if let Some(table) = self.open.last_mut() {
                    table.row.get_or_insert_default();
                    let span = |name| attribute(tag, name).and_then(|v| v.trim().parse().ok());
                    table.cell = Some(Cell {
                        columns: span("colspan").unwrap_or(1),
                        // 0: to the end of the table.
                        rows: match span("rowspan") {
                            Some(0) => usize::MAX,
                            rows => rows.unwrap_or(1),
                        },
                        ..Cell::default()
                    });
                }
            }
            _ => {
                if let Some(cell) = self.cell() {
                    cell.start(tag);
                }
            }
        }
        // What's in these has no tags.
        match name {
            "script" => TokenSinkResult::RawData(RawKind::ScriptData),
            "style" => TokenSinkResult::RawData(RawKind::Rawtext),
            "textarea" | "title" => TokenSinkResult::RawData(RawKind::Rcdata),
            _ => TokenSinkResult::Continue,
        }
    }

    fn end_of(&mut self, name: &LocalName) {
        match &**name {
            "table" => self.close_table(),
            "tr" => self.close_row(),
            "td" | "th" => self.close_cell(),
            _ => {
                if let Some(cell) = self.cell() {
                    cell.end(name);
                }
            }
        }
    }

    fn close_cell(&mut self) {
        let Some(table) = self.open.last_mut() else {
            return;
        };
        let Some(cell) = table.cell.take() else {
            return;
        };
        self.used += table.fill();
        let Some(row) = &mut table.row else { return };
        self.too_much |= row.len() >= MOST_COLUMNS && !cell.text.trim().is_empty();
        for _ in 0..cell.columns.clamp(1, MOST_COLUMNS) {
            if row.len() >= MOST_COLUMNS {
                break;
            }
            if cell.rows > 1 {
                table
                    .below
                    .resize(table.below.len().max(row.len() + 1), (0, String::new()));
                table.below[row.len()] = (cell.rows - 1, cell.text.clone());
            }
            self.used += size(&cell.text);
            row.push(cell.text.clone());
        }
        self.too_much |= self.used > ROOM;
    }

    fn close_row(&mut self) {
        self.close_cell();
        let Some(table) = self.open.last_mut() else {
            return;
        };
        self.used += table.fill();
        self.too_much |= self.used > ROOM;
        table.rows.extend(table.row.take());
    }

    fn close_table(&mut self) {
        self.close_row();
        let rows = self.open.pop().map(|table| table.rows).unwrap_or_default();
        if rows.iter().flatten().all(|cell| cell.trim().is_empty()) {
            return;
        }
        match Table::of(rows) {
            Some(table) if self.done.len() < MOST_TABLES => self.done.push(table),
            _ => self.too_much = true,
        }
    }
}

impl Open {
    /// Put the cells from rows above that come next in the row. How much
    /// they take.
    fn fill(&mut self) -> usize {
        let mut used = 0;
        let Some(row) = &mut self.row else { return 0 };
        while let Some((left, text)) = self.below.get_mut(row.len()).filter(|b| b.0 > 0) {
            *left -= 1;
            used += size(text);
            row.push(text.clone());
        }
        used
    }
}

impl Cell {
    fn start(&mut self, tag: &Tag) {
        let name: &str = &tag.name;
        let style = attribute(tag, "style").unwrap_or_default();
        let display = style_of(style, "display");
        let hidden = display == Some("none")
            || style_of(style, "visibility") == Some("hidden")
            || attribute(tag, "hidden").is_some();
        let block = match display {
            Some(display) => !display.starts_with("inline") && display != "contents",
            None => BLOCKS.contains(&name),
        };
        if block || name == "br" {
            self.say_line();
        }
        if !tag.self_closing && !VOID.contains(&name) && self.inside.len() < DEEPEST {
            self.inside.push(Inside {
                name: tag.name.clone(),
                block,
                skip: hidden || SKIP.contains(&name),
            });
        }
    }

    fn end(&mut self, name: &LocalName) {
        if let Some(at) = self.inside.iter().rposition(|i| i.name == *name) {
            let block = self.inside[at].block;
            self.inside.truncate(at);
            if block {
                self.say_line();
            }
        }
    }

    fn is_skipped(&self) -> bool {
        self.inside.iter().any(|i| i.skip)
    }

    /// Only a tag breaks a line: those of the text are spaces.
    fn say(&mut self, text: &str) {
        if self.is_skipped() {
            return;
        }
        for c in text.chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            let again = c == ' ' && self.text.ends_with([' ', '\n']);
            if !again && self.text.len() < LONGEST {
                self.text.push(c);
            }
        }
    }

    fn say_line(&mut self) {
        if !self.is_skipped() && !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }
}

/// Of a cell in a row, with what it takes by itself.
fn size(text: &str) -> usize {
    text.len() + size_of::<String>()
}

fn attribute<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    let found = tag.attrs.iter().find(|a| &*a.name.local == name)?;
    Some(&found.value)
}

/// What a `style` says of `property`, the last word.
fn style_of<'a>(style: &'a str, property: &str) -> Option<&'a str> {
    let pairs = style.split(';').filter_map(|pair| pair.split_once(':'));
    let mut of = pairs.filter(|(name, _)| name.trim().eq_ignore_ascii_case(property));
    of.next_back().map(|(_, value)| value.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(html: &str) -> Vec<Vec<Vec<String>>> {
        tables(html).unwrap().into_iter().map(|t| t.rows).collect()
    }

    #[test]
    fn cells_of_several_lines() {
        let html = "<meta charset=utf-8><h1>Digs</h1><table><thead><tr><th></th><th>System</th>\
            <th>Site</th></tr></thead><tbody>\n<tr><td><img alt=\"Veldspar Deposit\"></td>\n\
            <td><div><a href=\"#\">\n   Jita <svg><title>Open</title><path d=\"M1\"></path></svg></a>\
            </div><div>The Forge</div></td><td><span style=\"display: flex\">Veldspar</span>\
            <span>Deposit&nbsp;1</span> &amp; more<form><button>Mark <b>it</b></button></form>\
            <i style=\"color: red; display: none\">no</i></td></tr></tbody></table>";
        assert_eq!(
            rows(html),
            [[
                vec!["", "System", "Site"],
                vec!["", "Jita\nThe Forge", "Veldspar\nDeposit 1 & more"],
            ]]
        );
    }

    #[test]
    fn cells_over_several_rows_and_columns() {
        let html = "<table><tr><td rowspan=2>a<td colspan=2>b<tr><td>c<td>d<tr><td>e</table>";
        let expected = [["a", "b", "b"], ["a", "c", "d"], ["e", "", ""]];
        assert_eq!(rows(html), [expected]);
        let html = "<table><tr><td rowspan=0>a<td>b<tr><td>c<tr><td>d</table>";
        assert_eq!(rows(html), [[["a", "b"], ["a", "c"], ["a", "d"]]]);
    }

    #[test]
    fn a_tag_with_very_many_attributes_is_given_up() {
        let names: String = (0..400_000).map(|n| format!("a{n:x} ")).collect();
        let at = Instant::now();
        assert_eq!(tables(&format!("<a {names}>")), None);
        assert!(at.elapsed() < 5 * PATIENCE, "{:?}", at.elapsed());
    }

    /// Parts end anywhere.
    #[test]
    fn a_long_page() {
        let html = format!(
            "<table>{}</table>",
            "<tr><td>é<b>\u{2713}</b> &amp; x</td></tr>".repeat(2000)
        );
        let read = rows(&html);
        assert_eq!((read.len(), read[0].len()), (1, 2000));
        assert!(read[0].iter().all(|row| row == &["é\u{2713} & x"]));
    }

    #[test]
    fn a_table_in_a_cell_is_one_of_its_own() {
        let html = "<table><tr><td>a<table><tr><td>in</td></tr></table>b</td></tr></table>\
            <table></table><table><tr><td>last";
        assert_eq!(rows(html), [[["in"]], [["ab"]], [["last"]]]);
    }

    /// How long this thread ran, without what others on a busy computer
    /// made it wait.
    fn worked() -> Duration {
        let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
        let ran = stat.split(' ').next().unwrap().parse();
        Duration::from_nanos(ran.unwrap())
    }

    /// None of these may take long or much room. They have all the time
    /// there is, so that it's never the clock that gives them up.
    #[test]
    fn hostile_pieces() {
        let tables = |html: &str| {
            let before = worked();
            let tables = tables_within(html, Duration::from_secs(3600));
            let took = worked() - before;
            assert!(
                took < PATIENCE,
                "{took:?}: {}…",
                &html[..40.min(html.len())]
            );
            tables
        };
        let rows = |html: &str| -> Vec<Vec<Vec<String>>> {
            tables(html).unwrap().into_iter().map(|t| t.rows).collect()
        };
        let many = |what: &str| what.repeat(200_000);
        assert_eq!(
            tables(&format!(
                "<table><td rowspan=9999 colspan=30>{}{}",
                "x".repeat(4000),
                many("<tr>")
            )),
            None
        );
        assert_eq!(tables(&many("<table><tr><td>a")), None);
        assert_eq!(tables(&many("<table>")), None);
        let wide = format!("<table><tr>{}", "<td>a".repeat(31));
        assert_eq!(tables(&wide), None);
        let deep = format!("<table><td>{}{}x", many("<b>"), many("</i>"));
        assert_eq!(rows(&deep), [[["x"]]]);
        assert_eq!(
            rows("<table><tr><td><script>a<td></script>b<style></td></style>"),
            [[["b"]]]
        );
        assert_eq!(
            rows("</td></table><tr>a<table>"),
            Vec::<Vec<Vec<String>>>::new()
        );
    }
}
