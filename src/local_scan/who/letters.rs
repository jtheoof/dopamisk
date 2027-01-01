//! Read a line of the client's text from a picture of it.
//!
//! The client draws its text with FreeType's auto-hinter: every letter
//! starts on a whole pixel and looks the same each time, whatever is
//! next to it. So the letters aren't recognised but drawn again, with
//! EVE's own font, and laid over the picture: a line is read as the row
//! of letters that explains its pixels best.
//!
//! What a pixel should be, for a letter covering `a` of it and its shadow
//! (the letter again, 1 px to the right and down) covering `s`:
//!
//!     behind * (1 - SHADOW * s) * (1 - a * opacity) + white * a * opacity
//!
//! What's behind the window isn't known. It's taken as one colour for each
//! letter, the one that fits best, so it may change along the line.

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
};
use skrifa::{FontRef, MetadataProvider};
use swash::zeno::{Command, Mask, Vector};

/// How dark the shadow is.
const SHADOW: f32 = 0.45;
/// The client brightens its letters' edges.
const GAMMA: f32 = 1.0 / 2.2;
/// A pixel this far off costs 1...
const SPREAD: f32 = 6.0;
/// ...and this far off the most one can: a star behind the window, or the
/// wrong letter.
const WORST: f32 = 48.0;
/// A letter's side is this much brighter than what's beside it.
const EDGE: f32 = 8.0;
/// Text differs this much from what's beside it, on this many rows...
const INK: f32 = 24.0;
const INK_ROWS: usize = 2;
/// ...and starts and ends at most this many columns beside that.
const BEFORE: usize = 3;
const AFTER: usize = 4;
/// How many different last letters are followed at each pixel.
const FOLLOWED: usize = 3;
/// A start this much worse than one further on isn't followed.
const HOPELESS: f32 = 150.0;

/// With a letter this far off, or another one nearly as good, a text isn't
/// taken as read.
const MISFIT: f32 = 20.0;
const DOUBT: f32 = 60.0;
/// A letter looked for is there when its pixels are less than this far off,
/// and cost less than this share of what they do with nothing there.
const FITS: f32 = 12.0;
const BETTER: f32 = 0.36;

/// Letters up to this size are drawn: twice those at 100% UI scale...
const BIGGEST: f32 = 28.0;
/// ...which have fewer pixels than this, their room included.
const MOST_PIXELS: usize = 32 * 40;

/// What a pilot's name is made of.
pub const PILOT: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-' ";
/// What's in the overview's other columns: ships, tickers, distances.
pub const ANY: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-' .,[]()&/:_+#\"";

struct Glyph {
    letter: char,
    advance: usize,
    /// Columns drawn, which may reach past the advance.
    width: usize,
    /// By row, then column: how much the letter and its shadow cover.
    cover: Vec<(f32, f32)>,
}

pub struct Letters {
    glyphs: Vec<Glyph>,
    /// Rows above the baseline, and in all.
    above: usize,
    rows: usize,
}

#[derive(Default)]
struct Path(Vec<Command>);

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(Command::MoveTo(Vector::new(x, -y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(Command::LineTo(Vector::new(x, -y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0
            .push(Command::QuadTo(Vector::new(cx, -cy), Vector::new(x, -y)));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.push(Command::CurveTo(
            Vector::new(ax, -ay),
            Vector::new(bx, -by),
            Vector::new(x, -y),
        ));
    }
    fn close(&mut self) {
        self.0.push(Command::Close);
    }
}

impl Letters {
    /// The letters in `set`, drawn `size` pixels high.
    pub fn new(font: &[u8], size: f32, set: &str) -> Option<Letters> {
        if size > BIGGEST {
            return None;
        }
        let font = FontRef::new(font).ok()?;
        let outlines = font.outline_glyphs();
        let options = HintingOptions {
            engine: Engine::Auto(None),
            target: Target::Smooth {
                mode: SmoothMode::Normal,
                symmetric_rendering: false,
                preserve_linear_metrics: false,
            },
        };
        let hinter =
            HintingInstance::new(&outlines, Size::new(size), LocationRef::default(), options)
                .ok()?;
        let widths = font.glyph_metrics(Size::new(size), LocationRef::default());
        let above = (size * 0.82).ceil() as usize;
        let rows = above + (size * 0.28).ceil() as usize;
        let mut glyphs = Vec::new();
        for letter in set.chars() {
            let id = font.charmap().map(letter)?;
            let mut path = Path::default();
            let drawn = outlines
                .get(id)?
                .draw(DrawSettings::hinted(&hinter, false), &mut path)
                .ok()?;
            let advance = drawn.advance_width.or(widths.advance_width(id))?.round() as usize;
            let (image, place) = Mask::new(&path.0[..]).render();
            let right = (place.left + place.width as i32).max(0) as usize + 1;
            let width = right.max(advance);
            let at = |x: i32, y: i32| {
                let (x, y) = (x - place.left, y - above as i32 - place.top);
                let inside =
                    (0..place.width as i32).contains(&x) && (0..place.height as i32).contains(&y);
                let a = if inside {
                    image[(y * place.width as i32 + x) as usize]
                } else {
                    0
                };
                (a as f32 / 255.0).powf(GAMMA)
            };
            let cover = (0..rows as i32)
                .flat_map(|y| (0..width as i32).map(move |x| (x, y)))
                .map(|(x, y)| (at(x, y), at(x - 1, y - 1)))
                .collect();
            glyphs.push(Glyph {
                letter,
                advance,
                width,
                cover,
            });
        }
        Some(Letters {
            glyphs,
            above,
            rows,
        })
    }
}

/// A stretch of a picture: rows and columns of red, green and blue.
pub struct Strip {
    width: usize,
    rows: usize,
    /// By column, then row.
    pixels: Vec<[f32; 3]>,
    /// How solid the text is, from 0 to 1.
    opacity: f32,
}

impl Strip {
    /// The line whose letters stand on row `baseline`, columns `x0..x1`.
    /// None when it isn't whole in the picture.
    pub fn new(
        picture: &image::RgbImage,
        letters: &Letters,
        baseline: i64,
        (x0, x1): (u32, u32),
        opacity: f32,
    ) -> Option<Strip> {
        let top = u32::try_from(baseline - letters.above as i64).ok()?;
        if top + letters.rows as u32 > picture.height() || x1 > picture.width() || x0 >= x1 {
            return None;
        }
        let pixels = (x0..x1)
            .flat_map(|x| (top..top + letters.rows as u32).map(move |y| (x, y)))
            .map(|(x, y)| picture.get_pixel(x, y).0.map(f32::from))
            .collect();
        Some(Strip {
            width: (x1 - x0) as usize,
            rows: letters.rows,
            pixels,
            opacity,
        })
    }
}

impl Strip {
    /// Columns `from..to` of it.
    pub fn cut(&self, from: usize, to: usize) -> Strip {
        Strip {
            width: to - from,
            rows: self.rows,
            pixels: self.pixels[from * self.rows..to * self.rows].to_vec(),
            opacity: self.opacity,
        }
    }

    /// Where there may be text, as columns `from..to`: what's further than
    /// `gap` from the next is apart.
    pub fn stretches(&self, gap: usize) -> Vec<(usize, usize)> {
        let columns: Vec<_> = self.pixels.chunks(self.rows).collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for x in 1..self.width {
            let pairs = columns[x].iter().zip(columns[x - 1]);
            let ink = pairs.filter(|(a, b)| (a[1] - b[1]).abs() > INK).count();
            if ink < INK_ROWS {
                continue;
            }
            match found.last_mut() {
                Some((_, last)) if x - *last <= gap => *last = x,
                _ => found.push((x, x)),
            }
        }
        let around = |(from, to): (usize, usize)| {
            (from.saturating_sub(BEFORE), (to + AFTER).min(self.width))
        };
        found.into_iter().map(around).collect()
    }

    /// The columns that differ from the one before: a letter's side does.
    fn edges(&self) -> Vec<bool> {
        let columns: Vec<_> = self.pixels.chunks(self.rows).collect();
        let differ = |a: &[[f32; 3]], b: &[[f32; 3]]| {
            let far = |(a, b): (&[f32; 3], &[f32; 3])| (a[1] - b[1]).abs() > EDGE;
            a.iter().zip(b).filter(|&p| far(p)).count() >= 1
        };
        (0..self.width)
            .map(|x| x == 0 || differ(columns[x], columns[x - 1]))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct Line {
    #[cfg(test)]
    pub text: String,
    /// How far off a pixel of the text is on average (root mean square, at
    /// most `WORST`).
    pub off: f32,
    /// The texts of a row.
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub text: String,
    /// Where it starts and ends in the strip.
    pub start: usize,
    pub end: usize,
    /// How far off the pixels of its worst letter are.
    pub worst: f32,
    /// How much more it would cost with its least sure letter replaced by
    /// another one as wide.
    pub margin: f32,
}

impl Cell {
    /// Whether it's read for sure.
    pub fn sure(&self) -> bool {
        self.worst < MISFIT && self.margin > DOUBT
    }
}

/// How a place was reached.
#[derive(Clone, Copy)]
struct Step {
    cost: f32,
    /// The last letter, or none yet, or no more.
    last: Last,
    /// Where it started, and which of the ways there.
    from: (usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Last {
    Before,
    Letter(usize),
    After,
}

impl Letters {
    /// What drawing `glyph` (or nothing) on columns `x..x + width` costs,
    /// `last` being the letter before it, which may reach into them.
    fn cost(
        &self,
        strip: &Strip,
        x: usize,
        width: usize,
        glyph: Option<&Glyph>,
        last: Option<&Glyph>,
        most: f32,
    ) -> f32 {
        let reach = |g: &Glyph, column: usize, row: usize| {
            if column < g.width {
                g.cover[row * g.width + column]
            } else {
                (0.0, 0.0)
            }
        };
        // pixel = behind * keeps + adds
        let mut model = [(0.0f32, 0.0f32); MOST_PIXELS];
        let n = width * strip.rows;
        let mut square = 0.0;
        let mut behind = [0.0f32; 3];
        for dx in 0..width {
            for y in 0..strip.rows {
                let mut c = glyph.map_or((0.0, 0.0), |g| reach(g, dx, y));
                if let Some(l) = last {
                    let o = reach(l, l.advance + dx, y);
                    c = (c.0.max(o.0), c.1.max(o.1));
                }
                let a = c.0 * strip.opacity;
                let keeps = (1.0 - SHADOW * c.1) * (1.0 - a);
                let adds = 255.0 * a;
                model[dx * strip.rows + y] = (keeps, adds);
                square += keeps * keeps;
                let p = strip.pixels[(x + dx) * strip.rows + y];
                for i in 0..3 {
                    behind[i] += (p[i] - adds) * keeps;
                }
            }
        }
        let behind = behind.map(|b| (b / square.max(0.01)).clamp(0.0, 255.0));
        let mut cost = 0.0;
        let pixels = &strip.pixels[x * strip.rows..(x + width) * strip.rows];
        for (p, (keeps, adds)) in pixels.iter().zip(&model[..n]) {
            let mut off = 0.0;
            for i in 0..3 {
                let d = p[i] - behind[i] * keeps - adds;
                off += d * d;
            }
            cost += (off / 3.0).min(WORST * WORST);
            if cost > most * SPREAD * SPREAD {
                return f32::INFINITY;
            }
        }
        cost / (SPREAD * SPREAD)
    }

    /// Read `strip`: nothing, then a text (or a `row` of them, with any
    /// room in between), then nothing to its end.
    pub fn read(&self, strip: &Strip, row: bool) -> Option<Line> {
        let w = strip.width;
        let widest = self.glyphs.iter().map(|g| g.advance).max()?;
        let mut ways: Vec<Vec<Step>> = vec![Vec::new(); w + widest + 1];
        ways[0].push(Step {
            cost: 0.0,
            last: Last::Before,
            from: (0, 0),
        });
        let glyph = |last: Last| match last {
            Last::Letter(i) => Some(&self.glyphs[i]),
            _ => None,
        };
        fn add(ways: &mut Vec<Step>, step: Step) {
            match ways.iter_mut().find(|s| s.last == step.last) {
                Some(s) if s.cost <= step.cost => return,
                Some(s) => *s = step,
                None => ways.push(step),
            }
            ways.sort_by(|a, b| a.cost.total_cmp(&b.cost));
            ways.truncate(FOLLOWED);
        }
        let edges = strip.edges();
        for x in 0..w {
            let further = (x + 1..(x + widest).min(w) + 1)
                .flat_map(|x| ways[x].first())
                .map(|s| s.cost)
                .fold(f32::INFINITY, f32::min);
            for k in 0..ways[x].len() {
                let step = ways[x][k];
                if step.cost > further + HOPELESS {
                    continue;
                }
                let before = glyph(step.last);
                // Nothing.
                let space = before.is_some_and(|g| g.letter == ' ');
                if !space {
                    let last = match step.last {
                        Last::Before => Last::Before,
                        _ => Last::After,
                    };
                    let cost = self.cost(strip, x, 1, None, before, f32::INFINITY);
                    add(
                        &mut ways[x + 1],
                        Step {
                            cost: step.cost + cost,
                            last,
                            from: (x, k),
                        },
                    );
                }
                if step.last == Last::After && !row {
                    continue;
                }
                // A letter starts at its ink, or a column or two before.
                let starts = !matches!(step.last, Last::Letter(_));
                if starts && !edges[x..(x + 3).min(w)].contains(&true) {
                    continue;
                }
                for (i, g) in self.glyphs.iter().enumerate() {
                    let to = x + g.advance;
                    let blank = space || !matches!(step.last, Last::Letter(_));
                    if to > w || (g.letter == ' ' && blank) {
                        continue;
                    }
                    let there = &ways[to];
                    let most = match there.len() {
                        FOLLOWED => there[FOLLOWED - 1].cost - step.cost,
                        _ => f32::INFINITY,
                    };
                    if most <= 0.0 {
                        continue;
                    }
                    let cost = self.cost(strip, x, g.advance, Some(g), before, most);
                    if cost.is_finite() {
                        add(
                            &mut ways[to],
                            Step {
                                cost: step.cost + cost,
                                last: Last::Letter(i),
                                from: (x, k),
                            },
                        );
                    }
                }
            }
        }
        // Back from the end.
        let mut text: Vec<(usize, usize)> = Vec::new();
        let (mut x, mut k) = (w, 0);
        while x > 0 {
            let step = *ways[x].get(k)?;
            if let Last::Letter(i) = step.last {
                text.push((step.from.0, i));
            }
            (x, k) = step.from;
        }
        text.reverse();
        if text.is_empty() {
            return None;
        }
        let mut line = Line {
            #[cfg(test)]
            text: text.iter().map(|&(_, i)| self.glyphs[i].letter).collect(),
            off: 0.0,
            cells: Vec::new(),
        };
        let (mut all, mut pixels) = (0.0, 0);
        for (n, &(x, i)) in text.iter().enumerate() {
            let before = n
                .checked_sub(1)
                .map(|n| (text[n].0, &self.glyphs[text[n].1]))
                .filter(|(at, g)| at + g.advance == x)
                .map(|(_, g)| g);
            let g = &self.glyphs[i];
            let cost = |g: &Glyph| self.cost(strip, x, g.advance, Some(g), before, f32::INFINITY);
            let own = cost(g);
            all += own;
            pixels += g.advance * strip.rows;
            let off = (own / (g.advance * strip.rows) as f32).sqrt() * SPREAD;
            let mut doubt = f32::INFINITY;
            for other in &self.glyphs {
                if other.advance == g.advance && other.letter != g.letter {
                    doubt = doubt.min(cost(other) - own);
                }
            }
            match line.cells.last_mut() {
                Some(c) if c.end == x => {
                    c.text.push(g.letter);
                    c.end += g.advance;
                    c.worst = c.worst.max(off);
                    c.margin = c.margin.min(doubt);
                }
                _ => line.cells.push(Cell {
                    text: g.letter.into(),
                    start: x,
                    end: x + g.advance,
                    worst: off,
                    margin: doubt,
                }),
            }
        }
        line.off = (all / pixels as f32).sqrt() * SPREAD;
        Some(line)
    }
}

/// To look for a known text, over whatever is behind it.
impl Letters {
    /// How wide `text` is.
    pub fn wide(&self, text: &str) -> u32 {
        let advance = |c| self.glyph(c).map_or(0, |g| g.advance);
        text.chars().map(advance).sum::<usize>() as u32
    }

    fn glyph(&self, letter: char) -> Option<&Glyph> {
        self.glyphs.iter().find(|g| g.letter == letter)
    }

    /// Whether all but `most` letters of `text` are in `strip`, the first
    /// one at column `x`.
    pub fn is_there(&self, strip: &Strip, text: &str, mut x: usize, most: usize) -> bool {
        let mut missing = 0;
        for letter in text.chars() {
            let Some(g) = self.glyph(letter) else {
                return false;
            };
            let width = g.advance;
            if x + width > strip.width {
                return false;
            }
            if letter != ' ' {
                let cost = |g| self.cost(strip, x, width, g, None, f32::INFINITY);
                let drawn = cost(Some(g));
                let pixels = (width * strip.rows) as f32;
                let fits = (drawn / pixels).sqrt() * SPREAD < FITS;
                if !(fits && drawn < cost(None) * BETTER) {
                    missing += 1;
                }
                if missing > most {
                    return false;
                }
            }
            x += width;
        }
        true
    }
}

/// For tests, whose pictures are drawn with the same letters.
#[cfg(test)]
impl Letters {
    /// Draw `text` from column `x` of a picture on, standing on `baseline`.
    pub fn draw_on(
        &self,
        picture: &mut image::RgbImage,
        text: &str,
        (x, baseline): (u32, i64),
        opacity: f32,
    ) {
        let across = (x, picture.width());
        let mut strip = Strip::new(picture, self, baseline, across, opacity).unwrap();
        self.draw(&mut strip, text, 0);
        let top = baseline as u32 - self.above as u32;
        for (i, pixel) in strip.pixels.iter().enumerate() {
            let (dx, dy) = ((i / strip.rows) as u32, (i % strip.rows) as u32);
            picture.put_pixel(x + dx, top + dy, image::Rgb(pixel.map(|v| v as u8)));
        }
    }

    pub fn draw(&self, strip: &mut Strip, text: &str, mut x: usize) {
        let before = strip.pixels.clone();
        let mut cover = vec![(0.0f32, 0.0f32); strip.pixels.len()];
        for letter in text.chars() {
            let Some(g) = self.glyphs.iter().find(|g| g.letter == letter) else {
                continue;
            };
            for dx in 0..g.width {
                for y in 0..strip.rows {
                    let Some(c) = cover.get_mut((x + dx) * strip.rows + y) else {
                        continue;
                    };
                    let own = g.cover[y * g.width + dx];
                    *c = (c.0.max(own.0), c.1.max(own.1));
                }
            }
            x += g.advance;
        }
        for ((p, b), c) in strip.pixels.iter_mut().zip(before).zip(cover) {
            let a = c.0 * strip.opacity;
            for i in 0..3 {
                p[i] = (b[i] * (1.0 - SHADOW * c.1) * (1.0 - a) + 255.0 * a).round();
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// The font of the tests: EVE's can't come with Dopamisk.
    pub const FONT: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");

    /// The same letters at random each time.
    pub struct Random(pub u64);

    impl Random {
        pub fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 20) as usize % n
        }

        fn name(&mut self) -> String {
            let set: Vec<char> = PILOT.chars().filter(|c| c.is_alphanumeric()).collect();
            let mut word = |n| {
                (0..n)
                    .map(|_| set[self.below(set.len())])
                    .collect::<String>()
            };
            format!("{} {}", word(6), word(8))
        }
    }

    /// Something behind the window: a glow, brighter to the right, and stars.
    fn scene(light: u8, stars: usize, random: &mut Random) -> RgbImage {
        let mut picture = RgbImage::from_fn(260, 30, |x, y| {
            let glow = (u32::from(light) + x / 8 + y / 4).min(255) as u8;
            Rgb([glow, glow.saturating_sub(4), glow / 2 + 10])
        });
        for _ in 0..stars {
            let (x, y) = (random.below(260) as u32, random.below(30) as u32);
            picture.put_pixel(x, y, Rgb([230, 230, 255]));
        }
        picture
    }

    fn read(letters: &Letters, picture: &RgbImage, opacity: f32) -> Option<Line> {
        let strip = Strip::new(picture, letters, 20, (0, picture.width()), opacity)?;
        letters.read(&strip, false)
    }

    #[test]
    fn reads_made_up_names_over_anything() {
        let letters = Letters::new(FONT, 14.0, PILOT).unwrap();
        let mut random = Random(7);
        for light in [0, 20, 60, 120, 200] {
            let mut unsure = 0;
            for _ in 0..6 {
                let name = random.name();
                let mut picture = scene(light, 4, &mut random);
                letters.draw_on(&mut picture, &name, (3, 20), 0.75);
                let line = read(&letters, &picture, 0.75);
                match line.filter(|l| l.cells.iter().all(Cell::sure)) {
                    Some(line) => assert_eq!(line.text, name, "over {light}"),
                    None => unsure += 1,
                }
            }
            assert!(unsure <= 2, "{unsure} not read over {light}");
        }
    }

    #[test]
    fn says_so_when_it_is_not_sure() {
        let letters = Letters::new(FONT, 14.0, PILOT).unwrap();
        // Letters it doesn't know, or of another size.
        let others = Letters::new(FONT, 14.0, "#&@%").unwrap();
        let bigger = Letters::new(FONT, 17.0, PILOT).unwrap();
        for (drawn, text) in [(&others, "#&@%"), (&bigger, "Jane Example")] {
            let mut picture = scene(20, 0, &mut Random(1));
            drawn.draw_on(&mut picture, text, (3, 20), 0.75);
            let line = read(&letters, &picture, 0.75);
            assert!(
                line.is_none_or(|l| !l.cells.iter().all(Cell::sure)),
                "{text}"
            );
        }
        // Nothing there.
        let empty = read(&letters, &scene(20, 0, &mut Random(1)), 0.75);
        assert!(empty.is_none());
    }

    #[test]
    fn stretches_are_apart() {
        let letters = Letters::new(FONT, 14.0, PILOT).unwrap();
        let mut picture = scene(20, 0, &mut Random(1));
        letters.draw_on(&mut picture, "Jane Example", (10, 20), 0.75);
        letters.draw_on(&mut picture, "Sabre", (150, 20), 0.75);
        let strip = Strip::new(&picture, &letters, 20, (0, 260), 0.75).unwrap();
        let found = strip.stretches(12);
        assert_eq!(found.len(), 2);
        let read = |(from, to)| letters.read(&strip.cut(from, to), false).unwrap().text;
        assert_eq!(read(found[0]), "Jane Example");
        assert_eq!(read(found[1]), "Sabre");
    }
}
