//! Draws New Eden as its regions, and the way into one
//! (docs/design.md, Regions): a plate for each with its name, what's there,
//! and a bar of its systems' colours. `crate::map::regions` has where
//! they are.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    fill, px, App, Bounds, ContentMask, Corners, Hsla, Pixels, ShapedLine, SharedString, TextAlign,
    TextRun, Window,
};

use super::canvas::{
    blend, dashed, icon, length, line, pt, radius, shorten, square_at, touches, Area, Hit, Names,
    OnTop, Scene, Stroke, CLOSE, DASH, GATE_GAP, STUB, STUB_DASH, XY,
};
use super::own::{self, Face, Own};
use super::plates::edge;
use super::Lens;
use crate::map::chart::{Camera, Chart, Crosses};
use crate::map::colors::{self, age_color};
use crate::map::intel::Age;
use crate::map::regions::{between, plate, shares, Regions};
use crate::panel::kit::{assets, Legend, Sign};
use crate::panel::screens::intel_card;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::places::Places;

/// A plate in a window of this size has text as big as elsewhere; it grows
/// slower than the window does, between these.
const USUAL: XY = (1200.0, 650.0);
const GROWS: f32 = 0.35;
pub const SCALES: XY = (0.75, 1.8);
/// How high its name and a line of signs are, the bar at its bottom, and
/// what's free beside the text and over the bar.
const NAME: f32 = 16.0;
const SIGNS: f32 = 14.0;
const BAR: f32 = 2.5;
const PAD: XY = (7.0, 2.0);
/// It has room for this much below its name, whatever the name is, on so
/// many lines: enough for all there can be, with fewer portraits.
const LEAST: f32 = 84.0;
const LINES: usize = 2;
/// A portrait, any other sign, the ring among them, and what's between two
/// portraits, a sign and its count, and two signs.
const FACE: f32 = 13.0;
const SIGN: f32 = 12.0;
const RING: f32 = 10.0;
const FACES_APART: f32 = 1.0;
const BEFORE_COUNT: f32 = 2.0;
const GAP: f32 = 4.0;
/// The most portraits, and names of characters in a tooltip's line.
const FACES: usize = 3;
const NAMES: usize = 2;
/// How much of the colour a line between regions has, and beside those of
/// the region pointed at; and what's left of the plates it doesn't lead to.
const LINE: f32 = 0.42;
const LINE_ASIDE: f32 = 0.16;
const ASIDE: f32 = 0.38;

/// How big plates are in a window of `w` × `h`.
pub fn scale_in((w, h): XY) -> f32 {
    let bigger = (w * h) / (USUAL.0 * USUAL.1);
    bigger.max(0.01).powf(GROWS).clamp(SCALES.0, SCALES.1)
}

/// How wide a plate is for a name alone, and how big it is with something
/// below: it has room for that at any time, so that nothing moves when it
/// comes.
pub fn plate_size(name: &str, scale: f32, font: &SharedString, window: &Window) -> (f32, XY) {
    let ink = gpui::black();
    let name = shape(name.to_string().into(), scale, font, ink, window);
    let (name, sides) = (f32::from(name.width), 2.0 * PAD.0 * scale);
    let most = name.max(LEAST * scale) + sides;
    let high = (high(LINES) * scale).ceil();
    ((name + sides).ceil(), (most.ceil(), high))
}

fn high(lines: usize) -> f32 {
    NAME + lines as f32 * SIGNS + PAD.1 + BAR
}

/// How big a count is by its sign.
const COUNT: f32 = 0.92;

fn shape(
    said: SharedString,
    scale: f32,
    font: &SharedString,
    ink: Hsla,
    window: &Window,
) -> ShapedLine {
    let run = TextRun {
        len: said.len(),
        font: gpui::font(font.clone()),
        color: ink,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let at = px(f32::from(text::DETAIL) * scale);
    window.text_system().shape_line(said, at, &[run], None)
}

/// What's told of a region, in the order it's drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Its systems where hostiles were reported, and how long ago the last
    /// were.
    Hostiles(Age),
    Wormholes,
    Characters,
    Own(Own),
}

/// What's known of a region.
#[derive(Default, Clone)]
pub struct There {
    pub name: SharedString,
    /// In how many of its systems hostiles were reported, and when last.
    pub reported: usize,
    pub last: i64,
    pub wormholes: usize,
    /// Characters, the main first.
    pub who: Vec<(String, Face)>,
    /// What else is the player's, how many there are, and whose.
    pub own: Vec<(Own, usize, Vec<String>)>,
    /// The colours of its systems, as parts of one.
    pub colours: Vec<(Option<u32>, f32)>,
    /// The signs on its plate, line by line.
    lines: Vec<Vec<Piece>>,
}

/// A sign on a plate, with what's beside it.
#[derive(Clone)]
struct Piece {
    told: Told,
    /// The portraits instead of the sign.
    faces: Vec<Face>,
    count: Option<String>,
    wide: f32,
}

/// So many of the names, then how many more.
fn names(all: &[String]) -> String {
    let mut said = all[..all.len().min(NAMES)].join(", ");
    if all.len() > NAMES {
        said.push_str(&format!(", +{}", all.len() - NAMES));
    }
    said
}

impl There {
    /// What there is, each with how many.
    fn told(&self, now: i64) -> Vec<(Told, usize)> {
        let own = |own: Own| {
            let there = self.own.iter().find(|(o, ..)| *o == own);
            (Told::Own(own), there.map_or(0, |(_, n, _)| *n))
        };
        let all = [
            (Told::Hostiles(Age::of(now - self.last)), self.reported),
            (Told::Wormholes, self.wormholes),
            own(Own::Home),
            (Told::Characters, self.who.len()),
            own(Own::Clone),
            own(Own::Assets),
        ];
        all.into_iter().filter(|(_, n)| *n > 0).collect()
    }

    /// Lay out the signs in lines as wide as `room`: with as many portraits
    /// as there's room for, then none. `wide` is that of a count.
    fn lay(&mut self, now: i64, room: f32, scale: f32, wide: impl Fn(&str) -> f32) {
        let told = self.told(now);
        let piece = |&(told, n): &(Told, usize), faces: usize| {
            let (faces, count) = match told {
                Told::Characters if faces > 0 => {
                    let shown = self.who.iter().take(faces).map(|(_, face)| face.clone());
                    let more = n.saturating_sub(faces);
                    (shown.collect(), (more > 0).then(|| format!("+{more}")))
                }
                // That there are any is all it says.
                Told::Own(Own::Assets) => (Vec::new(), None),
                _ => (Vec::new(), (n > 1).then(|| n.to_string())),
            };
            let sign = match faces.len() {
                0 => SIGN,
                n => n as f32 * (FACE + FACES_APART) - FACES_APART,
            };
            let count_wide = count.as_ref().map(|c| BEFORE_COUNT * scale + wide(c));
            Piece {
                told,
                wide: sign * scale + count_wide.unwrap_or(0.0),
                faces,
                count,
            }
        };
        for faces in (0..=FACES).rev() {
            let mut lines: Vec<Vec<Piece>> = Vec::new();
            for told in &told {
                let piece = piece(told, faces);
                match lines.last_mut() {
                    Some(line) if across(line, scale) + GAP * scale + piece.wide <= room => {
                        line.push(piece)
                    }
                    _ => lines.push(vec![piece]),
                }
            }
            let fits = lines.len() <= LINES;
            lines.truncate(LINES);
            self.lines = lines;
            if fits {
                break;
            }
        }
    }

    /// What's there in words, for its tooltip and a screen reader.
    pub fn legend(&self, now: i64, t: &Tokens) -> Legend {
        let of = |n: usize, one: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {one}s"),
        };
        let whose = |own: Own| {
            let there = self.own.iter().find(|(o, ..)| *o == own);
            there.map_or(String::new(), |(.., whose)| names(whose))
        };
        let who: Vec<String> = self.who.iter().map(|(name, _)| name.clone()).collect();
        let line = |(told, n): (Told, usize)| match told {
            Told::Hostiles(age) => {
                let systems = if n == 1 {
                    "1 system"
                } else {
                    &format!("{n} systems")
                };
                let ink = color(Rgb(age_color(age)));
                let sign = Sign::Ring(ink, age != Age::Old);
                let ago = intel_card::age(now - self.last);
                (sign, format!("{systems} with hostiles, {ago} ago"))
            }
            Told::Wormholes => {
                let ink = color(Rgb(colors::WORMHOLE));
                (Sign::Picture(assets::WORMHOLE_SVG, ink), of(n, "wormhole"))
            }
            Told::Characters => {
                let sign = Sign::Picture(own::PILOT.1, color(t.primary));
                (sign, format!("{}: {}", of(n, "character"), names(&who)))
            }
            Told::Own(own) => {
                let said = match own {
                    Own::Home => of(n, "home station"),
                    Own::Clone => of(n, "jump clone"),
                    Own::Assets => "Assets".into(),
                };
                let sign = Sign::Picture(own.picture().1, color(t.text));
                (sign, format!("{said}: {}", whose(own)))
            }
        };
        let lines = self.told(now).into_iter().map(line).collect();
        Legend::with_signs(&self.name, lines)
    }

    /// Whether there's anything but its name and colours to tell.
    pub fn has_news(&self) -> bool {
        !self.lines.is_empty()
    }

    /// Whether the sign for characters is on it, in place of a portrait.
    pub fn has_pilot(&self) -> bool {
        let mut pieces = self.lines.iter().flatten();
        pieces.any(|p| p.told == Told::Characters && !p.faces.iter().any(Option::is_some))
    }

    /// What most of its systems that say something are coloured.
    fn colour(&self) -> Option<u32> {
        let said = self.colours.iter().filter(|(ink, _)| ink.is_some());
        said.max_by(|a, b| a.1.total_cmp(&b.1)).and_then(|c| c.0)
    }
}

/// How wide a line of signs is.
fn across(line: &[Piece], scale: f32) -> f32 {
    let between = GAP * scale * line.len().saturating_sub(1) as f32;
    line.iter().map(|piece| piece.wide).sum::<f32>() + between
}

/// The regions as a frame shows them.
pub struct Overview {
    pub regions: Arc<Regions>,
    /// Of all of New Eden.
    pub chart: Rc<Chart>,
    /// The middle of each plate, whether it's drawn, and how big it is at
    /// most.
    pub at: Vec<XY>,
    pub fits: Vec<bool>,
    pub sizes: Vec<(f32, XY)>,
    pub scale: f32,
    pub there: Vec<There>,
    /// On the way into one, by its index: how much of it.
    pub into: Option<usize>,
    pub part: f32,
    /// Where that region is seen from, if it isn't the chart any more.
    pub from: Option<Camera>,
}

impl Overview {
    /// Lay out what's on the plates, once their sizes are known.
    pub fn lay(&mut self, now: i64, font: &SharedString, window: &Window) {
        let scale = self.scale;
        let wide = |said: &str| {
            let said = said.to_string().into();
            f32::from(shape(said, scale * COUNT, font, gpui::black(), window).width)
        };
        for (there, (_, most)) in self.there.iter_mut().zip(&self.sizes) {
            there.lay(now, most.0 - 2.0 * PAD.0 * scale, scale, wide);
        }
    }

    /// Where a plate is, with what's on it.
    pub fn area(&self, i: usize) -> Area {
        let lines = &self.there[i].lines;
        let (alone, (most, _)) = self.sizes[i];
        let widest = lines.iter().map(|line| across(line, self.scale));
        let widest = widest.fold(0.0, f32::max) + 2.0 * PAD.0 * self.scale;
        let wide = alone.max(widest.ceil()).min(most.max(alone));
        let ((x0, y0), (x1, y1)) = plate(self.at[i], (wide, high(lines.len()) * self.scale));
        ((x0.round(), y0.round()), (x1.round(), y1.round()))
    }
}

/// How visible it all is on the way.
struct Fade {
    plates: f32,
    lines: f32,
    gates: f32,
    systems: f32,
    /// What isn't of the region one flies into.
    others: f32,
}

impl Fade {
    fn at(part: f32, gone: f32) -> Self {
        let left = |v: f32| 1.0 - v.min(1.0);
        Fade {
            plates: left(gone * 2.2),
            lines: left(gone * 1.6),
            gates: ((gone - 0.35) / 0.65).max(0.0),
            systems: (gone * 2.5).min(1.0),
            others: left(((part - 0.55) / 0.4).max(0.0)),
        }
    }
}

impl Scene {
    pub fn paint_overview(
        &self,
        over: &Overview,
        lens: &RefCell<Lens>,
        on_top: &RefCell<OnTop>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let camera = self.measure(lens, bounds);
        let camera = over.from.unwrap_or(camera);
        let part = over.part;
        let way = over.into.map(|into| {
            let on_the_way = over.regions.on_the_way(&over.at, into, part, camera, size);
            (into, on_the_way.0, on_the_way.1)
        });
        let fade = Fade::at(part, way.as_ref().map_or(0.0, |(.., gone)| *gone));
        let middle = |i: usize| match &way {
            Some((_, placed, _)) => placed[i].at,
            None => over.at[i],
        };
        let middles: Vec<XY> = (0..over.at.len())
            .map(|i| (origin.0 + middle(i).0, origin.1 + middle(i).1))
            .collect();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, color(self.tokens.map_background)));
            if fade.lines > 0.0 {
                self.paint_lines(over, &middles, fade.lines, &bounds, window, cx);
            }
            if let Some((into, placed, _)) = &way {
                let chart = &*over.chart;
                let at = |node: usize| {
                    let of = over.regions.of[node]?;
                    let (x, y) = chart.nodes[node].at;
                    let (mx, my) = over.regions.all[of].middle;
                    let ((left, top), by) = (middles[of], placed[of].scale);
                    Some((left + (x - mx) * by, top + (y - my) * by))
                };
                let places: Vec<Option<XY>> = (0..chart.nodes.len()).map(at).collect();
                let gap = placed[*into].scale * chart.spacing;
                self.paint_gates(over, &places, &fade, gap, &bounds, window, cx);
                self.paint_systems(over, &places, &fade, gap, &bounds, window);
            }
            if fade.plates > 0.0 {
                self.paint_plates(over, &middles, fade.plates, window, cx);
            }
        });
        // On the way there's nothing to press.
        let areas = (0..over.at.len()).filter(|&i| part == 0.0 && over.fits[i]);
        let areas = areas.map(|i| {
            let ((x0, y0), (x1, y1)) = over.area(i);
            let area = (
                (x0 + origin.0, y0 + origin.1),
                (x1 + origin.0, y1 + origin.1),
            );
            (over.regions.all[i].id, area)
        });
        lens.borrow_mut().names = Names::of_regions(areas.collect());
        *on_top.borrow_mut() = OnTop::default();
    }

    /// The region that's lit, by its index.
    fn lit(&self, over: &Overview) -> Option<usize> {
        self.hovered_region.and_then(|id| over.regions.find(id))
    }

    fn paint_lines(
        &self,
        over: &Overview,
        middles: &[XY],
        strength: f32,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let t = &self.tokens;
        let lit = self.lit(over);
        let mut blends = Vec::new();
        window.paint_layer(|window| {
            for &(a, b) in &over.regions.lines {
                let (from, to) = (middles[a], middles[b]);
                if !(over.fits[a] && over.fits[b] && touches(from, to, bounds)) {
                    continue;
                }
                let on = lit.is_some_and(|lit| lit == a || lit == b);
                let ink = |i: usize| {
                    let (ink, much) = match lit {
                        Some(_) if on => (t.primary, 0.9),
                        lit => {
                            let ink = over.there[i].colour().map_or(t.map_gate, Rgb);
                            (ink, if lit.is_some() { LINE_ASIDE } else { LINE })
                        }
                    };
                    t.map_background.mix(ink, much * strength)
                };
                let (ink, into) = blend((ink(a), ink(b)), length(from, to));
                line(Stroke::Solid, from, to, ink, window, cx);
                blends.extend(into.map(|ink| (from, to, ink)));
            }
        });
        window.paint_layer(|window| {
            for (a, b, ink) in blends {
                line(Stroke::Fade, a, b, ink, window, cx);
            }
        });
    }

    /// The gates between systems, as they are on the chart one gets to.
    #[allow(clippy::too_many_arguments)]
    fn paint_gates(
        &self,
        over: &Overview,
        places: &[Option<XY>],
        fade: &Fade,
        gap: f32,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        if fade.gates <= 0.0 {
            return;
        }
        let (into, chart) = (over.into, &*over.chart);
        let r = radius(gap);
        // As it gets there they're as on its map.
        let late = into.is_some() && over.part > 0.5 && gap >= CLOSE;
        let landed = ((over.part - 0.5) * 2.0).max(0.0);
        let mut blends = Vec::new();
        window.paint_layer(|window| {
            for g in &chart.gates {
                let (Some(mut a), Some(mut b)) = (places[g.a], places[g.b]) else {
                    continue;
                };
                let inside = |node: usize| into.is_some() && over.regions.of[node] == into;
                let (a_in, b_in) = (inside(g.a), inside(g.b));
                let seen = if a_in || b_in { 1.0 } else { fade.others };
                if seen <= 0.0 {
                    continue;
                }
                let (mut from, mut to) = (g.a, g.b);
                let leaves = a_in != b_in;
                if leaves {
                    if b_in {
                        std::mem::swap(&mut a, &mut b);
                        std::mem::swap(&mut from, &mut to);
                    }
                    // It ends as a stub.
                    let long = length(a, b).max(1.0);
                    let short = between(1.0, (STUB / long).min(1.0), landed);
                    b = (between(a.0, b.0, short), between(a.1, b.1, short));
                }
                if !touches(a, b, bounds) {
                    continue;
                }
                let system = |node: usize| chart.nodes[node].system;
                let much = self.gate_strength(g, chart.kind) * fade.gates * seen;
                let inks = self.gate_inks(system(from), system(to), much);
                if late && g.crosses != Crosses::Nothing && (a_in || b_in) {
                    let (a, b) = shorten(a, b, r + GATE_GAP);
                    let dash = if leaves { STUB_DASH } else { DASH };
                    dashed(a, b, dash, inks, window, cx);
                    continue;
                }
                let (a, b) = shorten(a, b, if late { r + GATE_GAP } else { 0.0 });
                let (ink, into) = blend(inks, length(a, b));
                line(Stroke::Solid, a, b, ink, window, cx);
                blends.extend(into.map(|ink| (a, b, ink)));
            }
        });
        window.paint_layer(|window| {
            for (a, b, ink) in blends {
                line(Stroke::Fade, a, b, ink, window, cx);
            }
        });
    }

    fn paint_systems(
        &self,
        over: &Overview,
        places: &[Option<XY>],
        fade: &Fade,
        gap: f32,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
    ) {
        let r = radius(gap);
        window.paint_layer(|window| {
            for (node, at) in places.iter().enumerate() {
                let Some(at) = at.filter(|at| bounds.contains(&pt(*at))) else {
                    continue;
                };
                let inside = over.into.is_none() || over.regions.of[node] == over.into;
                let seen = fade.systems * if inside { 1.0 } else { fade.others };
                if seen > 0.0 {
                    let mut dot = self.dot(over.chart.nodes[node].system, at, r);
                    dot.fade(seen);
                    dot.paint(window);
                }
            }
        });
    }

    fn paint_plates(
        &self,
        over: &Overview,
        middles: &[XY],
        seen: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = &self.tokens;
        let lit = self.lit(over);
        let k = over.scale;
        let shown: Vec<usize> = (0..middles.len()).filter(|&i| over.fits[i]).collect();
        // Those it doesn't lead to are dimmer.
        let of = |i: usize| match lit {
            Some(lit) if !over.regions.are_near(lit, i) => seen * ASIDE,
            _ => seen,
        };
        // Moved from where it stands still.
        let area = |i: usize| {
            let ((x0, y0), (x1, y1)) = over.area(i);
            let ((x, y), (hx, hy)) = (middles[i], over.at[i]);
            let (dx, dy) = ((x - hx).round(), (y - hy).round());
            ((x0 + dx, y0 + dy), (x1 + dx, y1 + dy))
        };
        window.paint_layer(|window| {
            for &i in &shown {
                let there = &over.there[i];
                let is_lit = lit == Some(i);
                let pressed = is_lit && matches!(self.pressed, Some(Hit::Region(_)));
                let ground = match is_lit {
                    true if pressed => t.surface_popup.mix(t.pressed, 0.8),
                    true => t.surface_popup.mix(t.hover, 0.8),
                    false => t.surface_popup,
                };
                let age = self.now - there.last;
                let (ink, wide) = match there.reported {
                    0 if is_lit => (color(t.primary), size::LINE),
                    0 => (color(edge(t)), size::LINE),
                    // As its ring on the map.
                    _ => {
                        let ink = color(Rgb(age_color(Age::of(age))));
                        let fresh = Age::of(age) != Age::Old;
                        (ink, if fresh { size::S2 } else { size::LINE })
                    }
                };
                let ((x0, y0), (x1, y1)) = area(i);
                window.paint_quad(gpui::quad(
                    Bounds::from_corners(pt((x0, y0)), pt((x1, y1))),
                    Corners::all(size::S2),
                    color(ground).opacity(seen),
                    wide,
                    ink.opacity(of(i)),
                    gpui::BorderStyle::Solid,
                ));
            }
        });
        window.paint_layer(|window| {
            for &i in &shown {
                self.paint_bar(&over.there[i].colours, area(i), k, of(i), window);
            }
        });
        // What dims portraits.
        let mut veils = Vec::new();
        window.paint_layer(|window| {
            for &i in &shown {
                let ((x0, y0), (x1, _)) = area(i);
                let middle = (x0 + x1) / 2.0;
                let (there, much) = (&over.there[i], of(i));
                let ink = if lit == Some(i) {
                    t.text_strong
                } else {
                    t.text
                };
                let ink = color(ink).opacity(much);
                let name = shape(there.name.clone(), k, &self.font, ink, window);
                let left = (middle - f32::from(name.width) / 2.0).round();
                let at = pt((left, y0));
                let _ = name.paint(at, px(NAME * k), TextAlign::Left, None, window, cx);
                for (n, line) in there.lines.iter().enumerate() {
                    let top = y0 + ((NAME + n as f32 * SIGNS) * k).round();
                    let left = (middle - across(line, k) / 2.0).round();
                    let at = (left, top);
                    let faces = self.paint_signs(line, at, k, (much, lit == Some(i)), window, cx);
                    if much < seen {
                        veils.extend(faces);
                    }
                }
            }
        });
        window.paint_layer(|window| {
            let ink = color(t.surface_popup).opacity(1.0 - ASIDE);
            for at in veils {
                window.paint_quad(fill(at, ink).corner_radii(at.size.width / 2.0));
            }
        });
    }

    /// What its systems are coloured, in parts.
    fn paint_bar(
        &self,
        colours: &[(Option<u32>, f32)],
        ((x0, _), (x1, y1)): Area,
        scale: f32,
        seen: f32,
        window: &mut Window,
    ) {
        // Inside the edge, as wide as that of new intel.
        let (left, right, bottom) = (x0 + 2.0, x1 - 2.0, y1 - 2.0);
        let high = (BAR * scale).round().max(2.0);
        let mut x = left;
        for &(ink, part) in colours {
            // One system in a hundred is seen too.
            let least = if ink.is_some() { 2.0 } else { 0.0 };
            let to = (x + ((right - left) * part).max(least)).min(right);
            let ink = match ink {
                Some(ink) => color(Rgb(ink)),
                None => color(self.tokens.map_system).opacity(0.25),
            };
            let area = Bounds::from_corners(pt((x, bottom - high)), pt((to, bottom)));
            window.paint_quad(fill(area, ink.opacity(seen)));
            x = to;
        }
    }

    /// A line of signs from `left`, each with how many there are, `seen` so
    /// much, on a plate that's lit or not. Where its portraits are.
    fn paint_signs(
        &self,
        line: &[Piece],
        (left, top): XY,
        k: f32,
        (seen, is_lit): (f32, bool),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        let t = &self.tokens;
        let mut portraits = Vec::new();
        let high = SIGNS * k;
        let level = |side: f32| top + (high - side) / 2.0;
        let mut x = left;
        for piece in line {
            let ink = match piece.told {
                Told::Hostiles(age) => Rgb(age_color(age)),
                Told::Wormholes => Rgb(colors::WORMHOLE),
                Told::Characters => t.primary,
                Told::Own(_) => t.text,
            };
            let mut end = x + SIGN * k;
            let picture = match piece.told {
                Told::Hostiles(age) => {
                    // As it's on the map.
                    let side = (RING * k).round();
                    let at = square_at((x + (SIGN * k - side) / 2.0, level(side)), side);
                    let wide = if age == Age::Old {
                        size::LINE
                    } else {
                        size::S2
                    };
                    let ring = fill(at, color(ink).opacity(0.35 * seen))
                        .corner_radii(px(side / 2.0))
                        .border_widths(wide)
                        .border_color(color(ink).opacity(seen));
                    window.paint_quad(ring);
                    None
                }
                Told::Characters if !piece.faces.is_empty() => {
                    let side = (FACE * k).round();
                    let mut left = x;
                    for face in &piece.faces {
                        let at = square_at((left, level(side)), side);
                        match face {
                            // A picture can't be dimmed: it goes a little
                            // earlier.
                            Some(face) if seen > 0.3 => {
                                let round = Corners::all(px(side / 2.0));
                                let _ = window.paint_image(at, at, round, face.clone(), 0, false);
                                portraits.push(at);
                            }
                            Some(_) => {}
                            None => {
                                let ink = t.surface_popup.mix(ink, seen);
                                icon(own::PILOT, at, ink, window, cx)
                            }
                        }
                        end = left + FACE * k;
                        left = end + FACES_APART * k;
                    }
                    None
                }
                Told::Characters => Some(own::PILOT),
                Told::Wormholes => Some((assets::WORMHOLE, assets::WORMHOLE_SVG)),
                Told::Own(own) => Some(own.picture()),
            };
            if let Some(picture) = picture {
                let side = (SIGN * k).round();
                let ink = t.surface_popup.mix(ink, seen);
                icon(picture, square_at((x, level(side)), side), ink, window, cx);
            }
            if let Some(count) = &piece.count {
                // Its sign's colour can be too faint to read there.
                let old = matches!(piece.told, Told::Hostiles(Age::Old));
                let ink = if is_lit || old { t.text } else { ink };
                let ink = color(ink).opacity(seen);
                let said = shape(count.clone().into(), k * COUNT, &self.font, ink, window);
                let at = pt((end + BEFORE_COUNT * k, top));
                let _ = said.paint(at, px(high), TextAlign::Left, None, window, cx);
            }
            x += piece.wide + GAP * k;
        }
        portraits
    }
}

/// What's in each region, from what the map knows.
pub fn there(
    scene: &Scene,
    regions: &Regions,
    chart: &Chart,
    legend: &[(u32, String)],
    places: &Places,
) -> Vec<There> {
    let data = scene.data;
    let mut all: Vec<There> = (regions.all.iter())
        .map(|region| {
            let systems = region.nodes.iter().map(|&n| chart.nodes[n].system);
            let ink = |system: usize| scene.painted.systems.get(system).copied().flatten();
            There {
                name: data
                    .region(region.id)
                    .map_or("", |r| r.name.as_str())
                    .to_string()
                    .into(),
                colours: shares(systems.map(ink), legend),
                ..There::default()
            }
        })
        .collect();
    let of = |system: usize| regions.of[chart.node(system)?];
    for (&system, intel) in scene.intel.iter() {
        let hostile = !intel.clear && !intel.only_friends && !intel.is_only_a_wormhole();
        if let Some(region) = of(system).filter(|_| hostile) {
            all[region].reported += 1;
            all[region].last = all[region].last.max(intel.time);
        }
    }
    for &system in scene.wormholes.keys() {
        if let Some(region) = of(system) {
            all[region].wormholes += 1;
        }
    }
    for (&system, own) in scene.own.iter() {
        let Some(region) = of(system) else { continue };
        for &(own, count) in own {
            let there = &mut all[region].own;
            let at = there.iter().position(|(o, ..)| *o == own);
            let at = at.unwrap_or_else(|| {
                there.push((own, 0, Vec::new()));
                there.len() - 1
            });
            let (_, all, whose) = &mut there[at];
            *all += count;
            let here = places.known_in(system).iter().filter(|p| own.is_at(p));
            for name in here.flat_map(|p| own.whose(p)) {
                if !whose.contains(name) {
                    whose.push(name.clone());
                }
            }
        }
    }
    for (_, _, whose) in all.iter_mut().flat_map(|there| &mut there.own) {
        whose.sort();
    }
    // The main's system first.
    let mut systems: Vec<(usize, Vec<&str>)> = own::there(&scene.positions, scene.main.as_deref())
        .into_iter()
        .collect();
    let main = scene.main.as_deref();
    systems.sort_by_key(|(system, who)| (who.first().copied() != main, *system));
    for (system, who) in systems.into_iter().filter(|_| scene.portraits) {
        let Some(region) = of(system) else { continue };
        let faces = scene.faces.get(&system).map_or(&[][..], Vec::as_slice);
        for (i, name) in who.into_iter().enumerate() {
            let face = faces.get(i).cloned().flatten();
            all[region].who.push((name.to_string(), face));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plates_grow_slower_than_the_window() {
        assert_eq!(scale_in(USUAL), 1.0);
        let big = scale_in((1920.0, 1000.0));
        assert!(big > 1.2 && big < 1.5, "{big}");
        assert_eq!(scale_in((7680.0, 4000.0)), SCALES.1);
        assert_eq!(scale_in((200.0, 100.0)), SCALES.0);
    }

    #[test]
    fn plates_stay_where_they_are_with_news_on_them() {
        let data = crate::eve_data::universe();
        let chart = Chart::new(data, crate::map::chart::Kind::NewEden);
        let regions = Regions::new(data, &chart);
        let all = regions.all.len();
        let mut over = Overview {
            at: (0..all).map(|i| (i as f32 * 200.0, 300.0)).collect(),
            fits: vec![true; all],
            sizes: vec![(60.0, (90.0, high(LINES).ceil())); all],
            scale: 1.0,
            there: (0..all).map(|_| There::default()).collect(),
            into: None,
            part: 0.0,
            from: None,
            regions: Arc::new(regions),
            chart: Rc::new(chart),
        };
        let middle = |((x0, y0), (x1, y1)): Area| ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let before = over.area(3);
        over.there[3].reported = 2;
        over.there[3].wormholes = 1;
        over.there[3].who = vec![("Ana Prime".into(), None)];
        over.there[3].lay(0, 76.0, 1.0, |said| 6.5 * said.len() as f32);
        let after = over.area(3);
        let ((x, y), (then_x, then_y)) = (middle(before), middle(after));
        assert!((x - then_x).abs() <= 0.5 && (y - then_y).abs() <= 0.5);
        // It has kept room for all of it.
        let (w, h) = (after.1 .0 - after.0 .0, after.1 .1 - after.0 .1);
        assert!(w > before.1 .0 - before.0 .0 && w <= 90.0 && h <= high(LINES).ceil() + 1.0);
    }

    #[test]
    fn a_region_in_words() {
        let mut there = There {
            name: "Catch".into(),
            ..There::default()
        };
        let seeds = crate::panel::tokens::NORD;
        let says = |there: &There| {
            there
                .legend(0, &Tokens::tinted(&seeds))
                .spoken()
                .to_string()
        };
        assert_eq!(says(&there), "Catch");
        (there.reported, there.last) = (1, -53);
        there.wormholes = 2;
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let all = names(&["Ana Prime", "Ben Sample", "Cid Solace", "Mira Testpilot"]);
        there.who = all[..2].iter().map(|n| (n.clone(), None)).collect();
        there.own = vec![
            (Own::Assets, 9, names(&["Ana Prime"])),
            (Own::Clone, 5, all),
            (Own::Home, 1, names(&["Ana Prime"])),
        ];
        assert_eq!(
            says(&there),
            "Catch, 1 system with hostiles, 53s ago, 2 wormholes, 1 home station: Ana Prime, \
             2 characters: Ana Prime, Ben Sample, 5 jump clones: Ana Prime, Ben Sample, +2, \
             Assets: Ana Prime"
        );
    }

    #[test]
    fn a_plate_has_room_for_all_there_can_be() {
        let lay = |characters: usize, room: f32| {
            let mut there = There {
                reported: 12,
                wormholes: 2,
                who: vec![("Ana Prime".into(), None); characters],
                own: vec![
                    (Own::Home, 2, vec![]),
                    (Own::Clone, 4, vec![]),
                    (Own::Assets, 1, vec![]),
                ],
                ..There::default()
            };
            there.lay(0, room, 1.0, |said| 6.5 * said.len() as f32);
            assert!(there.lines.iter().all(|line| across(line, 1.0) <= room));
            there.lines
        };
        let has = |lines: &[Vec<Piece>]| lines.iter().map(Vec::len).sum::<usize>();
        let faces = |lines: &[Vec<Piece>]| {
            let pieces = lines.iter().flatten();
            pieces.map(|p| p.faces.len()).sum::<usize>()
        };
        // Fewer portraits, and nothing else is missing.
        let lines = lay(12, LEAST);
        assert_eq!((lines.len(), has(&lines)), (2, 6));
        assert!(faces(&lines) >= 1);
        // A longer name has room for more.
        assert_eq!(faces(&lay(12, 110.0)), FACES);
        // One line, if that's enough.
        let mut there = There {
            wormholes: 1,
            ..There::default()
        };
        there.lay(0, LEAST, 1.0, |_| 6.5);
        assert_eq!(there.lines.len(), 1);
    }

    #[test]
    fn a_line_has_the_colour_most_systems_have() {
        let there = There {
            colours: vec![(Some(1), 0.1), (Some(2), 0.3), (None, 0.6)],
            ..There::default()
        };
        assert_eq!(there.colour(), Some(2));
    }
}
