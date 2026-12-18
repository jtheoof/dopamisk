//! A scan as a picture, to paste in a chat: tables of text side by side,
//! in the window's colours. Drawn here, not taken off the screen, so that
//! it holds the rows that don't fit in the window.

use crate::text_render::{blend_mask, rasterize, Antialias, TextFont, TextMask};
use anyhow::Result;
use image::{ExtendedColorType, ImageEncoder as _};

/// In pixels at a scale of 1, as in the window.
const FONT: f32 = 14.;
const TITLE: f32 = 20.;
const ROW: f32 = 24.;
const MARGIN: f32 = 16.;
/// Between a cell and the next, and between tables side by side.
const GAP: f32 = 16.;
const SIDE: f32 = 32.;
/// The widest a cell gets.
const WIDEST: f32 = 240.;
/// Rows drawn of a table; what's left is only counted.
pub const ROWS: usize = 250;

type Colour = (u8, u8, u8);

#[derive(Debug, Clone, Copy)]
pub struct Colours {
    pub background: Colour,
    pub line: Colour,
    pub title: Colour,
    pub text: Colour,
    pub secondary: Colour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Text,
    /// In the secondary colour.
    Detail,
    /// Lined up on the right.
    Number,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Over the table, or none.
    pub title: String,
    /// Over its columns, or none.
    pub headers: Vec<String>,
    pub columns: Vec<Look>,
    pub rows: Vec<Vec<String>>,
}

pub struct Picture {
    pub title: String,
    /// Tables one under the other, next to the others.
    pub stacks: Vec<Vec<Table>>,
    pub colours: Colours,
    /// Of the screen it's made on: 2 for text twice as large.
    pub scale: f32,
}

struct Canvas {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}

impl Canvas {
    fn text(&mut self, x: usize, row: f32, height: f32, mask: &TextMask, colour: Colour) {
        // The baseline a little under the middle, as capitals sit there.
        let baseline = row + height / 2. + height * 0.2;
        let y = (baseline.round() as usize).saturating_sub(mask.baseline);
        let (w, h) = (self.width, self.height);
        blend_mask(&mut self.pixels, w, h, x, y, mask.width, mask, colour);
    }

    fn line(&mut self, from: usize, to: usize, y: usize, (r, g, b): Colour) {
        for x in from..to.min(self.width) {
            let at = (y * self.width + x) * 4;
            if let Some(pixel) = self.pixels.get_mut(at..at + 3) {
                pixel.copy_from_slice(&[b, g, r]);
            }
        }
    }
}

/// A table ready to draw: its texts, and how wide its columns are.
struct Drawn<'a> {
    table: &'a Table,
    title: Option<TextMask>,
    headers: Vec<TextMask>,
    rows: Vec<Vec<TextMask>>,
    more: Option<TextMask>,
    widths: Vec<usize>,
}

impl Drawn<'_> {
    fn lines(&self) -> usize {
        let headers = usize::from(!self.headers.is_empty());
        let title = usize::from(self.title.is_some());
        title + headers + self.rows.len() + usize::from(self.more.is_some())
    }

    fn width(&self, gap: usize) -> usize {
        let columns = self.widths.iter().sum::<usize>();
        let columns = columns + gap * self.widths.len().saturating_sub(1);
        let alone = [&self.title, &self.more];
        let alone = alone.iter().filter_map(|m| m.as_ref()).map(|m| m.width);
        alone.fold(columns, usize::max)
    }
}

impl Picture {
    /// As a PNG. It takes a while with hundreds of pilots: not for the UI
    /// thread.
    pub fn png(&self, font: &TextFont) -> Result<Vec<u8>> {
        let canvas = self.draw(font);
        let mut rgb = Vec::with_capacity(canvas.width * canvas.height * 3);
        for pixel in canvas.pixels.as_chunks::<4>().0 {
            rgb.extend([pixel[2], pixel[1], pixel[0]]);
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &rgb,
            canvas.width as u32,
            canvas.height as u32,
            ExtendedColorType::Rgb8,
        )?;
        Ok(png)
    }

    fn draw(&self, font: &TextFont) -> Canvas {
        let px = |n: f32| (n * self.scale).round() as usize;
        let row = ROW * self.scale;
        let (margin, gap, side) = (px(MARGIN), px(GAP), px(SIDE));
        let title = rasterize(font, &self.title, TITLE * self.scale, Antialias::Grayscale);
        let stacks: Vec<Vec<Drawn>> = self
            .stacks
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.iter().map(|t| self.prepare(font, t)).collect())
            .collect();
        let wide = |stack: &[Drawn]| stack.iter().map(|t| t.width(gap)).max().unwrap_or(0);
        // A line between the tables of a stack.
        let tall = |stack: &[Drawn]| {
            stack.iter().map(Drawn::lines).sum::<usize>() + stack.len().saturating_sub(1)
        };
        let widths: Vec<usize> = stacks.iter().map(|s| wide(s)).collect();
        let all = widths.iter().sum::<usize>() + side * widths.len().saturating_sub(1);
        let rows = stacks.iter().map(|s| tall(s)).max().unwrap_or(0);
        let top = margin as f32 + row * 1.5;

        let width = all.max(title.width) + margin * 2;
        let height = (top + row * rows as f32).ceil() as usize + margin;
        let (r, g, b) = self.colours.background;
        let mut canvas = Canvas {
            pixels: [b, g, r, 255].repeat(width * height),
            width,
            height,
        };
        canvas.text(margin, margin as f32, row, &title, self.colours.title);
        let mut x = margin;
        for (stack, width) in stacks.iter().zip(widths) {
            let mut y = top;
            for table in stack {
                self.table(&mut canvas, table, x, width, y);
                y += row * (table.lines() + 1) as f32;
            }
            x += width + side;
        }
        canvas
    }

    /// Draw a table in `width` pixels: what it doesn't need goes to its
    /// first column, so that the numbers line up with the tables above.
    fn table(&self, canvas: &mut Canvas, t: &Drawn, left: usize, width: usize, mut y: f32) {
        let gap = (GAP * self.scale).round() as usize;
        let row = ROW * self.scale;
        let spare = width.saturating_sub(t.width(gap));
        let mut cells = |cells: &[TextMask], y: f32, all: Option<Colour>| {
            let mut x = left;
            for (i, (cell, look)) in cells.iter().zip(&t.table.columns).enumerate() {
                let wide = t.widths[i] + if i == 0 { spare } else { 0 };
                let at = match look {
                    Look::Number => x + wide.saturating_sub(cell.width),
                    _ => x,
                };
                let colour = all.unwrap_or(match look {
                    Look::Detail => self.colours.secondary,
                    _ => self.colours.text,
                });
                canvas.text(at, y, row, cell, colour);
                x += wide + gap;
            }
        };
        let mut under = None;
        if let Some(title) = &t.title {
            under = Some((title, y));
            y += row;
        }
        if !t.headers.is_empty() {
            cells(&t.headers, y, Some(self.colours.secondary));
            y += row;
        }
        let first = y;
        for r in &t.rows {
            cells(r, y, None);
            y += row;
        }
        if let Some(more) = &t.more {
            canvas.text(left, y, row, more, self.colours.secondary);
        }
        if let Some((title, y)) = under {
            canvas.text(left, y, row, title, self.colours.secondary);
        }
        canvas.line(left, left + width, first as usize - 1, self.colours.line);
    }

    fn prepare<'a>(&self, font: &TextFont, table: &'a Table) -> Drawn<'a> {
        let some = |text: &str| (!text.is_empty()).then(|| self.cell(font, text));
        let rows: Vec<Vec<TextMask>> = table
            .rows
            .iter()
            .take(ROWS)
            .map(|r| r.iter().map(|c| self.cell(font, c)).collect())
            .collect();
        let headers: Vec<TextMask> = table.headers.iter().map(|h| self.cell(font, h)).collect();
        let widths = (0..table.columns.len())
            .map(|i| {
                let cells = rows.iter().chain([&headers]).filter_map(|r| r.get(i));
                cells.map(|c| c.width).max().unwrap_or(0)
            })
            .collect();
        let more = table.rows.len().saturating_sub(ROWS);
        Drawn {
            title: some(&table.title),
            more: (more > 0).then(|| self.cell(font, &format!("and {more} more"))),
            table,
            headers,
            rows,
            widths,
        }
    }

    /// A text no wider than a cell may be, cut off with "…".
    fn cell(&self, font: &TextFont, text: &str) -> TextMask {
        let draw = |text: &str| rasterize(font, text, FONT * self.scale, Antialias::Grayscale);
        let widest = WIDEST * self.scale;
        let mask = draw(text);
        if mask.width as f32 <= widest {
            return mask;
        }
        let letters: Vec<char> = text.chars().collect();
        let mut keep = (letters.len() as f32 * widest / mask.width as f32) as usize;
        loop {
            let start: String = letters[..keep].iter().collect();
            let mask = draw(&format!("{}…", start.trim_end()));
            if mask.width as f32 <= widest || keep == 0 {
                return mask;
            }
            keep -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOURS: Colours = Colours {
        background: (10, 14, 18),
        line: (40, 44, 48),
        title: (255, 255, 255),
        text: (220, 220, 220),
        secondary: (140, 140, 140),
    };

    fn picture(rows: usize, scale: f32) -> Picture {
        let long = "A pilot of a corporation with a name as long as they let it be";
        Picture {
            title: "Two Tables".into(),
            stacks: vec![
                vec![Table {
                    title: String::new(),
                    headers: vec!["Pilot".into(), "Kills".into()],
                    columns: vec![Look::Text, Look::Number],
                    // One long name is enough: cutting it takes a while.
                    rows: (0..rows)
                        .map(|i| vec![if i == 0 { long } else { "Ana" }.into(), "1,234".into()])
                        .collect(),
                }],
                vec![Table {
                    title: "Corporations".into(),
                    columns: vec![Look::Text, Look::Number],
                    rows: vec![vec!["Short".into(), "2".into()]],
                    ..Table::default()
                }],
                vec![],
            ],
            colours: COLOURS,
            scale,
        }
    }

    #[test]
    fn as_large_as_what_it_holds() {
        let font = TextFont::bundled();
        let size = |rows, scale| {
            let canvas = picture(rows, scale).draw(&font);
            assert_eq!(canvas.pixels.len(), canvas.width * canvas.height * 4);
            (canvas.width, canvas.height)
        };
        let (width, height) = size(2, 1.);
        assert!((300..600).contains(&width), "{width}");
        assert_eq!(size(4, 1.), (width, height + 2 * ROW as usize));
        assert!(size(2, 2.).1 >= height * 2 - 2);
        // Rows that aren't drawn are one line.
        assert_eq!(size(ROWS + 50, 1.), size(ROWS + 1, 1.));
        assert!(size(0, 1.).1 < height);
    }

    #[test]
    fn a_png_of_text() {
        let png = picture(3, 1.).png(&TextFont::bundled()).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgb8();
        let is = |(r, g, b): Colour| image.pixels().any(|p| p.0 == [r, g, b]);
        assert!(is(COLOURS.background) && is(COLOURS.text) && is(COLOURS.line));
        assert_eq!(image.get_pixel(0, 0).0, [10, 14, 18]);
    }

    #[test]
    fn nothing_to_show() {
        let empty = Picture {
            title: String::new(),
            stacks: vec![],
            colours: COLOURS,
            scale: 1.,
        };
        assert!(empty.png(&TextFont::bundled()).is_ok());
    }
}
