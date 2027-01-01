//! Who's on the rows of Local and of the overview, from their pictures.
//!
//! Only at 100% UI scale, and Local as a compact list: that's all there
//! were pictures of to try it on. Elsewhere nothing is read for sure, and
//! so nothing is said.

use image::RgbImage;

use super::super::detect::Flag;
use super::letters::{Cell, Letters, Strip};
use crate::eve_data::types::Types;

/// The letters' size at 100% UI scale...
pub const SIZE: f32 = 14.0;
/// ...and the side of a flag, which tells the scale.
pub const FLAG: std::ops::RangeInclusive<u32> = 11..=13;
/// How solid the text is.
const LOCAL: f32 = 0.745;
const OVERVIEW: f32 = 0.9;
/// Names start at most this far after a flag.
const NEAR: usize = 8;
/// Texts this far apart are two. A space is 7 px, with a letter's own room
/// beside it; the overview's columns are 16 px apart or more.
const APART: usize = 12;
/// Ink this far beside the letters read isn't theirs: some weren't read.
const BESIDE: usize = 8;
/// What's at most this far apart is one text.
const SPACE: usize = 8;
/// To find the line of a row, so many of its texts are tried, the narrowest
/// first, but not those narrower than this.
const TRIED: usize = 4;
const SHORT: usize = 20;
/// The room a text has beside it, in its column or its list.
const MARGIN: u32 = 18;
/// How wide a space and the widest letter are: with less than that left of
/// its column after a text, it may go on.
const ONE_MORE: u32 = 7 + 12;
/// How many kinds of rats are remembered, the last ones.
const KNOWN: usize = 64;

/// A name, as it's written in the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub text: String,
    /// There was room for more of it: it isn't cut.
    pub whole: bool,
}

/// The name after a hostile flag in Local.
pub fn in_local(picture: &RgbImage, flag: &Flag, letters: &Letters) -> Option<Name> {
    let left = flag.x + flag.width + 1;
    // Names stand on the bottom of their flag.
    let baseline = i64::from(flag.y + flag.height);
    let strip = Strip::new(picture, letters, baseline, (left, picture.width()), LOCAL)?;
    let (from, to) = strip.stretches(APART).into_iter().next()?;
    if from > NEAR {
        return None;
    }
    let line = letters.read(&strip.cut(from, to), false)?;
    let [cell] = &line.cells[..] else {
        return None;
    };
    let end = left + (from + cell.end) as u32;
    // Something after it may be the rest of it, covered.
    let is_all = cell.start <= BESIDE && from + cell.end + BESIDE >= to;
    (cell.sure() && is_all).then(|| Name {
        text: cell.text.clone(),
        whole: end + ONE_MORE + MARGIN <= picture.width(),
    })
}

/// An entry of the overview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Pilot(Flying),
    /// An NPC, for sure.
    Rat,
    /// A structure, a drone: its type isn't a ship.
    Other,
    /// It couldn't be read.
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flying {
    /// None in Local.
    pub ship: Option<u32>,
    pub name: Option<Name>,
    /// Those in brackets: of the corporation, the alliance, or none if the
    /// overview doesn't have them.
    pub tickers: Vec<String>,
}

/// A text of an entry, and where it is in the picture.
#[derive(Debug, Clone)]
struct Text {
    text: String,
    start: u32,
    end: u32,
    sure: bool,
}

impl Text {
    /// A distance, a speed, a size: "4,091 km", "1,304.5".
    fn is_number(&self) -> bool {
        let first = self.text.split(' ').next().unwrap_or_default();
        first.chars().any(|c| c.is_ascii_digit())
            && first
                .chars()
                .all(|c| c.is_ascii_digit() || ",.-".contains(c))
            && !self
                .text
                .trim_end()
                .contains(|c: char| c.is_uppercase() && c != 'A' && c != 'U')
    }

    fn ticker(&self) -> Option<&str> {
        self.text.strip_prefix('[')?.strip_suffix(']')
    }
}

/// The entries on these rows of the overview.
pub fn on_grid(picture: &RgbImage, rows: &[Flag], letters: &Letters, types: &Types) -> Vec<Entry> {
    let read: Vec<Vec<Text>> = rows.iter().map(|r| texts(picture, r, letters)).collect();
    entries(&read, picture.width(), types)
}

/// The name and the type of an NPC, if that's what it is for sure. Both are
/// the same, as far as there's room, and side by side: a pilot may be called
/// like a rat, and so may the corporation, but the ship between them isn't.
/// What belongs to somebody has tickers.
fn rat<'a>(texts: &'a [Text], types: &Types) -> Option<[&'a Text; 2]> {
    if texts.iter().any(|t| t.text.contains(['[', ']'])) {
        return None;
    }
    let is_sure = |t: &&Text| t.sure && !t.is_number();
    let is_ship = |t: &Text| !types.ships_from(&t.text).is_empty();
    if texts.iter().filter(is_sure).any(is_ship) {
        return None;
    }
    let mut pairs = texts.windows(2).map(|two| [&two[0], &two[1]]);
    pairs.find(|[a, b]| {
        is_sure(a)
            && is_sure(b)
            && (a.text.starts_with(&b.text) || b.text.starts_with(&a.text))
            && [a, b].iter().all(|t| types.is_npcs_only(&t.text))
    })
}

/// How rats seen before are written, and where. Looking for that is far
/// quicker than reading, for the same ones are listed for minutes.
#[derive(Default)]
pub struct Rats(Vec<[(u32, String); 2]>);

impl Rats {
    /// As [`on_grid`].
    pub fn on_grid(
        &mut self,
        picture: &RgbImage,
        rows: &[Flag],
        letters: &Letters,
        types: &Types,
    ) -> Vec<Entry> {
        let known: Vec<bool> = rows.iter().map(|r| self.has(picture, r, letters)).collect();
        let others = rows.iter().zip(&known).filter(|(_, known)| !**known);
        let read: Vec<Vec<Text>> = others.map(|(r, _)| texts(picture, r, letters)).collect();
        for both in read.iter().filter_map(|texts| rat(texts, types)) {
            let both = both.map(|t| (t.start, t.text.clone()));
            if !self.0.contains(&both) {
                self.0.insert(0, both);
                self.0.truncate(KNOWN);
            }
        }
        let mut read = entries(&read, picture.width(), types).into_iter();
        let each = known.into_iter().map(|known| match known {
            true => Entry::Rat,
            false => read.next().unwrap_or(Entry::Unread),
        });
        each.collect()
    }

    /// Whether this row is one of them, to the last letter.
    fn has(&self, picture: &RgbImage, row: &Flag, letters: &Letters) -> bool {
        // A text begins up to a pixel beside where it was read.
        let is_at = |strip: &Strip, (x, text): &(u32, String)| {
            (x.saturating_sub(1)..=x + 1).any(|x| letters.is_there(strip, text, x as usize, 0))
        };
        !self.0.is_empty()
            && strips(picture, row, letters)
                .iter()
                .any(|(_, strip)| self.0.iter().any(|rat| rat.iter().all(|t| is_at(strip, t))))
    }
}

/// The entries with these texts.
fn entries(read: &[Vec<Text>], width: u32, types: &Types) -> Vec<Entry> {
    // Where the ships are in most rows, as a pilot may be called like one.
    let ships: Vec<Vec<(u32, u32)>> = (read.iter())
        .map(|texts| {
            let limits = texts.iter().map(|t| limit(t, texts, width));
            let each = texts.iter().zip(limits).filter(|(t, _)| t.sure);
            each.filter_map(|(t, limit)| Some((t.start, ship(t, limit, types)?)))
                .collect()
        })
        .collect();
    let votes = |at: u32| {
        let there = |row: &&Vec<(u32, u32)>| row.iter().any(|s| s.0.abs_diff(at) <= 2);
        ships.iter().filter(there).count()
    };
    // The last one, of those alike: the name is before the type.
    let column = ships.iter().flatten().map(|s| s.0);
    let column = column.max_by_key(|&at| (votes(at), at));
    let each = read.iter().zip(&ships);
    each.map(|(texts, ships)| match rat(texts, types) {
        Some(_) => Entry::Rat,
        None => entry(texts, ships, column, width),
    })
    .collect()
}

fn entry(texts: &[Text], ships: &[(u32, u32)], column: Option<u32>, width: u32) -> Entry {
    let ship = column.and_then(|at| ships.iter().find(|s| s.0.abs_diff(at) <= 2));
    let Some(&(at, ship)) = ship else {
        // Its name and its type, at least, or the type where the others
        // have it. What else isn't sure is an icon, or a star.
        let words = texts.iter().filter(|t| t.sure && t.text.len() > 3);
        let words = words.filter(|t| !t.is_number() && t.ticker().is_none());
        let typed = |t: &Text| column.is_some_and(|at| t.start.abs_diff(at) <= 2);
        let is_other = words.clone().count() > 1 || words.clone().any(typed);
        let has_ticker = texts.iter().any(|t| t.text.starts_with('['));
        return match is_other && !has_ticker {
            true => Entry::Other,
            false => Entry::Unread,
        };
    };
    let is_name = |t: &&Text| {
        let starts = t.text.starts_with(|c: char| c.is_ascii_alphanumeric());
        t.start != at && starts && !t.is_number() && t.text.chars().count() >= 3
    };
    // What's nearest to the type on its left, where EVE has it.
    let names = texts.iter().filter(is_name);
    let name = names.min_by_key(|t| (t.start > at, t.start.abs_diff(at)));
    let name = name.filter(|t| t.sure).map(|t| Name {
        text: t.text.clone(),
        // With room on both sides: the picture may begin in a name.
        whole: t.start >= MARGIN
            && limit(t, texts, width).is_some_and(|limit| t.end + ONE_MORE <= limit),
    });
    let tickers = texts.iter().filter(|t| t.sure).filter_map(Text::ticker);
    Entry::Pilot(Flying {
        ship: Some(ship),
        name,
        tickers: tickers.map(str::to_string).collect(),
    })
}

/// Where the column of a text ends. None: can't be told, as what's next
/// isn't at the left of its own.
fn limit(text: &Text, all: &[Text], width: u32) -> Option<u32> {
    let next = all.iter().filter(|t| t.start > text.start);
    match next.min_by_key(|t| t.start) {
        Some(next) if next.is_number() || !next.sure => None,
        Some(next) => Some(next.start.saturating_sub(MARGIN)),
        None => Some(width.saturating_sub(MARGIN)),
    }
}

/// The ship a text names, if it's one, also when it's cut.
fn ship(text: &Text, limit: Option<u32>, types: &Types) -> Option<u32> {
    let whole = limit.is_some_and(|limit| text.end + ONE_MORE <= limit);
    let exact = |name: &str| types.ship(name).map(|t| t.id);
    if whole {
        return exact(&text.text);
    }
    match types.ships_from(&text.text)[..] {
        [] => exact(&text.text),
        [one] if text.text.len() >= 3 => Some(one.id),
        _ => None,
    }
}

/// A row of the overview, for each line its text may stand on.
fn strips(picture: &RgbImage, row: &Flag, letters: &Letters) -> Vec<(i64, Strip)> {
    let strips = (row.y + 9..=row.y + 12).filter_map(|y| {
        let (y, across) = (y.into(), (0, picture.width()));
        Some((y, Strip::new(picture, letters, y, across, OVERVIEW)?))
    });
    strips.collect()
}

/// Where the text of a row of the overview stands. The row may reach down
/// to a "y", or up to a "[": it's where one of its texts is read best.
fn baseline(picture: &RgbImage, row: &Flag, letters: &Letters) -> Option<i64> {
    let strips = strips(picture, row, letters);
    // The narrowest first: it's the quickest. One may be an icon.
    let mut found = strips.first()?.1.stretches(APART);
    found.retain(|(from, to)| to - from >= SHORT);
    found.sort_by_key(|(from, to)| to - from);
    found.into_iter().take(TRIED).find_map(|(from, to)| {
        let read = strips.iter().filter_map(|(y, strip)| {
            let line = letters.read(&strip.cut(from, to), true)?;
            let sure = line.cells.iter().all(Cell::sure);
            Some((line.off, sure, *y))
        });
        let (_, sure, y) = read.min_by(|a, b| a.0.total_cmp(&b.0))?;
        sure.then_some(y)
    })
}

/// The texts of a row of the overview, left to right.
fn texts(picture: &RgbImage, row: &Flag, letters: &Letters) -> Vec<Text> {
    let strip = |baseline| {
        let across = (0, picture.width());
        Strip::new(picture, letters, baseline, across, OVERVIEW)
    };
    let Some(strip) = baseline(picture, row, letters).and_then(strip) else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    for (from, to) in strip.stretches(APART) {
        let line = letters.read(&strip.cut(from, to), true);
        let cells = line.map(|l| l.cells).unwrap_or_default();
        for cell in cells {
            let text = Text {
                sure: cell.sure(),
                start: (from + cell.start) as u32,
                end: (from + cell.end) as u32,
                text: cell.text,
            };
            join(&mut texts, text);
        }
    }
    texts
}

/// Add a text, which is the end of the one before if a space is between.
fn join(texts: &mut Vec<Text>, text: Text) {
    match texts.last_mut() {
        Some(last) if text.start - last.end <= SPACE as u32 => {
            last.text.push(' ');
            last.text += &text.text;
            last.end = text.end;
            last.sure &= text.sure;
        }
        _ => texts.push(text),
    }
}

#[cfg(test)]
mod tests {
    use super::super::letters::tests::{Random, FONT};
    use super::super::letters::{ANY, PILOT};
    use super::*;
    use crate::eve_data::types;
    use image::Rgb;

    fn letters(set: &str) -> Letters {
        Letters::new(FONT, SIZE, set).unwrap()
    }

    fn space(width: u32, height: u32) -> RgbImage {
        let mut picture = RgbImage::from_fn(width, height, |x, y| {
            Rgb([14 + (x / 30) as u8, 20 + (y / 20) as u8, 26])
        });
        let mut random = Random(3);
        for _ in 0..width * height / 900 {
            let at = |n: u32, random: &mut Random| random.below(n as usize) as u32;
            let (x, y) = (at(width, &mut random), at(height, &mut random));
            picture.put_pixel(x, y, Rgb([190, 200, 230]));
        }
        picture
    }

    /// Local with these names, each after a flag.
    fn local(names: &[&str], width: u32) -> (RgbImage, Vec<Flag>) {
        let letters = letters(PILOT);
        let mut picture = space(width, 17 * names.len() as u32 + 20);
        let flags = names.iter().enumerate().map(|(i, name)| {
            let flag = Flag {
                x: 6,
                y: 8 + 17 * i as u32,
                width: 12,
                height: 12,
            };
            let at = (22, i64::from(flag.y + 12));
            letters.draw_on(&mut picture, name, at, LOCAL);
            flag
        });
        let flags = flags.collect();
        (picture, flags)
    }

    #[test]
    fn names_in_local() {
        let names = ["Jane Example", "Made-Up Pilot", "Nobody O'Test"];
        let (picture, flags) = local(&names, 240);
        for (flag, name) in flags.iter().zip(names) {
            let read = in_local(&picture, flag, &letters(PILOT)).unwrap();
            assert_eq!((read.text.as_str(), read.whole), (name, true));
        }
        // No room for another letter: it may be cut.
        let wide = letters(PILOT).wide("Jane Example");
        let (picture, flags) = local(&["Jane Example"], 22 + wide + MARGIN + 4);
        let read = in_local(&picture, &flags[0], &letters(PILOT)).unwrap();
        assert!(!read.whole);
        // Its end is under the pointer.
        let (mut picture, flags) = local(&["Jane Example"], 240);
        for (x, y) in (0..14).flat_map(|x| (0..17).map(move |y| (x, y))) {
            let light = if (x + y) % 3 == 0 { 40 } else { 235 };
            picture.put_pixel(22 + wide - 12 + x, 6 + y, Rgb([light; 3]));
        }
        let read = in_local(&picture, &flags[0], &letters(PILOT));
        assert_eq!(read, None);
        // Nor with something after it that may be the rest.
        let (mut picture, flags) = local(&["Jane Example"], 240);
        letters(PILOT).draw_on(&mut picture, "x", (22 + wide + 11, 20), LOCAL);
        let read = in_local(&picture, &flags[0], &letters(PILOT));
        assert_eq!(read, None);
        // Nothing next to the flag.
        let (picture, flags) = local(&[""], 240);
        assert_eq!(in_local(&picture, &flags[0], &letters(PILOT)), None);
    }

    /// Where the columns start: distance, name, type, corporation, alliance.
    const COLUMNS: [u32; 5] = [40, 127, 290, 420, 520];

    fn overview(entries: &[[&str; 5]]) -> (RgbImage, Vec<Flag>) {
        let letters = letters(ANY);
        let mut picture = space(640, 24 * entries.len() as u32 + 20);
        let rows = entries.iter().enumerate().map(|(i, entry)| {
            let row = Flag {
                x: 1,
                y: 6 + 24 * i as u32,
                width: 638,
                height: 12,
            };
            for (text, x) in entry.iter().zip(COLUMNS) {
                letters.draw_on(&mut picture, text, (x, i64::from(row.y + 10)), OVERVIEW);
            }
            row
        });
        let rows = rows.collect();
        (picture, rows)
    }

    fn read(entries: &[[&str; 5]]) -> Vec<Entry> {
        let (picture, rows) = overview(entries);
        on_grid(&picture, &rows, &letters(ANY), types())
    }

    #[test]
    fn pilots_and_rats_on_grid() {
        let found = read(&[
            ["12 km", "Jane Example", "Sabre", "[JANE]", "[TEST]"],
            ["48 km", "Centii Ravener", "Centii Ravener", "", ""],
            // Called like a ship, and in no alliance.
            ["1,204 m", "Loki", "Vexor", "[MADE.]", ""],
        ]);
        let pilot = |ship: &str, name: &str, tickers: &[&str]| {
            Entry::Pilot(Flying {
                ship: Some(types().ship(ship).unwrap().id),
                name: Some(Name {
                    text: name.into(),
                    whole: true,
                }),
                tickers: tickers.iter().map(|t| t.to_string()).collect(),
            })
        };
        assert_eq!(
            found,
            [
                pilot("Sabre", "Jane Example", &["JANE", "TEST"]),
                Entry::Rat,
                pilot("Vexor", "Loki", &["MADE."]),
            ]
        );
    }

    #[test]
    fn only_what_is_an_npc_for_sure_is_a_rat() {
        let rows = [
            ["12 km", "Centii Ravener", "Centii Ravener", "", ""],
            // Cut, and wider in one column.
            ["13 km", "Centum Slaughte", "Centum Slaughterer", "", ""],
            ["40 km", "CONCORD Billboa", "CONCORD Billboa", "", ""],
            // Pilots who are called like one, or like their ship.
            ["48 km", "Centii Ravener", "Loki", "", ""],
            ["48 km", "Centii Ravener", "Loki", "Centii Ravener", ""],
            ["49 km", "Sabre", "Sabre", "", ""],
            // A tower's type starts like this, too, and so does a drone's.
            ["50 km", "True Sansha", "True Sansha", "", ""],
            ["51 km", "Infiltrator II", "Infiltrator II", "", ""],
            // Somebody's, and one of which only the name is there.
            ["52 km", "Centus Overlord", "Centus Overlord", "[JANE]", ""],
            ["53 km", "Centii Ravener", "", "", ""],
        ];
        let (picture, flags) = overview(&rows);
        let is_rat =
            |found: Vec<Entry>| -> Vec<bool> { found.iter().map(|e| *e == Entry::Rat).collect() };
        let rats = [
            true, true, true, false, false, false, false, false, false, false,
        ];
        assert_eq!(is_rat(read(&rows)), rats);
        // The same once they're known.
        let mut known = Rats::default();
        let letters = letters(ANY);
        for _ in 0..2 {
            let found = known.on_grid(&picture, &flags, &letters, types());
            assert_eq!(is_rat(found), rats);
            assert_eq!(known.0.len(), 3);
        }
        assert!(known.has(&picture, &flags[0], &letters));
        assert!(!known.has(&picture, &flags[3], &letters));
        assert!(!known.has(&picture, &flags[4], &letters));
        assert!(!known.has(&picture, &flags[9], &letters));
    }

    #[test]
    fn a_name_that_may_be_cut() {
        // The type begins right after it.
        let cut = "Jane Example the 2";
        let found = read(&[["12 km", cut, "Sabre", "[JANE]", "[TEST]"]]);
        let [Entry::Pilot(flying)] = &found[..] else {
            panic!("{found:?}");
        };
        let name = flying.name.as_ref().unwrap();
        assert_eq!((name.text.as_str(), name.whole), (cut, false));
    }

    #[test]
    fn nothing_is_made_up_from_an_empty_row() {
        let found = read(&[["", "", "", "", ""]]);
        assert_eq!(found, [Entry::Unread]);
    }
}
